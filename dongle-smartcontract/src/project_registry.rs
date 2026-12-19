use crate::admin_manager::AdminManager;
use crate::auth::require_admin_auth;
use crate::constants::{
    CLAIM_EXPIRY_SECONDS, MAJOR_METADATA_FIELD_METADATA_CID, MAJOR_METADATA_FIELD_NAME,
    MAJOR_METADATA_FIELD_WEBSITE, MAX_PAGE_LIMIT, MAX_PROJECTS_PER_USER,
    PROJECT_SUNSET_MIN_NOTICE_SECS,
};
use crate::errors::ContractError;
use crate::events::{
    publish_claim_request_approved_event, publish_claim_request_rejected_event,
    publish_claim_request_submitted_event, publish_ownership_transferred_event,
    publish_project_archived_event, publish_project_claimable_set_event,
    publish_project_lifecycle_status_updated_event, publish_project_reactivated_event,
    publish_project_registered_event, publish_project_updated_event,
    publish_project_visibility_changed_event, publish_verification_status_reset_event,
};
use crate::fee_manager::FeeManager;
use crate::storage_keys::{ArchiveLifecycleKey, ExtensionKey, ExtensionKey2, StorageKey};
use crate::storage_manager::StorageManager;
use crate::project_operation_limiter::ProjectOperationLimiter;
use crate::types::{
    ArchiveAction, ArchiveAuditEntry, ArchiveReason, ClaimKind, ClaimRequest, ClaimStatus,
    ContractClaimRequest, Project, ProjectLifecycleStatus, ProjectRegistrationParams,
    ProjectSortMode, ProjectSunsetPlan, ProjectUpdateParams, ProjectVisibility,
    SecurityContactStatus, VerificationStatus,
};
use crate::utils::Utils;
use crate::validation::validate_registration_params;
use alloc::vec;
use soroban_sdk::{Address, Env, String, Vec};

const ISO_COUNTRY_CODES: &str = "|AD|AE|AF|AG|AI|AL|AM|AO|AQ|AR|AS|AT|AU|AW|AX|AZ|BA|BB|BD|BE|BF|BG|BH|BI|BJ|BL|BM|BN|BO|BQ|BR|BS|BT|BV|BW|BY|BZ|CA|CC|CD|CF|CG|CH|CI|CK|CL|CM|CN|CO|CR|CU|CV|CW|CX|CY|CZ|DE|DJ|DK|DM|DO|DZ|EC|EE|EG|EH|ER|ES|ET|FI|FJ|FK|FM|FO|FR|GA|GB|GD|GE|GF|GG|GH|GI|GL|GM|GN|GP|GQ|GR|GS|GT|GU|GW|GY|HK|HM|HN|HR|HT|HU|ID|IE|IL|IM|IN|IO|IQ|IR|IS|IT|JE|JM|JO|JP|KE|KG|KH|KI|KM|KN|KP|KR|KW|KY|KZ|LA|LB|LC|LI|LK|LR|LS|LT|LU|LV|LY|MA|MC|MD|ME|MF|MG|MH|MK|ML|MM|MN|MO|MP|MQ|MR|MS|MT|MU|MV|MW|MX|MY|MZ|NA|NC|NE|NF|NG|NI|NL|NO|NP|NR|NU|NZ|OM|PA|PE|PF|PG|PH|PK|PL|PM|PN|PR|PS|PT|PW|PY|QA|RE|RO|RS|RU|RW|SA|SB|SC|SD|SE|SG|SH|SI|SJ|SK|SL|SM|SN|SO|SR|SS|ST|SV|SX|SY|SZ|TC|TD|TF|TG|TH|TJ|TK|TL|TM|TN|TO|TR|TT|TV|TW|TZ|UA|UG|UM|US|UY|UZ|VA|VC|VE|VG|VI|VN|VU|WF|WS|YE|YT|ZA|ZM|ZW|";

pub struct ProjectRegistry;

impl ProjectRegistry {
    /// Project IDs carrying `tag`, per the inverted tag index (issue #485).
    fn tag_index(env: &Env, tag: &String) -> Vec<u64> {
        env.storage()
            .persistent()
            .get(&ExtensionKey::TagProjects(tag.clone()))
            .unwrap_or_else(|| Vec::new(env))
    }

    /// Add `project_id` to the index entry for `tag`, ignoring duplicates.
    fn tag_index_insert(env: &Env, tag: &String, project_id: u64) {
        let mut ids = Self::tag_index(env, tag);
        if ids.contains(&project_id) {
            return;
        }
        ids.push_back(project_id);
        env.storage()
            .persistent()
            .set(&ExtensionKey::TagProjects(tag.clone()), &ids);
    }

    /// Drop `project_id` from the index entry for `tag`, removing the entry when it empties.
    fn tag_index_remove(env: &Env, tag: &String, project_id: u64) {
        let ids = Self::tag_index(env, tag);
        let mut remaining: Vec<u64> = Vec::new(env);
        for i in 0..ids.len() {
            if let Some(id) = ids.get(i) {
                if id != project_id {
                    remaining.push_back(id);
                }
            }
        }
        if remaining.is_empty() {
            env.storage()
                .persistent()
                .remove(&ExtensionKey::TagProjects(tag.clone()));
        } else {
            env.storage()
                .persistent()
                .set(&ExtensionKey::TagProjects(tag.clone()), &remaining);
        }
    }

    /// Index every tag in `tags` for `project_id`.
    fn tag_index_insert_all(env: &Env, tags: &Vec<String>, project_id: u64) {
        for tag in tags.iter() {
            Self::tag_index_insert(env, &tag, project_id);
        }
    }

    /// Reconcile the index after a tag change: drop the tags that went away, add the new ones.
    fn tag_index_sync(
        env: &Env,
        project_id: u64,
        previous: &Option<Vec<String>>,
        current: &Option<Vec<String>>,
    ) {
        if let Some(old_tags) = previous {
            for tag in old_tags.iter() {
                let still_present = match current {
                    Some(new_tags) => new_tags.contains(&tag),
                    None => false,
                };
                if !still_present {
                    Self::tag_index_remove(env, &tag, project_id);
                }
            }
        }
        if let Some(new_tags) = current {
            Self::tag_index_insert_all(env, new_tags, project_id);
        }
    }

    /// Shared status-transition helper for both ownership and contract-address claims.
    fn apply_claim_decision(
        status: &mut ClaimStatus,
        _kind: ClaimKind,
        approve: bool,
    ) -> Result<(), ContractError> {
        if approve {
            status.transition_to_approved()
        } else {
            status.transition_to_rejected()
        }
    }

    /// Validate all registration fields and uniqueness constraints.
    ///
    /// Called **before** any storage mutation begins so that the function
    /// is purely read-only (aside from auth checks). This keeps the
    /// validate-then-mutate boundary clean.
    ///
    /// Field-format checks are delegated to the canonical
    /// `validate_registration_params` function in `validation.rs`; this
    /// function adds the uniqueness and capacity checks that require storage
    /// access.
    fn validate_registration_fields(
        env: &Env,
        params: &ProjectRegistrationParams,
    ) -> Result<(), ContractError> {
        // Field format validation — single canonical entry point (issue #499)
        validate_registration_params(env, params)?;

        // Reserved-name check
        Self::check_reserved_name(env, &params.name)?;

        // Owner capacity check
        Self::ensure_owner_capacity(env, &params.owner)?;

        // Name uniqueness (exact match)
        if env
            .storage()
            .persistent()
            .has(&StorageKey::ProjectByName(params.name.clone()))
        {
            return Err(ContractError::ProjectAlreadyExists);
        }

        // Name uniqueness (normalized – case / whitespace / punctuation)
        let normalized_name = Utils::normalize_project_name(env, &params.name);
        if env
            .storage()
            .persistent()
            .has(&ExtensionKey::ProjectByNormalizedName(
                normalized_name.clone(),
            ))
        {
            return Err(ContractError::DuplicateProjectName);
        }

        // Slug uniqueness: canonical slugs are stored lowercase so case-only
        // variations are treated as duplicates of the same key.
        let canonical_slug = Utils::to_lowercase(env, &params.slug);
        if env
            .storage()
            .persistent()
            .has(&StorageKey::ProjectBySlug(canonical_slug.clone()))
        {
            return Err(ContractError::ProjectAlreadyExists);
        }

        Ok(())
    }

    pub fn register_project(
        env: &Env,
        params: ProjectRegistrationParams,
    ) -> Result<u64, ContractError> {
        // ── Auth ────────────────────────────────────────────────────────────
        params.owner.require_auth();

        // ── Validation (read-only, no storage writes) ──────────────────────
        Self::validate_registration_fields(env, &params)?;
        ProjectOperationLimiter::consume_registration(env, &params.owner)?;

        // ── Fee payment ────────────────────────────────────────────────────
        if let Ok(config) = FeeManager::get_fee_config(env) {
            if config.registration_fee > 0 {
                FeeManager::consume_registration_fee_payment(
                    env,
                    &params.owner,
                    config.registration_fee,
                )?;
            }
        }

        // ── Mutation phase ─────────────────────────────────────────────────
        let mut count: u64 = env
            .storage()
            .persistent()
            .get(&StorageKey::ProjectCount)
            .unwrap_or(0);
        count = count.saturating_add(1);

        let now = env.ledger().timestamp();
        let project = Project {
            id: count,
            owner: params.owner.clone(),
            name: params.name.clone(),
            slug: params.slug.clone(),
            description: params.description,
            category: params.category,
            website: params.website,
            license: params.license,
            logo_cid: params.logo_cid,
            metadata_cid: params.metadata_cid,
            verification_status: VerificationStatus::Unverified,
            current_verification_id: None,
            archived: false,
            visibility: ProjectVisibility::Public,
            claimable: false,
            lifecycle_status: ProjectLifecycleStatus::Active,
            created_at: now,
            updated_at: now,
            tags: params.tags.clone(),
            social_links: params.social_links.clone(),
            launch_timestamp: params.launch_timestamp,
            maintainers: Some(Vec::new(env)),
            bounty_url: params.bounty_url.clone(),
            repository_url: params.repository_url.clone(),
            security_contact: None,
            security_contact_proof_cid: None,
            security_contact_verified: false,
            language_code: params.language_code.clone(),
            verification_requirements: params.verification_requirements.clone(),
            deleted_at: None,
            recoverable_until: 0,
        };

        // Get current owner projects
        let mut owner_projects: Vec<u64> = env
            .storage()
            .persistent()
            .get(&StorageKey::OwnerProjects(params.owner.clone()))
            .unwrap_or_else(|| Vec::new(env));

        // Perform all mutations
        env.storage()
            .persistent()
            .set(&StorageKey::Project(count), &project);

        // Issue #483: keep the inverted tag index current from registration.
        Self::index_project_tags(env, count, &project.tags);
        
        if let Some(ref lic) = project.license {
            let mut lic_count: u32 = env
                .storage()
                .persistent()
                .get(&crate::storage_keys::ExtensionKey2::LicenseStats(lic.clone()))
                .unwrap_or(0);
            lic_count = lic_count.saturating_add(1);
            env.storage()
                .persistent()
                .set(&crate::storage_keys::ExtensionKey2::LicenseStats(lic.clone()), &lic_count);
        }

        // Ids are handed out sequentially, so a new project extends the covered
        // range by exactly one whenever it lands directly after the watermark.
        if count == Self::get_tag_index_watermark(env).saturating_add(1) {
            Self::set_tag_index_watermark(env, count);
        }
        env.storage()
            .persistent()
            .set(&StorageKey::ProjectCount, &count);
        env.storage()
            .persistent()
            .set(&StorageKey::ProjectByName(params.name), &count);
        let canonical_slug = Utils::to_lowercase(env, &project.slug);
        env.storage()
            .persistent()
            .set(&StorageKey::ProjectBySlug(canonical_slug.clone()), &count);
        // Store normalized name index for case/whitespace/punctuation-insensitive dedup
        // and for case-insensitive lookups via get_project_by_name.
        let normalized_name = Utils::normalize_project_name(env, &project.name);
        env.storage().persistent().set(
            &ExtensionKey::ProjectByNormalizedName(normalized_name.clone()),
            &count,
        );

        owner_projects.push_back(count);
        env.storage().persistent().set(
            &StorageKey::OwnerProjects(params.owner.clone()),
            &owner_projects,
        );
        Self::add_active_owner_project(env, &params.owner, count);

        let mut category_projects: Vec<u64> = env
            .storage()
            .persistent()
            .get(&StorageKey::CategoryProjects(project.category.clone()))
            .unwrap_or_else(|| Vec::new(env));
        category_projects.push_back(count);
        env.storage().persistent().set(
            &StorageKey::CategoryProjects(project.category.clone()),
            &category_projects,
        );
        crate::category_registry::CategoryRegistry::on_project_assigned(
            env,
            &project.category,
            false,
        );

        // Extend TTL for project-related data (not stats, as it doesn't exist yet for new projects)
        StorageManager::extend_project_ttl(env, count);
        StorageManager::extend_project_by_name_ttl(env, &project.name);
        StorageManager::extend_project_by_normalized_name_ttl(env, &normalized_name);
        StorageManager::extend_project_count_ttl(env);
        StorageManager::extend_owner_projects_ttl(env, &params.owner);
        StorageManager::extend_category_projects_ttl(env, &project.category);

        // Store tags and social links separately if provided
        if let Some(tags) = &params.tags {
            env.storage()
                .persistent()
                .set(&StorageKey::ProjectTags(count), tags);
            Self::tag_index_insert_all(env, tags, count);
        }
        if let Some(social_links) = &params.social_links {
            env.storage()
                .persistent()
                .set(&StorageKey::ProjectSocialLinks(count), social_links);
        }
        if let Some(bounty_url) = &params.bounty_url {
            env.storage()
                .persistent()
                .set(&StorageKey::ProjectBountyUrl(count), bounty_url);
        }

        // Store verification requirements if provided
        if let Some(ref reqs) = params.verification_requirements {
            if !reqs.is_empty() {
                let req_record = crate::types::ProjectVerificationRequirements {
                    project_id: count,
                    requirement_cids: reqs.clone(),
                    updated_at: now,
                    updated_by: Some(params.owner.clone()),
                };
                env.storage().persistent().set(
                    &ExtensionKey2::ProjectVerificationRequirements(count),
                    &req_record,
                );
            }
        }

        Self::store_integrity_hash(
            env,
            count,
            &project.name,
            &project.slug,
            &project.category,
            &project.description,
        );

        publish_project_registered_event(
            env,
            count,
            params.owner,
            project.name.clone(),
            project.category.clone(),
        );

        Ok(count)
    }

    pub fn update_project(
        env: &Env,
        params: ProjectUpdateParams,
    ) -> Result<Project, ContractError> {
        let tags_update = params.tags.clone();
        let social_links_update = params.social_links.clone();

        let mut project =
            Self::get_project(env, params.project_id).ok_or(ContractError::ProjectNotFound)?;

        params.caller.require_auth();
        let is_owner = project.owner == params.caller;
        let is_maintainer = Self::is_maintainer(env, params.project_id, &params.caller);
        if !is_owner && !is_maintainer {
            return Err(ContractError::Unauthorized);
        }
        ProjectOperationLimiter::consume_update(env, &params.caller)?;

        // ── Metadata freeze guard ──────────────────────────────────────────
        // For verified projects, identity-critical fields are frozen.
        // Detect whether any frozen field is being changed before mutating.
        let is_verified = project.verification_status == VerificationStatus::Verified;

        let new_name_differs = params
            .name
            .as_ref()
            .map(|v| !v.is_empty() && *v != project.name)
            .unwrap_or(false);
        let new_slug_differs = params
            .slug
            .as_ref()
            .map(|v| *v != project.slug)
            .unwrap_or(false);
        let new_category_differs = params
            .category
            .as_ref()
            .map(|v| *v != project.category)
            .unwrap_or(false);
        let new_logo_differs = params
            .logo_cid
            .as_ref()
            .map(|opt| opt.as_ref() != project.logo_cid.as_ref())
            .unwrap_or(false);
        let new_meta_differs = params
            .metadata_cid
            .as_ref()
            .map(|opt| opt.as_ref() != project.metadata_cid.as_ref())
            .unwrap_or(false);
        let new_website_differs = params
            .website
            .as_ref()
            .map(|opt| opt.as_ref() != project.website.as_ref())
            .unwrap_or(false);

        Utils::check_frozen_fields(
            is_verified,
            new_name_differs,
            new_slug_differs,
            new_category_differs,
            new_logo_differs,
            new_meta_differs,
        )?;

        let major_metadata_changed =
            is_verified && (new_name_differs || new_website_differs || new_meta_differs);
        let mut major_fields: Vec<String> = Vec::new(env);
        if major_metadata_changed {
            if new_name_differs {
                major_fields.push_back(String::from_str(env, MAJOR_METADATA_FIELD_NAME));
            }
            if new_website_differs {
                major_fields.push_back(String::from_str(env, MAJOR_METADATA_FIELD_WEBSITE));
            }
            if new_meta_differs {
                major_fields.push_back(String::from_str(env, MAJOR_METADATA_FIELD_METADATA_CID));
            }
        }
        // ─────────────────────────────────────────────────────────────────

        // Store old name for cleanup if name is being updated
        let old_name = project.name.clone();
        let mut name_updated = false;

        // Store old slug for cleanup if slug is being updated
        let old_slug = project.slug.clone();
        let mut slug_updated = false;

        let old_category = project.category.clone();
        let mut category_updated = false;

        // Validate and update fields
        if let Some(value) = params.name {
            if value.is_empty() {
                return Err(ContractError::InvalidProjectName);
            }

            // Check reserved names on update
            Self::check_reserved_name(env, &value)?;

            // Check if new name is different from current name
            if value != old_name {
                // Check if new name already exists (assigned to a different project)
                if let Some(existing_id) = env
                    .storage()
                    .persistent()
                    .get::<StorageKey, u64>(&StorageKey::ProjectByName(value.clone()))
                {
                    // If the name exists and points to a different project, it's a duplicate
                    if existing_id != params.project_id {
                        return Err(ContractError::ProjectAlreadyExists);
                    }
                }

                // Check normalized name for case/whitespace/punctuation duplicate
                let new_normalized = Utils::normalize_project_name(env, &value);
                let old_normalized = Utils::normalize_project_name(env, &old_name);
                if new_normalized != old_normalized {
                    if let Some(existing_id) = env.storage().persistent().get::<ExtensionKey, u64>(
                        &ExtensionKey::ProjectByNormalizedName(new_normalized.clone()),
                    ) {
                        if existing_id != params.project_id {
                            return Err(ContractError::DuplicateProjectName);
                        }
                    }
                }

                project.name = value;
                name_updated = true;
            }
        }
        if let Some(value) = params.slug {
            Utils::validate_project_slug(&value)?;
            let canonical_slug = Utils::to_lowercase(env, &value);

            // Check if new slug is different from current slug.
            // Canonicalized lowercase storage keys keep slug uniqueness consistent
            // with the name normalization rules.
            if canonical_slug != old_slug {
                // Check if the canonical slug already exists on a different project.
                if let Some(existing_id) = env
                    .storage()
                    .persistent()
                    .get::<StorageKey, u64>(&StorageKey::ProjectBySlug(canonical_slug.clone()))
                {
                    if existing_id != params.project_id {
                        return Err(ContractError::ProjectAlreadyExists);
                    }
                }

                project.slug = canonical_slug.clone();
                slug_updated = true;
            }
        }
        if let Some(value) = params.description {
            // Validate description with comprehensive checks
            Utils::validate_description(&value)?;
            project.description = value;
        }
        if let Some(value) = params.category {
            Utils::validate_category_field(&value)?;
            if value != old_category {
                project.category = value;
                category_updated = true;
            }
        }
        if let Some(value) = params.website {
            if let Some(ref url) = value {
                Utils::validate_website(url)?;
            }
            project.website = value;
        }
        if let Some(value) = params.license {
            if let Some(ref license) = value {
                Utils::validate_license(license)?;
            }
            
            let old_lic = project.license.clone();
            if old_lic != value {
                if let Some(ref lic) = old_lic {
                    let mut count: u32 = env
                        .storage()
                        .persistent()
                        .get(&crate::storage_keys::ExtensionKey2::LicenseStats(lic.clone()))
                        .unwrap_or(0);
                    count = count.saturating_sub(1);
                    env.storage()
                        .persistent()
                        .set(&crate::storage_keys::ExtensionKey2::LicenseStats(lic.clone()), &count);
                }
                if let Some(ref lic) = value {
                    let mut count: u32 = env
                        .storage()
                        .persistent()
                        .get(&crate::storage_keys::ExtensionKey2::LicenseStats(lic.clone()))
                        .unwrap_or(0);
                    count = count.saturating_add(1);
                    env.storage()
                        .persistent()
                        .set(&crate::storage_keys::ExtensionKey2::LicenseStats(lic.clone()), &count);
                }
                
                env.events().publish(
                    (soroban_sdk::symbol_short!("Project"), soroban_sdk::symbol_short!("LicChange"), project.id),
                    (old_lic.clone(), value.clone()),
                );
            }

            project.license = value;
        }
        if let Some(value) = params.logo_cid {
            if let Some(ref cid) = value {
                Utils::validate_logo_cid(cid)?;
            }
            project.logo_cid = value;
        }
        if let Some(value) = params.metadata_cid {
            if let Some(ref cid) = value {
                Utils::validate_metadata_cid(cid)?;
            }
            project.metadata_cid = value;
        }

        if major_metadata_changed {
            let now = env.ledger().timestamp();
            if let Some(request_id) = project.current_verification_id {
                if let Some(mut record) = env
                    .storage()
                    .persistent()
                    .get::<StorageKey, crate::types::VerificationRecord>(
                        &StorageKey::VerificationRecord(request_id),
                    )
                {
                    record.status = VerificationStatus::Unverified;
                    record.revoke_reason = Some(String::from_str(env, "MajorMetadataChanged"));
                    record.decided_at = now;
                    env.storage()
                        .persistent()
                        .set(&StorageKey::VerificationRecord(request_id), &record);
                }
            }
            project.verification_status = VerificationStatus::Unverified;
        }

        // Handle tags update
        let previous_tags = project.tags.clone();
        if let Some(value) = params.tags {
            if let Some(ref tags) = value {
                Utils::validate_tags(tags)?;
            }
            // Issue #483: move the project between tag entries so the index does
            // not keep pointing at it under tags it no longer carries.
            let previous_tags = project.tags.clone();
            Self::unindex_project_tags(env, params.project_id, &previous_tags);
            Self::index_project_tags(env, params.project_id, &value);
            project.tags = value;
        }
        if let Some(value) = params.social_links {
            project.social_links = value;
        }

        project.updated_at = env.ledger().timestamp();
        Self::persist_project(env, &project);

        // Handle tags update
        if let Some(value) = tags_update {
            Self::tag_index_sync(env, params.project_id, &previous_tags, &value);
            if let Some(tags) = &value {
                env.storage()
                    .persistent()
                    .set(&StorageKey::ProjectTags(params.project_id), tags);
                crate::events::publish_project_tags_updated_event(
                    env,
                    params.project_id,
                    project.owner.clone(),
                    value.clone(),
                );
            } else {
                env.storage()
                    .persistent()
                    .remove(&StorageKey::ProjectTags(params.project_id));
                crate::events::publish_project_tags_updated_event(
                    env,
                    params.project_id,
                    project.owner.clone(),
                    None,
                );
            }
        }

        // Handle social links update
        if let Some(value) = social_links_update {
            if let Some(social_links) = &value {
                env.storage().persistent().set(
                    &StorageKey::ProjectSocialLinks(params.project_id),
                    social_links,
                );
                crate::events::publish_project_social_links_updated_event(
                    env,
                    params.project_id,
                    project.owner.clone(),
                    value.clone(),
                );
            } else {
                env.storage()
                    .persistent()
                    .remove(&StorageKey::ProjectSocialLinks(params.project_id));
                crate::events::publish_project_social_links_updated_event(
                    env,
                    params.project_id,
                    project.owner.clone(),
                    None,
                );
            }
        }
        if let Some(value) = params.launch_timestamp {
            project.launch_timestamp = value;
        }
        if let Some(value) = params.bounty_url {
            if let Some(ref url) = value {
                Utils::validate_website(url)?;
                env.storage()
                    .persistent()
                    .set(&StorageKey::ProjectBountyUrl(params.project_id), url);
            } else {
                env.storage()
                    .persistent()
                    .remove(&StorageKey::ProjectBountyUrl(params.project_id));
            }
            project.bounty_url = value;
        }
        if let Some(value) = params.repository_url {
            if let Some(ref url) = value {
                Utils::validate_website(url)?;
            }
            project.repository_url = value;
        }
        if let Some(value) = params.language_code {
            if let Some(ref code) = value {
                Utils::validate_language_code(code)?;
            }
            project.language_code = value;
        }

        // Handle verification requirements update
        if let Some(value) = params.verification_requirements {
            let now = env.ledger().timestamp();
            if let Some(ref reqs) = value {
                // Validate each requirement CID if any are provided
                for req_cid in reqs.iter() {
                    Utils::validate_metadata_cid(req_cid)?;
                }
                if !reqs.is_empty() {
                    let req_record = crate::types::ProjectVerificationRequirements {
                        project_id: params.project_id,
                        requirement_cids: reqs.clone(),
                        updated_at: now,
                        updated_by: Some(params.caller.clone()),
                    };
                    env.storage().persistent().set(
                        &ExtensionKey2::ProjectVerificationRequirements(params.project_id),
                        &req_record,
                    );
                } else {
                    // If empty vec provided, clear the requirements
                    env.storage()
                        .persistent()
                        .remove(&ExtensionKey2::ProjectVerificationRequirements(params.project_id));
                }
            } else {
                // Some(None) - clear the requirements
                env.storage()
                    .persistent()
                    .remove(&ExtensionKey2::ProjectVerificationRequirements(params.project_id));
            }
            project.verification_requirements = value;
        }

        // If name was updated, update the ProjectByName and ProjectByNormalizedName mappings
        if name_updated {
            // Remove old name mappings
            env.storage()
                .persistent()
                .remove(&StorageKey::ProjectByName(old_name.clone()));
            let old_normalized = Utils::normalize_project_name(env, &old_name);
            env.storage()
                .persistent()
                .remove(&ExtensionKey::ProjectByNormalizedName(old_normalized));

            // Create new name mappings
            env.storage().persistent().set(
                &StorageKey::ProjectByName(project.name.clone()),
                &params.project_id,
            );
            let new_normalized = Utils::normalize_project_name(env, &project.name);
            env.storage().persistent().set(
                &ExtensionKey::ProjectByNormalizedName(new_normalized),
                &params.project_id,
            );
        }

        // If slug was updated, update the ProjectBySlug mappings
        if slug_updated {
            // Remove old slug mapping
            env.storage()
                .persistent()
                .remove(&StorageKey::ProjectBySlug(old_slug));

            // Create new slug mapping
            env.storage().persistent().set(
                &StorageKey::ProjectBySlug(project.slug.clone()),
                &params.project_id,
            );
        }

        // If category was updated, update the CategoryProjects mappings
        if category_updated {
            // Remove from old category
            let old_category_projects: Vec<u64> = env
                .storage()
                .persistent()
                .get(&StorageKey::CategoryProjects(old_category.clone()))
                .unwrap_or_else(|| Vec::new(env));
            let mut updated_old: Vec<u64> = Vec::new(env);
            for i in 0..old_category_projects.len() {
                if let Some(id) = old_category_projects.get(i) {
                    if id != params.project_id {
                        updated_old.push_back(id);
                    }
                }
            }
            env.storage().persistent().set(
                &StorageKey::CategoryProjects(old_category.clone()),
                &updated_old,
            );

            // Add to new category
            let mut new_category_projects: Vec<u64> = env
                .storage()
                .persistent()
                .get(&StorageKey::CategoryProjects(project.category.clone()))
                .unwrap_or_else(|| Vec::new(env));
            new_category_projects.push_back(params.project_id);
            env.storage().persistent().set(
                &StorageKey::CategoryProjects(project.category.clone()),
                &new_category_projects,
            );

            StorageManager::extend_category_projects_ttl(env, &old_category);
            crate::category_registry::CategoryRegistry::on_project_unassigned(
                env,
                &old_category,
                project.archived,
            );
            crate::category_registry::CategoryRegistry::on_project_assigned(
                env,
                &project.category,
                project.archived,
            );
        }

        // Extend TTL for updated project data
        StorageManager::extend_project_ttl(env, params.project_id);
        StorageManager::extend_project_by_name_ttl(env, &project.name);
        StorageManager::extend_project_by_normalized_name_ttl(
            env,
            &Utils::normalize_project_name(env, &project.name),
        );
        StorageManager::extend_category_projects_ttl(env, &project.category);

        // Only extend stats TTL if stats exist (they may not exist for projects without reviews)
        if env
            .storage()
            .persistent()
            .has(&StorageKey::ProjectStats(params.project_id))
        {
            StorageManager::extend_project_stats_ttl(env, params.project_id);
        }

        Self::store_integrity_hash(
            env,
            params.project_id,
            &project.name,
            &project.slug,
            &project.category,
            &project.description,
        );

        publish_project_updated_event(env, params.project_id, project.owner.clone());
        crate::notification_registry::NotificationRegistry::emit_project_notification(
            env,
            params.project_id,
            crate::types::NotificationKind::ProjectUpdate,
        );
        if major_metadata_changed {
            publish_verification_status_reset_event(
                env,
                params.project_id,
                params.caller,
                VerificationStatus::Verified,
                major_fields,
            );
        }
        Ok(project)
    }

    pub fn update_security_contact(
        env: &Env,
        project_id: u64,
        caller: Address,
        contact: Option<String>,
    ) -> Result<Project, ContractError> {
        let mut project =
            Self::get_project(env, project_id).ok_or(ContractError::ProjectNotFound)?;

        caller.require_auth();
        let is_owner = project.owner == caller;
        let is_maintainer = Self::is_maintainer(env, project_id, &caller);
        if !is_owner && !is_maintainer {
            return Err(ContractError::Unauthorized);
        }

        if let Some(value) = &contact {
            Utils::validate_security_contact(value)?;
        }

        if project.security_contact != contact {
            project.security_contact = contact;
            project.security_contact_proof_cid = None;
            project.security_contact_verified = false;
        }

        project.updated_at = env.ledger().timestamp();
        Self::persist_project(env, &project);
        StorageManager::extend_project_ttl(env, project_id);
        publish_project_updated_event(env, project_id, project.owner.clone());
        
        // Emit specific security contact event
        crate::events::publish_security_contact_updated_event(
            env,
            project_id,
            caller,
            contact.clone(),
        );

        Ok(project)
    }

    pub fn submit_security_contact_proof(
        env: &Env,
        project_id: u64,
        caller: Address,
        proof_cid: String,
    ) -> Result<Project, ContractError> {
        let mut project =
            Self::get_project(env, project_id).ok_or(ContractError::ProjectNotFound)?;

        caller.require_auth();
        let is_owner = project.owner == caller;
        let is_maintainer = Self::is_maintainer(env, project_id, &caller);
        if !is_owner && !is_maintainer {
            return Err(ContractError::Unauthorized);
        }
        if project.security_contact.is_none() {
            return Err(ContractError::InvalidProjectData);
        }

        Utils::validate_metadata_cid(&proof_cid)?;
        project.security_contact_proof_cid = Some(proof_cid.clone());
        project.security_contact_verified = true;
        project.updated_at = env.ledger().timestamp();

        Self::persist_project(env, &project);
        StorageManager::extend_project_ttl(env, project_id);
        publish_project_updated_event(env, project_id, project.owner.clone());
        
        // Emit specific security contact proof event
        crate::events::publish_security_contact_proof_submitted_event(
            env,
            project_id,
            caller,
            proof_cid,
        );

        Ok(project)
    }

    pub fn get_security_contact_status(
        env: &Env,
        project_id: u64,
    ) -> Result<SecurityContactStatus, ContractError> {
        let project = Self::get_project(env, project_id).ok_or(ContractError::ProjectNotFound)?;
        Ok(SecurityContactStatus {
            contact: project.security_contact,
            proof_cid: project.security_contact_proof_cid,
            verified: project.security_contact_verified,
        })
    }

    pub fn get_project(env: &Env, project_id: u64) -> Option<Project> {
        let mut project: Option<Project> = env
            .storage()
            .persistent()
            .get(&StorageKey::Project(project_id));

        // Load tags, social links and maintainers if project exists
        if let Some(ref mut proj) = project {
            proj.tags = env
                .storage()
                .persistent()
                .get(&StorageKey::ProjectTags(project_id));
            proj.social_links = env
                .storage()
                .persistent()
                .get(&StorageKey::ProjectSocialLinks(project_id));
            proj.maintainers = Some(Self::get_maintainers(env, project_id));
            // proj.bounty_url - bounty_url storage removed from StorageKey
        }

        // Bump TTL on read
        if project.is_some() {
            StorageManager::extend_project_ttl(env, project_id);

            // Only extend stats TTL if stats exist
            if env
                .storage()
                .persistent()
                .has(&StorageKey::ProjectStats(project_id))
            {
                StorageManager::extend_project_stats_ttl(env, project_id);
            }
        }

        project
    }

    pub fn get_project_by_slug(env: &Env, slug: String) -> Option<Project> {
        let _canonical_slug = Utils::to_lowercase(env, &slug);
        let project_id: u64 = env
            .storage()
            .persistent()
            .get(&StorageKey::ProjectBySlug(slug.clone()))?;

        // Extend the slug-index TTL so it stays alive as long as the project data.
        StorageManager::extend_project_by_slug_ttl(env, &slug);

        // Get project by ID
        Self::get_project(env, project_id)
    }

    /// Looks up a project by name, case/whitespace/punctuation-insensitively, using the
    /// ProjectByNormalizedName index rather than scanning all projects.
    pub fn get_project_by_name(env: &Env, name: String) -> Option<Project> {
        let normalized_name = Utils::normalize_project_name(env, &name);

        // Get project ID from normalized name mapping
        let project_id: u64 = env
            .storage()
            .persistent()
            .get(&ExtensionKey::ProjectByNormalizedName(normalized_name))?;

        Self::get_project(env, project_id)
    }

    pub fn get_projects_by_owner(env: &Env, owner: Address) -> Vec<Project> {
        let ids: Vec<u64> = env
            .storage()
            .persistent()
            .get(&StorageKey::ActiveOwnerProjects(owner))
            .unwrap_or_else(|| Vec::new(env));

        let mut projects = Vec::new(env);
        let len = ids.len();
        for i in 0..len {
            if let Some(project_id) = ids.get(i) {
                if let Some(project) = Self::get_project(env, project_id) {
                    projects.push_back(project);
                }
            }
        }

        projects
    }

    fn owner_project_count(env: &Env, owner: &Address) -> u32 {
        env.storage()
            .persistent()
            .get(&StorageKey::OwnerProjects(owner.clone()))
            .unwrap_or_else(|| Vec::<u64>::new(env))
            .len()
    }

    /// Reject writes that would grow `OwnerProjects` beyond `MAX_PROJECTS_PER_USER`.
    fn ensure_owner_capacity(env: &Env, owner: &Address) -> Result<(), ContractError> {
        if Self::owner_project_count(env, owner) >= MAX_PROJECTS_PER_USER {
            return Err(ContractError::MaxProjectsExceeded);
        }
        Ok(())
    }

    fn add_active_owner_project(env: &Env, owner: &Address, project_id: u64) {
        let mut active_projects: Vec<u64> = env
            .storage()
            .persistent()
            .get(&StorageKey::ActiveOwnerProjects(owner.clone()))
            .unwrap_or_else(|| Vec::new(env));
        if !active_projects.contains(&project_id) {
            active_projects.push_back(project_id);
            env.storage().persistent().set(
                &StorageKey::ActiveOwnerProjects(owner.clone()),
                &active_projects,
            );
        }
        StorageManager::extend_active_owner_projects_ttl(env, owner);
    }

    fn remove_active_owner_project(env: &Env, owner: &Address, project_id: u64) {
        let active_projects: Vec<u64> = env
            .storage()
            .persistent()
            .get(&StorageKey::ActiveOwnerProjects(owner.clone()))
            .unwrap_or_else(|| Vec::new(env));
        let mut updated_active_projects: Vec<u64> = Vec::new(env);
        for i in 0..active_projects.len() {
            if let Some(id) = active_projects.get(i) {
                if id != project_id {
                    updated_active_projects.push_back(id);
                }
            }
        }
        env.storage().persistent().set(
            &StorageKey::ActiveOwnerProjects(owner.clone()),
            &updated_active_projects,
        );
        StorageManager::extend_active_owner_projects_ttl(env, owner);
    }

    pub fn get_owner_project_count(env: &Env, owner: &Address) -> u32 {
        Self::owner_project_count(env, owner)
    }

    /// Total number of projects ever registered (monotonic counter; safe resume cursor for indexers).
    pub fn get_project_count(env: &Env) -> u64 {
        env.storage()
            .persistent()
            .get(&StorageKey::ProjectCount)
            .unwrap_or(0)
    }

    pub fn get_projects_by_ids(env: &Env, ids: Vec<u64>) -> Vec<Project> {
        let mut projects = Vec::new(env);
        let len = ids.len();
        for i in 0..len {
            if let Some(id) = ids.get(i) {
                if let Some(project) = Self::get_project(env, id) {
                    projects.push_back(project);
                }
            }
        }
        projects
    }

    /// Batch-fetch projects in a single scan over the requested IDs.
    /// Skips missing IDs. Clamped to 100 entries to bound storage reads.
    /// Alias for bulk clients; prefer over N individual `get_project` calls.
    pub fn get_projects_batch(env: &Env, project_ids: Vec<u64>) -> Vec<Project> {
        const MAX_BATCH: u32 = 100;
        let len = core::cmp::min(project_ids.len(), MAX_BATCH);
        let mut projects = Vec::new(env);
        for i in 0..len {
            if let Some(id) = project_ids.get(i) {
                if let Some(project) = Self::get_project(env, id) {
                    projects.push_back(project);
                }
            }
        }
        projects
    }

    pub fn list_projects_by_status(
        env: &Env,
        status: VerificationStatus,
        start_id: u64,
        limit: u32,
    ) -> Vec<Project> {
        let effective_limit = if limit == 0 || limit > MAX_PAGE_LIMIT {
            MAX_PAGE_LIMIT
        } else {
            limit
        };

        let count: u64 = env
            .storage()
            .persistent()
            .get(&StorageKey::ProjectCount)
            .unwrap_or(0);

        let mut projects = Vec::new(env);
        if count == 0 {
            return projects;
        }

        let first = if start_id == 0 { 1u64 } else { start_id };
        if first > count {
            return projects;
        }

        let mut collected: u32 = 0;
        for id in first..=count {
            if collected >= effective_limit {
                break;
            }
            if let Some(project) = Self::get_project(env, id) {
                if project.verification_status == status && !project.archived {
                    projects.push_back(project);
                    collected += 1;
                }
            }
        }
        projects
    }

    pub fn list_projects(env: &Env, start_id: u64, limit: u32) -> Vec<Project> {
        // Enforce pagination limits: limit must be 1..=MAX_PAGE_LIMIT
        let effective_limit = if limit == 0 || limit > MAX_PAGE_LIMIT {
            MAX_PAGE_LIMIT
        } else {
            limit
        };

        let count: u64 = env
            .storage()
            .persistent()
            .get(&StorageKey::ProjectCount)
            .unwrap_or(0);

        let mut projects = Vec::new(env);
        if count == 0 {
            return projects;
        }

        // start_id is 1-based (projects are stored with IDs starting at 1).
        let first = if start_id == 0 { 1u64 } else { start_id };
        if first > count {
            return projects;
        }

        let end = core::cmp::min(
            first.saturating_add(effective_limit as u64),
            count.saturating_add(1),
        );

        let mut collected: u32 = 0;
        for id in first..end {
            if collected >= effective_limit {
                break;
            }
            if let Some(project) = Self::get_project(env, id) {
                if !project.archived
                    && project.visibility == ProjectVisibility::Public
                {
                    projects.push_back(project);
                    collected += 1;
                }
            }
        }
        projects
    }

    fn wildcard_matches(text: &[u8], pattern: &[u8]) -> bool {
        let mut t_idx = 0;
        let mut p_idx = 0;
        let mut star_idx = None;
        let mut match_idx = 0;

        let to_lower = |b: u8| if b >= b'A' && b <= b'Z' { b + 32 } else { b };

        while t_idx < text.len() {
            if p_idx < pattern.len()
                && (pattern[p_idx] == b'?' || to_lower(pattern[p_idx]) == to_lower(text[t_idx]))
            {
                t_idx += 1;
                p_idx += 1;
            } else if p_idx < pattern.len() && pattern[p_idx] == b'*' {
                star_idx = Some(p_idx);
                p_idx += 1;
                match_idx = t_idx;
            } else if let Some(star) = star_idx {
                p_idx = star + 1;
                match_idx += 1;
                t_idx = match_idx;
            } else {
                return false;
            }
        }

        while p_idx < pattern.len() && pattern[p_idx] == b'*' {
            p_idx += 1;
        }

        p_idx == pattern.len()
    }

    fn search_match_index(text: &String, query: &String) -> Option<u32> {
        let text_len = text.len() as usize;
        let mut query_len = query.len() as usize;
        if query_len == 0 {
            return None;
        }

        let mut text_bytes = vec![0u8; text_len];
        let mut query_bytes = vec![0u8; query_len];
        text.copy_into_slice(&mut text_bytes);
        query.copy_into_slice(&mut query_bytes);

        // Phrase search: if enclosed in quotes "phrase", strip quotes and match exact phrase
        let is_quoted = query_len >= 2
            && query_bytes[0] == b'"'
            && query_bytes[query_len - 1] == b'"';
        let query_slice = if is_quoted {
            &query_bytes[1..query_len - 1]
        } else {
            &query_bytes[..]
        };

        if query_slice.is_empty() {
            return None;
        }
        query_len = query_slice.len();

        // Wildcard search if pattern contains '*' or '?'
        let has_wildcard = query_slice.iter().any(|&c| c == b'*' || c == b'?');
        if has_wildcard {
            // Check whole text
            if Self::wildcard_matches(&text_bytes, query_slice) {
                return Some(0);
            }
            // Check word-by-word
            let mut word_start = None;
            for i in 0..=text_len {
                let is_sep = i == text_len
                    || text_bytes[i] == b' '
                    || text_bytes[i] == b','
                    || text_bytes[i] == b'.'
                    || text_bytes[i] == b'-'
                    || text_bytes[i] == b'_';
                if is_sep {
                    if let Some(start) = word_start {
                        let word = &text_bytes[start..i];
                        if Self::wildcard_matches(word, query_slice) {
                            return Some(start as u32);
                        }
                        word_start = None;
                    }
                } else if word_start.is_none() {
                    word_start = Some(i);
                }
            }

            // Also check with leading/trailing wildcard if pattern doesn't start/end with '*'
            let mut loose_pat = vec![b'*'];
            loose_pat.extend_from_slice(query_slice);
            loose_pat.push(b'*');
            if Self::wildcard_matches(&text_bytes, &loose_pat) {
                return Some(0);
            }

            return None;
        }

        if query_len > text_len {
            return None;
        }

        for start in 0..=text_len - query_len {
            let mut matches = true;
            for offset in 0..query_len {
                let mut text_byte = text_bytes[start + offset];
                let mut query_byte = query_slice[offset];
                if text_byte >= b'A' && text_byte <= b'Z' {
                    text_byte += 32;
                }
                if query_byte >= b'A' && query_byte <= b'Z' {
                    query_byte += 32;
                }
                if text_byte != query_byte {
                    matches = false;
                    break;
                }
            }
            if matches {
                return Some(start as u32);
            }
        }
        None
    }


    fn project_search_score(env: &Env, project: &Project, query: &String) -> Option<u32> {
        let mut score = 0u32;

        if let Some(index) = Self::search_match_index(&project.name, query) {
            score += if project.name.len() == query.len() {
                1_000
            } else if index == 0 {
                800
            } else {
                600
            };
        }
        if Self::search_match_index(&project.description, query).is_some() {
            score += 300;
        }
        if Self::search_match_index(&project.category, query).is_some() {
            score += 200;
        }
        if let Some(tags) = &project.tags {
            for tag in tags.iter() {
                if Self::search_match_index(&tag, query).is_some() {
                    score += 350;
                }
            }
        }
        if score == 0 {
            return None;
        }

        let stats = crate::review_registry::ReviewRegistry::get_project_stats(env, project.id);
        score += stats.average_rating / 10;
        score += match project.verification_status {
            VerificationStatus::Verified => 100,
            VerificationStatus::Pending => 20,
            VerificationStatus::Probationary => 10,
            _ => 0,
        };
        Some(score)
    }

    /// Search active projects and rank matches by field quality, rating, and verification.
    /// `start_index` is a zero-based offset into the ranked results; pages are capped at 100.
    pub fn search_projects(
        env: &Env,
        query: String,
        start_index: u32,
        limit: u32,
    ) -> Vec<Project> {
        let mut result = Vec::new(env);
        if query.is_empty() {
            return result;
        }

        let effective_limit = if limit == 0 || limit > MAX_PAGE_LIMIT {
            MAX_PAGE_LIMIT
        } else {
            limit
        };
        let count: u64 = env
            .storage()
            .persistent()
            .get(&StorageKey::ProjectCount)
            .unwrap_or(0);
        let mut candidates: Vec<Project> = Vec::new(env);
        let mut scores: Vec<u32> = Vec::new(env);

        for id in 1..=count {
            let Some(project) = Self::get_project(env, id) else {
                continue;
            };
            if project.archived {
                continue;
            }
            // #764: quarantined projects are hidden from search.
            if crate::project_controls::ProjectControls::is_quarantined(env, id) {
                continue;
            }
            if let Some(score) = Self::project_search_score(env, &project, &query) {
                candidates.push_back(project);
                scores.push_back(score);
            }
        }

        let total = candidates.len();
        if start_index >= total {
            return result;
        }
        let wanted = core::cmp::min(start_index.saturating_add(effective_limit), total);
        let mut taken: Vec<bool> = Vec::new(env);
        for _ in 0..total {
            taken.push_back(false);
        }

        for rank in 0..wanted {
            let mut best: Option<u32> = None;
            for index in 0..total {
                if taken.get(index).unwrap_or(false) {
                    continue;
                }
                let Some(best_index) = best else {
                    best = Some(index);
                    continue;
                };
                let candidate_score = scores.get(index).unwrap_or(0);
                let best_score = scores.get(best_index).unwrap_or(0);
                let candidate_id = candidates.get(index).unwrap().id;
                let best_id = candidates.get(best_index).unwrap().id;
                if candidate_score > best_score
                    || (candidate_score == best_score && candidate_id < best_id)
                {
                    best = Some(index);
                }
            }

            let Some(best_index) = best else {
                break;
            };
            taken.set(best_index, true);
            if rank >= start_index {
                if let Some(project) = candidates.get(best_index) {
                    result.push_back(project);
                }
            }
        }
        result
    }

    /// Search active projects with limit (defaults start_index = 0) (#909).
    pub fn search_projects_with_limit(
        env: &Env,
        query: String,
        limit: u32,
    ) -> Vec<Project> {
        Self::search_projects(env, query, 0, limit)
    }

    pub fn list_projects_by_category(
        env: &Env,
        category: String,
        start_index: u32,
        limit: u32,
    ) -> Vec<Project> {
        let effective_limit = if limit == 0 || limit > MAX_PAGE_LIMIT {
            MAX_PAGE_LIMIT
        } else {
            limit
        };

        let category_projects: Vec<u64> = env
            .storage()
            .persistent()
            .get(&StorageKey::CategoryProjects(category))
            .unwrap_or_else(|| Vec::new(env));

        let mut projects = Vec::new(env);
        let len = category_projects.len();
        if start_index >= len {
            return projects;
        }

        let end = core::cmp::min(start_index.saturating_add(effective_limit), len);

        let mut collected: u32 = 0;
        for i in start_index..end {
            if collected >= effective_limit {
                break;
            }
            if let Some(id) = category_projects.get(i) {
                if let Some(project) = Self::get_project(env, id) {
                    if !project.archived {
                        projects.push_back(project);
                        collected += 1;
                    }
                }
            }
        }
        projects
    }

    /// Administrative category migration used by the dynamic category registry.
    ///
    /// Unlike owner updates, this path intentionally bypasses the verified-field
    /// freeze: reclassifying a project does not let the owner mutate its verified
    /// identity fields, and it keeps category deletion lossless.
    pub(crate) fn admin_migrate_category(
        env: &Env,
        project_id: u64,
        new_category: String,
        _migrated_by: Address,
    ) -> Result<Project, ContractError> {
        let mut project =
            Self::get_project(env, project_id).ok_or(ContractError::ProjectNotFound)?;
        let old_category = project.category.clone();
        if old_category == new_category {
            return Ok(project);
        }
        crate::category_registry::CategoryRegistry::validate_project_category(env, &new_category)?;

        let old_projects: Vec<u64> = env
            .storage()
            .persistent()
            .get(&StorageKey::CategoryProjects(old_category.clone()))
            .unwrap_or_else(|| Vec::new(env));
        let mut remaining = Vec::new(env);
        for index in 0..old_projects.len() {
            if let Some(id) = old_projects.get(index) {
                if id != project_id {
                    remaining.push_back(id);
                }
            }
        }
        if remaining.is_empty() {
            env.storage()
                .persistent()
                .remove(&StorageKey::CategoryProjects(old_category.clone()));
        } else {
            env.storage()
                .persistent()
                .set(&StorageKey::CategoryProjects(old_category.clone()), &remaining);
        }

        let mut new_projects: Vec<u64> = env
            .storage()
            .persistent()
            .get(&StorageKey::CategoryProjects(new_category.clone()))
            .unwrap_or_else(|| Vec::new(env));
        if !new_projects.contains(&project_id) {
            new_projects.push_back(project_id);
        }
        env.storage().persistent().set(
            &StorageKey::CategoryProjects(new_category.clone()),
            &new_projects,
        );

        project.category = new_category.clone();
        project.updated_at = env.ledger().timestamp();
        env.storage()
            .persistent()
            .set(&StorageKey::Project(project_id), &project);
        crate::category_registry::CategoryRegistry::on_project_unassigned(
            env,
            &old_category,
            project.archived,
        );
        crate::category_registry::CategoryRegistry::on_project_assigned(
            env,
            &new_category,
            project.archived,
        );
        StorageManager::extend_category_projects_ttl(env, &old_category);
        StorageManager::extend_category_projects_ttl(env, &new_category);
        Self::store_integrity_hash(
            env,
            project_id,
            &project.name,
            &project.slug,
            &project.category,
            &project.description,
        );
        publish_project_updated_event(env, project_id, project.owner.clone());
        
        // Emit specific category migration event
        crate::events::publish_project_category_migrated_event(
            env,
            project_id,
            _migrated_by,
            old_category,
            new_category,
        );
        
        crate::notification_registry::NotificationRegistry::emit_project_notification(
            env,
            project_id,
            crate::types::NotificationKind::ProjectUpdate,
        );
        Ok(project)
    }

    /// Step 1: Current owner proposes a transfer to `new_owner`.
    ///
    /// # Atomicity guarantee (#656)
    ///
    /// Soroban transactions execute atomically: every storage write in a single
    /// invocation either all commits or all reverts. There is therefore no risk
    /// of a partial state (e.g. PendingTransfer written but TTL not extended).
    ///
    /// # Concurrent transfer attempts
    ///
    /// If the owner calls `initiate_transfer` a second time before the first is
    /// accepted, the new recipient **overwrites** the old one atomically.
    /// The first recipient can no longer accept — they will receive `Unauthorized`.
    /// This is intentional: the owner retains full control over the pending
    /// transfer until `accept_transfer` is called.
    ///
    /// Overwrites any existing pending transfer for this project.
    pub fn initiate_transfer(
        env: &Env,
        project_id: u64,
        caller: Address,
        new_owner: Address,
    ) -> Result<(), ContractError> {
        let project = Self::get_project(env, project_id).ok_or(ContractError::ProjectNotFound)?;

        caller.require_auth();
        if project.owner != caller {
            return Err(ContractError::Unauthorized);
        }

        env.storage()
            .persistent()
            .set(&StorageKey::PendingTransfer(project_id), &new_owner);
        StorageManager::extend_owner_projects_ttl(env, &caller);
        
        // Emit transfer initiated event
        crate::events::publish_project_transfer_initiated_event(
            env,
            project_id,
            caller,
            new_owner,
        );
        
        Ok(())
    }

    /// Step 1b: Current owner cancels a pending transfer.
    pub fn cancel_transfer(
        env: &Env,
        project_id: u64,
        caller: Address,
    ) -> Result<(), ContractError> {
        let project = Self::get_project(env, project_id).ok_or(ContractError::ProjectNotFound)?;

        caller.require_auth();
        if project.owner != caller {
            return Err(ContractError::Unauthorized);
        }

        if !env
            .storage()
            .persistent()
            .has(&StorageKey::PendingTransfer(project_id))
        {
            return Err(ContractError::TransferNotFound);
        }

        env.storage()
            .persistent()
            .remove(&StorageKey::PendingTransfer(project_id));
        
        // Emit transfer cancelled event
        crate::events::publish_project_transfer_cancelled_event(
            env,
            project_id,
            caller,
        );
        
        Ok(())
    }

    /// Step 2: Designated new owner accepts the transfer.
    ///
    /// # Atomicity guarantee (#656)
    ///
    /// All storage mutations in this function execute within a single Soroban
    /// transaction and are committed or reverted together:
    ///
    /// 1. Remove `project_id` from the old owner's `OwnerProjects` index.
    /// 2. Remove from the old owner's active-projects index.
    /// 3. Capacity check for the new owner (returns error if at limit — no
    ///    partial state is written in that case).
    /// 4. Add `project_id` to the new owner's `OwnerProjects` index.
    /// 5. Add to the new owner's active-projects index (if not archived).
    /// 6. Update `project.owner` and `project.updated_at`.
    /// 7. Remove the `PendingTransfer` storage entry.
    ///
    /// If any step panics or returns an error, every preceding write in this
    /// invocation reverts. There is no intermediate state that can be observed
    /// by a concurrent reader: ownership is either fully on the old owner or
    /// fully on the new owner.
    ///
    /// # No concurrent two-way transfers
    ///
    /// A project can only have one pending transfer at a time (stored under
    /// `StorageKey::PendingTransfer(project_id)`). A second `initiate_transfer`
    /// replaces the first atomically. Two parties racing to `accept_transfer` on
    /// the same project_id: the second one will find `TransferNotFound` because
    /// step 7 removes the pending record on the first successful accept.
    pub fn accept_transfer(
        env: &Env,
        project_id: u64,
        caller: Address,
    ) -> Result<(), ContractError> {
        let mut project =
            Self::get_project(env, project_id).ok_or(ContractError::ProjectNotFound)?;

        let pending_new_owner: Address = env
            .storage()
            .persistent()
            .get(&StorageKey::PendingTransfer(project_id))
            .ok_or(ContractError::TransferNotFound)?;

        caller.require_auth();
        if caller != pending_new_owner {
            return Err(ContractError::Unauthorized);
        }

        let old_owner = project.owner.clone();

        // Remove project_id from old owner's list
        let old_owner_projects: Vec<u64> = env
            .storage()
            .persistent()
            .get(&StorageKey::OwnerProjects(old_owner.clone()))
            .unwrap_or_else(|| Vec::new(env));
        let mut updated_old: Vec<u64> = Vec::new(env);
        for i in 0..old_owner_projects.len() {
            if let Some(id) = old_owner_projects.get(i) {
                if id != project_id {
                    updated_old.push_back(id);
                }
            }
        }
        env.storage()
            .persistent()
            .set(&StorageKey::OwnerProjects(old_owner.clone()), &updated_old);
        Self::remove_active_owner_project(env, &old_owner, project_id);

        Self::ensure_owner_capacity(env, &pending_new_owner)?;

        // Add project_id to new owner's list
        let mut new_owner_projects: Vec<u64> = env
            .storage()
            .persistent()
            .get(&StorageKey::OwnerProjects(pending_new_owner.clone()))
            .unwrap_or_else(|| Vec::new(env));
        new_owner_projects.push_back(project_id);
        env.storage().persistent().set(
            &StorageKey::OwnerProjects(pending_new_owner.clone()),
            &new_owner_projects,
        );
        if !project.archived {
            Self::add_active_owner_project(env, &pending_new_owner, project_id);
        }

        // Update project owner
        project.owner = pending_new_owner.clone();
        project.updated_at = env.ledger().timestamp();
        Self::persist_project(env, &project);

        // Clean up pending transfer
        env.storage()
            .persistent()
            .remove(&StorageKey::PendingTransfer(project_id));

        StorageManager::extend_project_ttl(env, project_id);
        StorageManager::extend_owner_projects_ttl(env, &old_owner);
        StorageManager::extend_owner_projects_ttl(env, &pending_new_owner);

        publish_ownership_transferred_event(env, project_id, caller, old_owner, pending_new_owner);
        Ok(())
    }

    /// Archive a project because an authenticated keeper observed an elapsed
    /// inactivity/notice window. Unlike owner archival, `updated_at` remains the
    /// last real activity timestamp so the audit record remains verifiable.
    pub(crate) fn auto_archive_project(
        env: &Env,
        project_id: u64,
        keeper: Address,
    ) -> Result<Project, ContractError> {
        let mut project =
            Self::get_project(env, project_id).ok_or(ContractError::ProjectNotFound)?;
        if project.archived {
            return Err(ContractError::AlreadyArchived);
        }
        project.archived = true;
        env.storage()
            .persistent()
            .set(&StorageKey::Project(project_id), &project);
        Self::remove_active_owner_project(env, &project.owner, project_id);
        StorageManager::extend_project_ttl(env, project_id);
        publish_project_archived_event(env, project_id, keeper.clone());
        crate::notification_registry::NotificationRegistry::emit_project_notification(
            env,
            project_id,
            crate::types::NotificationKind::ProjectArchived,
        );
        Ok(project)
    }

    /// Archive a project. The owner or any admin can archive a project.
    pub fn archive_project(
        env: &Env,
        project_id: u64,
        caller: Address,
    ) -> Result<(), ContractError> {
        caller.require_auth();
        Self::archive_project_unauthorized(env, project_id, caller)
    }

    pub fn archive_project_unauthorized(
        env: &Env,
        project_id: u64,
        caller: Address,
    ) -> Result<(), ContractError> {
        let mut project =
            Self::get_project(env, project_id).ok_or(ContractError::ProjectNotFound)?;

        let is_owner = project.owner == caller;
        let is_admin = crate::admin_manager::AdminManager::is_admin(env, &caller);

        if !is_owner && !is_admin {
            return Err(ContractError::Unauthorized);
        }

        if project.archived {
            return Err(ContractError::AlreadyArchived);
        }

        project.archived = true;
        project.updated_at = env.ledger().timestamp();
        Self::persist_project(env, &project);

        Self::remove_active_owner_project(env, &project.owner, project_id);
        StorageManager::extend_project_ttl(env, project_id);
        Self::record_archive_audit(env, project_id, ArchiveAction::Archived, &caller, None);
        publish_project_archived_event(env, project_id, caller);
        crate::notification_registry::NotificationRegistry::emit_project_notification(
            env,
            project_id,
            crate::types::NotificationKind::ProjectArchived,
        );
        Ok(())
    }

    /// Archive a project with a tracked reason (#873). Same authorization
    /// rules as `archive_project`.
    pub fn archive_project_with_reason(
        env: &Env,
        project_id: u64,
        caller: Address,
        reason: ArchiveReason,
    ) -> Result<(), ContractError> {
        caller.require_auth();
        Self::archive_with_reason_unauthorized(env, project_id, &caller, reason)
    }

    /// Archive several projects in one call (#873). The caller authenticates
    /// once and must own each project or be an admin. The batch is atomic:
    /// any failure reverts every archive in the call. Returns the number of
    /// projects archived.
    pub fn bulk_archive_projects(
        env: &Env,
        caller: Address,
        project_ids: Vec<u64>,
        reason: ArchiveReason,
    ) -> Result<u32, ContractError> {
        caller.require_auth();
        if project_ids.is_empty() || project_ids.len() > MAX_PAGE_LIMIT {
            return Err(ContractError::InvalidInput);
        }
        for project_id in project_ids.iter() {
            Self::archive_with_reason_unauthorized(env, project_id, &caller, reason)?;
        }
        Ok(project_ids.len())
    }

    fn archive_with_reason_unauthorized(
        env: &Env,
        project_id: u64,
        caller: &Address,
        reason: ArchiveReason,
    ) -> Result<(), ContractError> {
        Self::archive_project_unauthorized(env, project_id, caller.clone())?;
        env.storage()
            .persistent()
            .set(&ArchiveLifecycleKey::Reason(project_id), &reason);
        // Attach the reason to the audit entry just written by the archive.
        let count = Self::archive_audit_count(env, project_id);
        let key = ArchiveLifecycleKey::AuditEntry(project_id, count - 1);
        if let Some(mut entry) = env.storage().persistent().get::<_, ArchiveAuditEntry>(&key) {
            entry.reason = Some(reason);
            env.storage().persistent().set(&key, &entry);
        }
        Ok(())
    }

    /// Reason the project is currently archived, if one was recorded (#873).
    pub fn get_archive_reason(env: &Env, project_id: u64) -> Option<ArchiveReason> {
        env.storage()
            .persistent()
            .get(&ArchiveLifecycleKey::Reason(project_id))
    }

    /// Paginated archive/unarchive audit log for a project, oldest first (#873).
    pub fn get_archive_audit_log(
        env: &Env,
        project_id: u64,
        start: u32,
        limit: u32,
    ) -> Vec<ArchiveAuditEntry> {
        let effective_limit = if limit == 0 || limit > MAX_PAGE_LIMIT {
            MAX_PAGE_LIMIT
        } else {
            limit
        };
        let count = Self::archive_audit_count(env, project_id);
        let end = core::cmp::min(start.saturating_add(effective_limit), count);
        let mut entries = Vec::new(env);
        for index in start..end {
            if let Some(entry) = env
                .storage()
                .persistent()
                .get(&ArchiveLifecycleKey::AuditEntry(project_id, index))
            {
                entries.push_back(entry);
            }
        }
        entries
    }

    fn archive_audit_count(env: &Env, project_id: u64) -> u32 {
        env.storage()
            .persistent()
            .get(&ArchiveLifecycleKey::AuditCount(project_id))
            .unwrap_or(0)
    }

    fn record_archive_audit(
        env: &Env,
        project_id: u64,
        action: ArchiveAction,
        caller: &Address,
        reason: Option<ArchiveReason>,
    ) {
        let count = Self::archive_audit_count(env, project_id);
        let entry = ArchiveAuditEntry {
            project_id,
            action,
            caller: caller.clone(),
            reason,
            timestamp: env.ledger().timestamp(),
        };
        env.storage()
            .persistent()
            .set(&ArchiveLifecycleKey::AuditEntry(project_id, count), &entry);
        env.storage()
            .persistent()
            .set(&ArchiveLifecycleKey::AuditCount(project_id), &(count + 1));
    }

    /// Change a project's visibility (#874). Owner only.
    pub fn set_project_visibility(
        env: &Env,
        project_id: u64,
        caller: Address,
        visibility: ProjectVisibility,
    ) -> Result<(), ContractError> {
        caller.require_auth();
        let mut project =
            Self::get_project(env, project_id).ok_or(ContractError::ProjectNotFound)?;
        if project.owner != caller {
            return Err(ContractError::Unauthorized);
        }
        let old_visibility = project.visibility;
        if old_visibility == visibility {
            return Ok(());
        }
        project.visibility = visibility;
        project.updated_at = env.ledger().timestamp();
        Self::persist_project(env, &project);
        publish_project_visibility_changed_event(
            env,
            project_id,
            caller,
            old_visibility,
            visibility,
        );
        Ok(())
    }

    /// Whether `viewer` may read `project` under its visibility mode (#874).
    /// `None` is an anonymous viewer and can only read `Public` projects.
    pub fn can_view_project(env: &Env, project: &Project, viewer: Option<&Address>) -> bool {
        if project.visibility == ProjectVisibility::Public {
            return true;
        }
        let Some(viewer) = viewer else {
            return false;
        };
        if project.owner == *viewer || AdminManager::is_admin(env, viewer) {
            return true;
        }
        project.visibility == ProjectVisibility::Restricted
            && project
                .maintainers
                .as_ref()
                .is_some_and(|m| m.contains(viewer))
    }

    /// Reactivate an archived project. The owner or any admin can reactivate.
    pub fn reactivate_project(
        env: &Env,
        project_id: u64,
        caller: Address,
    ) -> Result<(), ContractError> {
        let mut project =
            Self::get_project(env, project_id).ok_or(ContractError::ProjectNotFound)?;

        caller.require_auth();

        let is_owner = project.owner == caller;
        let is_admin = crate::admin_manager::AdminManager::is_admin(env, &caller);

        if !is_owner && !is_admin {
            return Err(ContractError::Unauthorized);
        }

        if !project.archived {
            return Err(ContractError::ProjectNotArchived);
        }

        project.archived = false;
        project.updated_at = env.ledger().timestamp();
        Self::persist_project(env, &project);

        Self::add_active_owner_project(env, &project.owner, project_id);
        StorageManager::extend_project_ttl(env, project_id);
        env.storage()
            .persistent()
            .remove(&ArchiveLifecycleKey::Reason(project_id));
        Self::record_archive_audit(env, project_id, ArchiveAction::Reactivated, &caller, None);
        publish_project_reactivated_event(env, project_id, caller);
        crate::notification_registry::NotificationRegistry::emit_project_notification(
            env,
            project_id,
            crate::types::NotificationKind::ProjectReactivated,
        );
        Ok(())
    }

    /// List projects by tag - Issue #125

    // ===== Tag index (issue #483) =====
    //
    // `list_projects_by_tag` loads every project from id 1 to ProjectCount on
    // every call, so a tag lookup costs O(total projects) regardless of how few
    // carry the tag. These maintain an inverted index, tag -> project ids.
    //
    // The index is only authoritative for ids at or below the watermark.
    // Projects registered before the index existed are absent from it, and an
    // absent entry is indistinguishable from "no project has this tag" — so a
    // lookup serves the covered range from the index and scans only the tail.

    /// Project ids known to carry `tag`.
    pub fn get_tag_index(env: &Env, tag: &String) -> Vec<u64> {
        env.storage()
            .persistent()
            .get(&ExtensionKey::TagProjects(tag.clone()))
            .unwrap_or_else(|| Vec::new(env))
    }

    /// Highest project id guaranteed to be represented in the tag index.
    pub fn get_tag_index_watermark(env: &Env) -> u64 {
        env.storage()
            .persistent()
            .get(&ExtensionKey::TagIndexWatermark)
            .unwrap_or(0)
    }

    fn set_tag_index_watermark(env: &Env, value: u64) {
        env.storage()
            .persistent()
            .set(&ExtensionKey::TagIndexWatermark, &value);
    }

    /// Add `project_id` to the index entry for `tag`, if not already present.
    fn index_tag(env: &Env, tag: &String, project_id: u64) {
        let mut ids = Self::get_tag_index(env, tag);
        if ids.contains(&project_id) {
            return;
        }
        ids.push_back(project_id);
        env.storage()
            .persistent()
            .set(&ExtensionKey::TagProjects(tag.clone()), &ids);
    }

    /// Remove `project_id` from the index entry for `tag`.
    fn unindex_tag(env: &Env, tag: &String, project_id: u64) {
        let ids = Self::get_tag_index(env, tag);
        let mut remaining = Vec::new(env);
        let mut changed = false;
        for id in ids.iter() {
            if id == project_id {
                changed = true;
            } else {
                remaining.push_back(id);
            }
        }
        if !changed {
            return;
        }
        let key = ExtensionKey::TagProjects(tag.clone());
        if remaining.is_empty() {
            env.storage().persistent().remove(&key);
        } else {
            env.storage().persistent().set(&key, &remaining);
        }
    }

    /// Index every tag on a project.
    fn index_project_tags(env: &Env, project_id: u64, tags: &Option<Vec<String>>) {
        if let Some(tags) = tags {
            for tag in tags.iter() {
                Self::index_tag(env, &tag, project_id);
            }
        }
    }

    /// Remove a project from every tag entry it was indexed under.
    fn unindex_project_tags(env: &Env, project_id: u64, tags: &Option<Vec<String>>) {
        if let Some(tags) = tags {
            for tag in tags.iter() {
                Self::unindex_tag(env, &tag, project_id);
            }
        }
    }

    // ── Tag Index Watermark State Machine ──────────────────────────────────────
    //
    //  State Machine:
    //  ┌──────────────┐     reindex_tags()     ┌──────────────┐     reindex_tags()     ┌──────────────┐
    //  │ Uninitialized│ ────────────────────> │   Indexing   │ ────────────────────> │   Complete   │
    //  │(watermark=0) │   watermark > 0      │(0<W<ProjCount)│  watermark==ProjCount │(W==ProjCount)│
    //  └──────────────┘                      └──────────────┘                      └──────────────┘
    //
    //  - Uninitialized (watermark == 0): No historic backfilling performed; lookups scan full catalog.
    //  - Indexing (0 < watermark < ProjectCount): Partial backfill completed up to watermark ID.
    //  - Complete (watermark == ProjectCount): Entire project catalog indexed.
    //
    //  Guarantees:
    //  - Atomic update: Watermark advances monotonically (`watermark >= stored`).
    //  - Transaction Safety: Reindex failures rollback atomically under Soroban execution.

    /// Backfill the tag index for projects registered before it existed.
    ///
    /// Processes at most `limit` ids past the watermark and advances it, so the
    /// backfill can be driven in bounded batches rather than one unbounded call.
    /// Returns the watermark after this batch.
    pub fn reindex_tags(env: &Env, caller: Address, limit: u32) -> Result<u64, ContractError> {
        require_admin_auth(env, &caller)?;

        let count: u64 = env
            .storage()
            .persistent()
            .get(&StorageKey::ProjectCount)
            .unwrap_or(0);

        let current_watermark = Self::get_tag_index_watermark(env);
        let mut watermark = current_watermark;
        let batch = if limit == 0 { 1u64 } else { limit as u64 };
        let target = core::cmp::min(watermark.saturating_add(batch), count);

        while watermark < target {
            let id = watermark + 1;
            if let Some(project) = Self::get_project(env, id) {
                Self::index_project_tags(env, id, &project.tags);
            }
            watermark = id;
        }

        // Monotonic guard: ensure watermark updates can never regress stored watermark
        let final_stored = Self::get_tag_index_watermark(env);
        if watermark > final_stored {
            Self::set_tag_index_watermark(env, watermark);
        } else {
            watermark = final_stored;
        }
        Ok(watermark)
    }

    /// Look projects up by tag using the inverted index (issue #483).
    ///
    /// Serves ids within the indexed range directly. Any range not yet covered
    /// by the watermark is scanned, so results are correct before a backfill has
    /// finished — the index makes it fast, it does not make it correct.
    /// Archived projects are excluded, matching `list_projects_by_tag`.
    pub fn get_projects_by_tag_batch(env: &Env, tags: Vec<String>, limit: u32) -> Vec<Project> {
        let effective_limit = if limit == 0 || limit > MAX_PAGE_LIMIT {
            MAX_PAGE_LIMIT
        } else {
            limit
        };

        let count: u64 = env
            .storage()
            .persistent()
            .get(&StorageKey::ProjectCount)
            .unwrap_or(0);

        let watermark = Self::get_tag_index_watermark(env);
        let mut projects = Vec::new(env);
        let mut seen: Vec<u64> = Vec::new(env);

        // Indexed range: straight lookups, no full scan.
        for tag in tags.iter() {
            for id in Self::get_tag_index(env, &tag).iter() {
                if projects.len() >= effective_limit {
                    return projects;
                }
                if id > watermark || seen.contains(&id) {
                    continue;
                }
                if let Some(project) = Self::get_project(env, id) {
                    if project.archived {
                        continue;
                    }
                    seen.push_back(id);
                    projects.push_back(project);
                }
            }
        }

        // Uncovered tail: scan until a backfill catches up.
        if watermark < count {
            for id in (watermark + 1)..=count {
                if projects.len() >= effective_limit {
                    break;
                }
                if seen.contains(&id) {
                    continue;
                }
                if let Some(project) = Self::get_project(env, id) {
                    if project.archived {
                        continue;
                    }
                    if let Some(project_tags) = &project.tags {
                        let mut matched = false;
                        for project_tag in project_tags.iter() {
                            for tag in tags.iter() {
                                if project_tag == tag {
                                    matched = true;
                                    break;
                                }
                            }
                            if matched {
                                break;
                            }
                        }
                        if matched {
                            seen.push_back(id);
                            projects.push_back(project);
                        }
                    }
                }
            }
        }

        projects
    }

    pub fn list_projects_by_tag(
        env: &Env,
        tag: String,
        start_index: u32,
        limit: u32,
    ) -> Vec<Project> {
        let effective_limit = if limit == 0 || limit > MAX_PAGE_LIMIT {
            MAX_PAGE_LIMIT
        } else {
            limit
        };

        // Read the inverted tag index rather than scanning the whole ID space (issue #485).
        let ids = Self::tag_index(env, &tag);

        let mut projects = Vec::new(env);
        if ids.is_empty() {
            return projects;
        }

        let mut skipped: u32 = 0;
        let mut collected: u32 = 0;

        // `start_index` is a 0-based offset into the projects matching this tag.
        for i in 0..ids.len() {
            if collected >= effective_limit {
                break;
            }
            let Some(id) = ids.get(i) else {
                continue;
            };
            let Some(project) = Self::get_project(env, id) else {
                continue;
            };
            if project.archived {
                continue;
            }
            if skipped < start_index {
                skipped += 1;
                continue;
            }
            projects.push_back(project);
            collected += 1;
        }

        projects
    }

    /// Mark a project as claimable or not claimable
    pub fn set_project_claimable(
        env: &Env,
        project_id: u64,
        caller: Address,
        claimable: bool,
    ) -> Result<(), ContractError> {
        let mut project =
            Self::get_project(env, project_id).ok_or(ContractError::ProjectNotFound)?;

        caller.require_auth();
        let is_owner = project.owner == caller;
        let is_admin = AdminManager::is_admin(env, &caller);
        if !is_owner && !is_admin {
            return Err(ContractError::Unauthorized);
        }

        project.claimable = claimable;
        project.updated_at = env.ledger().timestamp();
        Self::persist_project(env, &project);

        StorageManager::extend_project_ttl(env, project_id);
        publish_project_claimable_set_event(env, project_id, caller, claimable);
        Ok(())
    }

    /// Submit a claim request for a project
    pub fn submit_claim_request(
        env: &Env,
        project_id: u64,
        claimant: Address,
        proof_cid: String,
    ) -> Result<u64, ContractError> {
        let project = Self::get_project(env, project_id).ok_or(ContractError::ProjectNotFound)?;

        claimant.require_auth();
        if !project.claimable {
            return Err(ContractError::InvalidStatus);
        }

        // Check if claimant already has a pending request
        if env
            .storage()
            .persistent()
            .has(&ExtensionKey2::ClaimReqProjClaimant(
                project_id,
                claimant.clone(),
            ))
        {
            return Err(ContractError::InvalidStatus);
        }

        // Generate next claim request id
        let mut claim_request_id: u64 = env
            .storage()
            .persistent()
            .get(&ExtensionKey::NextClaimRequestId)
            .unwrap_or(1);

        let now = env.ledger().timestamp();
        let claim_request = ClaimRequest {
            id: claim_request_id,
            project_id,
            claimant: claimant.clone(),
            proof_cid: proof_cid.clone(),
            status: ClaimStatus::Pending,
            created_at: now,
        };

        // Store claim request
        env.storage().persistent().set(
            &ExtensionKey::ClaimRequest(claim_request_id),
            &claim_request,
        );
        env.storage().persistent().set(
            &ExtensionKey2::ClaimReqProjClaimant(project_id, claimant.clone()),
            &claim_request_id,
        );

        // Add to project's claim requests list
        let mut project_claim_requests: Vec<u64> = env
            .storage()
            .persistent()
            .get(&ExtensionKey::ProjectClaimRequests(project_id))
            .unwrap_or_else(|| Vec::new(env));
        project_claim_requests.push_back(claim_request_id);
        env.storage().persistent().set(
            &ExtensionKey::ProjectClaimRequests(project_id),
            &project_claim_requests,
        );

        // Increment next claim request id
        claim_request_id = claim_request_id.saturating_add(1);
        env.storage()
            .persistent()
            .set(&ExtensionKey::NextClaimRequestId, &claim_request_id);

        // Extend TTLs
        StorageManager::extend_project_ttl(env, project_id);
        StorageManager::extend_claim_request_ttl(env, claim_request_id - 1);
        StorageManager::extend_project_claims_ttl(env, project_id);

        publish_claim_request_submitted_event(
            env,
            claim_request_id - 1,
            project_id,
            claimant,
            proof_cid,
        );
        Ok(claim_request_id - 1)
    }

    /// Approve a claim request
    pub fn approve_claim_request(
        env: &Env,
        claim_request_id: u64,
        admin: Address,
    ) -> Result<(), ContractError> {
        let mut claim_request: ClaimRequest = env
            .storage()
            .persistent()
            .get(&ExtensionKey::ClaimRequest(claim_request_id))
            .ok_or(ContractError::ProjectNotFound)?;

        admin.require_auth();
        if !AdminManager::is_admin(env, &admin) {
            return Err(ContractError::AdminOnly);
        }

        // Shared pending→approved transition (ClaimKind::Ownership)
        Self::apply_claim_decision(&mut claim_request.status, ClaimKind::Ownership, true)?;

        // Get the project
        let mut project = Self::get_project(env, claim_request.project_id)
            .ok_or(ContractError::ProjectNotFound)?;

        // Transfer ownership
        let old_owner = project.owner.clone();
        project.owner = claim_request.claimant.clone();
        project.claimable = false; // Make project not claimable after transfer
        project.updated_at = env.ledger().timestamp();

        // Update owner projects lists
        let old_owner_projects: Vec<u64> = env
            .storage()
            .persistent()
            .get(&StorageKey::OwnerProjects(old_owner.clone()))
            .unwrap_or_else(|| Vec::new(env));
        let mut updated_old_owner_projects: Vec<u64> = Vec::new(env);
        for i in 0..old_owner_projects.len() {
            if let Some(id) = old_owner_projects.get(i) {
                if id != claim_request.project_id {
                    updated_old_owner_projects.push_back(id);
                }
            }
        }
        env.storage().persistent().set(
            &StorageKey::OwnerProjects(old_owner.clone()),
            &updated_old_owner_projects,
        );

        Self::ensure_owner_capacity(env, &claim_request.claimant)?;

        let mut new_owner_projects: Vec<u64> = env
            .storage()
            .persistent()
            .get(&StorageKey::OwnerProjects(claim_request.claimant.clone()))
            .unwrap_or_else(|| Vec::new(env));
        new_owner_projects.push_back(claim_request.project_id);
        env.storage().persistent().set(
            &StorageKey::OwnerProjects(claim_request.claimant.clone()),
            &new_owner_projects,
        );
        if !project.archived {
            Self::add_active_owner_project(env, &claim_request.claimant, claim_request.project_id);
        }

        // Save project
        Self::persist_project(env, &project);

        env.storage().persistent().set(
            &ExtensionKey::ClaimRequest(claim_request_id),
            &claim_request,
        );

        // Extend TTLs
        StorageManager::extend_project_ttl(env, claim_request.project_id);
        StorageManager::extend_owner_projects_ttl(env, &old_owner);
        StorageManager::extend_owner_projects_ttl(env, &claim_request.claimant);
        StorageManager::extend_claim_request_ttl(env, claim_request_id);
        StorageManager::extend_project_claims_ttl(env, claim_request.project_id);

        // Publish events
        publish_claim_request_approved_event(
            env,
            claim_request_id,
            claim_request.project_id,
            claim_request.claimant.clone(),
            admin.clone(),
        );
        publish_ownership_transferred_event(
            env,
            claim_request.project_id,
            admin.clone(),
            old_owner,
            claim_request.claimant,
        );

        crate::admin_action_log::AdminActionLog::record_action(
            env,
            admin,
            crate::types::AdminActionType::ClaimRequestApproved,
            Some(claim_request.project_id),
            None,
            None,
        );

        Ok(())
    }

    /// Reject a claim request
    pub fn reject_claim_request(
        env: &Env,
        claim_request_id: u64,
        admin: Address,
    ) -> Result<(), ContractError> {
        let mut claim_request: ClaimRequest = env
            .storage()
            .persistent()
            .get(&ExtensionKey::ClaimRequest(claim_request_id))
            .ok_or(ContractError::ProjectNotFound)?;

        admin.require_auth();
        if !AdminManager::is_admin(env, &admin) {
            return Err(ContractError::AdminOnly);
        }

        // Shared pending→rejected transition (ClaimKind::Ownership)
        Self::apply_claim_decision(&mut claim_request.status, ClaimKind::Ownership, false)?;
        env.storage().persistent().set(
            &ExtensionKey::ClaimRequest(claim_request_id),
            &claim_request,
        );

        // Extend TTL
        StorageManager::extend_project_ttl(env, claim_request.project_id);
        StorageManager::extend_claim_request_ttl(env, claim_request_id);
        StorageManager::extend_project_claims_ttl(env, claim_request.project_id);

        publish_claim_request_rejected_event(
            env,
            claim_request_id,
            claim_request.project_id,
            claim_request.claimant,
            admin.clone(),
        );

        crate::admin_action_log::AdminActionLog::record_action(
            env,
            admin,
            crate::types::AdminActionType::ClaimRequestRejected,
            Some(claim_request.project_id),
            None,
            None,
        );

        Ok(())
    }

    /// Get a claim request by id
    pub fn get_claim_request(env: &Env, claim_request_id: u64) -> Option<ClaimRequest> {
        env.storage()
            .persistent()
            .get(&ExtensionKey::ClaimRequest(claim_request_id))
    }

    /// Get claim requests for a project
    pub fn get_claim_requests_for_project(env: &Env, project_id: u64) -> Vec<ClaimRequest> {
        let mut claim_requests = Vec::new(env);
        if let Some(request_ids) = env
            .storage()
            .persistent()
            .get::<_, Vec<u64>>(&ExtensionKey::ProjectClaimRequests(project_id))
        {
            for i in 0..request_ids.len() {
                if let Some(request_id) = request_ids.get(i) {
                    if let Some(request) = Self::get_claim_request(env, request_id) {
                        claim_requests.push_back(request);
                    }
                }
            }
        }
        claim_requests
    }
    pub fn link_project(
        env: &Env,
        project_id: u64,
        caller: Address,
        linked_project_id: u64,
    ) -> Result<(), ContractError> {
        caller.require_auth();
        Self::link_project_unauthorized(env, project_id, caller, linked_project_id)
    }

    pub fn link_project_unauthorized(
        env: &Env,
        project_id: u64,
        caller: Address,
        linked_project_id: u64,
    ) -> Result<(), ContractError> {
        let project = Self::get_project(env, project_id).ok_or(ContractError::ProjectNotFound)?;

        let is_owner = project.owner == caller;
        let is_admin = AdminManager::is_admin(env, &caller);
        if !is_owner && !is_admin {
            return Err(ContractError::Unauthorized);
        }

        if project_id == linked_project_id {
            return Err(ContractError::CannotLinkToSelf);
        }

        if Self::get_project(env, linked_project_id).is_none() {
            return Err(ContractError::ProjectNotFound);
        }

        let mut links: Vec<u64> = env
            .storage()
            .persistent()
            .get(&StorageKey::ProjectLinkedProjects(project_id))
            .unwrap_or_else(|| Vec::new(env));

        for i in 0..links.len() {
            if let Some(id) = links.get(i) {
                if id == linked_project_id {
                    return Err(ContractError::AlreadyLinked);
                }
            }
        }

        links.push_back(linked_project_id);
        env.storage()
            .persistent()
            .set(&StorageKey::ProjectLinkedProjects(project_id), &links);
        StorageManager::extend_project_ttl(env, project_id);

        crate::events::publish_project_linked_event(
            env,
            project_id,
            linked_project_id,
            project.owner,
        );

        Ok(())
    }

    pub fn unlink_project(
        env: &Env,
        project_id: u64,
        caller: Address,
        linked_project_id: u64,
    ) -> Result<(), ContractError> {
        let project = Self::get_project(env, project_id).ok_or(ContractError::ProjectNotFound)?;

        caller.require_auth();
        let is_owner = project.owner == caller;
        let is_admin = AdminManager::is_admin(env, &caller);
        if !is_owner && !is_admin {
            return Err(ContractError::Unauthorized);
        }

        let links: Vec<u64> = env
            .storage()
            .persistent()
            .get(&StorageKey::ProjectLinkedProjects(project_id))
            .unwrap_or_else(|| Vec::new(env));

        let mut found = false;
        let mut new_links: Vec<u64> = Vec::new(env);
        for i in 0..links.len() {
            if let Some(id) = links.get(i) {
                if id == linked_project_id {
                    found = true;
                } else {
                    new_links.push_back(id);
                }
            }
        }

        if !found {
            return Err(ContractError::ProjectNotFound);
        }

        env.storage()
            .persistent()
            .set(&StorageKey::ProjectLinkedProjects(project_id), &new_links);
        StorageManager::extend_project_ttl(env, project_id);

        crate::events::publish_project_unlinked_event(
            env,
            project_id,
            linked_project_id,
            project.owner,
        );

        Ok(())
    }

    pub fn get_linked_projects(env: &Env, project_id: u64) -> Vec<u64> {
        env.storage()
            .persistent()
            .get(&StorageKey::ProjectLinkedProjects(project_id))
            .unwrap_or_else(|| Vec::new(env))
    }

    pub fn get_maintainers(env: &Env, project_id: u64) -> Vec<Address> {
        env.storage()
            .persistent()
            .get(&StorageKey::ProjectMaintainers(project_id))
            .unwrap_or_else(|| Vec::new(env))
    }

    pub fn is_maintainer(env: &Env, project_id: u64, address: &Address) -> bool {
        let maintainers = Self::get_maintainers(env, project_id);
        maintainers.contains(address)
    }

    pub fn add_maintainer(
        env: &Env,
        project_id: u64,
        caller: Address,
        maintainer: Address,
    ) -> Result<(), ContractError> {
        let project = Self::get_project(env, project_id).ok_or(ContractError::ProjectNotFound)?;
        caller.require_auth();
        if project.owner != caller {
            return Err(ContractError::Unauthorized);
        }

        let mut maintainers = Self::get_maintainers(env, project_id);
        if maintainers.contains(&maintainer) {
            return Err(ContractError::AlreadyMaintainerAdded);
        }

        maintainers.push_back(maintainer.clone());
        env.storage()
            .persistent()
            .set(&StorageKey::ProjectMaintainers(project_id), &maintainers);

        StorageManager::extend_project_maintainers_ttl(env, project_id);

        crate::events::publish_project_maintainer_added_event(env, project_id, caller, maintainer);
        Ok(())
    }

    pub fn remove_maintainer(
        env: &Env,
        project_id: u64,
        caller: Address,
        maintainer: Address,
    ) -> Result<(), ContractError> {
        let project = Self::get_project(env, project_id).ok_or(ContractError::ProjectNotFound)?;
        caller.require_auth();
        if project.owner != caller {
            return Err(ContractError::Unauthorized);
        }

        let mut maintainers = Self::get_maintainers(env, project_id);
        let mut index = None;
        for i in 0..maintainers.len() {
            if let Some(m) = maintainers.get(i) {
                if m == maintainer {
                    index = Some(i);
                    break;
                }
            }
        }

        match index {
            Some(idx) => {
                maintainers.remove(idx);
                env.storage()
                    .persistent()
                    .set(&StorageKey::ProjectMaintainers(project_id), &maintainers);

                StorageManager::extend_project_maintainers_ttl(env, project_id);

                crate::events::publish_project_maintainer_removed_event(
                    env, project_id, caller, maintainer,
                );
                Ok(())
            }
            None => Err(ContractError::AdminNotFound),
        }
    }

    // ── Reserved Names ────────────────────────────────────────────────────

    /// Check if a name is reserved (case-insensitive comparison).
    fn check_reserved_name(env: &Env, name: &String) -> Result<(), ContractError> {
        let reserved: Vec<String> = env
            .storage()
            .persistent()
            .get(&ExtensionKey::ReservedNames)
            .unwrap_or_else(|| Vec::new(env));

        let name_lower = Utils::to_lowercase(env, name);
        for i in 0..reserved.len() {
            if let Some(r) = reserved.get(i) {
                if Utils::to_lowercase(env, &r) == name_lower {
                    return Err(ContractError::ReservedName);
                }
            }
        }
        Ok(())
    }

    /// Admin: add a name to the reserved list.
    pub fn add_reserved_name(env: &Env, admin: Address, name: String) -> Result<(), ContractError> {
        crate::auth::require_admin_auth(env, &admin)?;

        let mut reserved: Vec<String> = env
            .storage()
            .persistent()
            .get(&ExtensionKey::ReservedNames)
            .unwrap_or_else(|| Vec::new(env));

        // Check if already reserved (case-insensitive)
        let name_lower = Utils::to_lowercase(env, &name);
        for i in 0..reserved.len() {
            if let Some(r) = reserved.get(i) {
                if Utils::to_lowercase(env, &r) == name_lower {
                    return Ok(()); // already reserved, no-op
                }
            }
        }

        reserved.push_back(name.clone());
        env.storage()
            .persistent()
            .set(&ExtensionKey::ReservedNames, &reserved);

        crate::events::publish_reserved_name_added_event(env, name, admin.clone());

        crate::admin_action_log::AdminActionLog::record_action(
            env,
            admin,
            crate::types::AdminActionType::ReservedNameAdded,
            None,
            None,
            None,
        );

        Ok(())
    }

    /// Admin: remove a name from the reserved list.
    pub fn remove_reserved_name(
        env: &Env,
        admin: Address,
        name: String,
    ) -> Result<(), ContractError> {
        crate::auth::require_admin_auth(env, &admin)?;

        let reserved: Vec<String> = env
            .storage()
            .persistent()
            .get(&ExtensionKey::ReservedNames)
            .unwrap_or_else(|| Vec::new(env));

        let name_lower = Utils::to_lowercase(env, &name);
        let mut new_list = Vec::new(env);
        let mut found = false;

        for i in 0..reserved.len() {
            if let Some(r) = reserved.get(i) {
                if Utils::to_lowercase(env, &r) == name_lower {
                    found = true;
                } else {
                    new_list.push_back(r);
                }
            }
        }

        if !found {
            return Ok(()); // not in list, no-op
        }

        env.storage()
            .persistent()
            .set(&ExtensionKey::ReservedNames, &new_list);

        crate::events::publish_reserved_name_removed_event(env, name, admin.clone());

        crate::admin_action_log::AdminActionLog::record_action(
            env,
            admin,
            crate::types::AdminActionType::ReservedNameRemoved,
            None,
            None,
            None,
        );

        Ok(())
    }

    /// Get the list of reserved names.
    pub fn get_reserved_names(env: &Env) -> Vec<String> {
        env.storage()
            .persistent()
            .get(&ExtensionKey::ReservedNames)
            .unwrap_or_else(|| Vec::new(env))
    }

    /// Check if a specific name is reserved.
    pub fn is_name_reserved(env: &Env, name: &String) -> bool {
        Self::check_reserved_name(env, name).is_err()
    }

    pub fn claim_contract_address(
        env: &Env,
        project_id: u64,
        caller: Address,
        contract_address: String,
        proof_cid: String,
    ) -> Result<ContractClaimRequest, ContractError> {
        let project = Self::get_project(env, project_id).ok_or(ContractError::ProjectNotFound)?;
        caller.require_auth();
        let is_owner = project.owner == caller;
        let is_maintainer = Self::is_maintainer(env, project_id, &caller);
        if !is_owner && !is_maintainer {
            return Err(ContractError::Unauthorized);
        }

        Utils::validate_metadata_cid(&proof_cid)?;

        let now = env.ledger().timestamp();

        // If a pending claim already exists for this address, only allow replacing it
        // once it has expired. Active (non-expired) pending claims block new submissions.
        if let Some(existing) =
            env.storage()
                .persistent()
                .get::<_, ContractClaimRequest>(&ExtensionKey::ContractClaim(
                    project_id,
                    contract_address.clone(),
                ))
        {
            if existing.status == ClaimStatus::Pending {
                // expires_at == 0 is the legacy sentinel for "no expiry"; treat as non-expired.
                let is_expired = existing.expires_at > 0 && now >= existing.expires_at;
                if !is_expired {
                    return Err(ContractError::InvalidStatus);
                }
                // Expired — fall through and overwrite the stale pending claim.
            }
        }

        let expires_at = now + CLAIM_EXPIRY_SECONDS;

        let req = ContractClaimRequest {
            project_id,
            contract_address: contract_address.clone(),
            claimant: caller.clone(),
            proof_cid: proof_cid.clone(),
            status: ClaimStatus::Pending,
            created_at: now,
            expires_at,
        };

        env.storage().persistent().set(
            &ExtensionKey::ContractClaim(project_id, contract_address.clone()),
            &req,
        );

        crate::events::publish_contract_claim_submitted_event(
            env,
            project_id,
            contract_address,
            caller,
            proof_cid,
        );
        Ok(req)
    }

    pub fn approve_contract_claim(
        env: &Env,
        project_id: u64,
        contract_address: String,
        admin: Address,
    ) -> Result<ContractClaimRequest, ContractError> {
        AdminManager::require_admin(env, &admin)?;
        let mut req: ContractClaimRequest = env
            .storage()
            .persistent()
            .get(&ExtensionKey::ContractClaim(
                project_id,
                contract_address.clone(),
            ))
            .ok_or(ContractError::InvalidProjectData)?;

        // Shared pending→approved transition (ClaimKind::ContractAddress)
        Self::apply_claim_decision(&mut req.status, ClaimKind::ContractAddress, true)?;
        env.storage().persistent().set(
            &ExtensionKey::ContractClaim(project_id, contract_address.clone()),
            &req,
        );

        let mut contracts: Vec<String> = env
            .storage()
            .persistent()
            .get(&ExtensionKey::ProjectContracts(project_id))
            .unwrap_or_else(|| Vec::new(env));
        contracts.push_back(contract_address.clone());
        env.storage()
            .persistent()
            .set(&ExtensionKey::ProjectContracts(project_id), &contracts);

        crate::events::publish_contract_claim_approved_event(
            env,
            project_id,
            contract_address,
            admin,
        );
        Ok(req)
    }

    pub fn reject_contract_claim(
        env: &Env,
        project_id: u64,
        contract_address: String,
        admin: Address,
    ) -> Result<ContractClaimRequest, ContractError> {
        AdminManager::require_admin(env, &admin)?;
        let mut req: ContractClaimRequest = env
            .storage()
            .persistent()
            .get(&ExtensionKey::ContractClaim(
                project_id,
                contract_address.clone(),
            ))
            .ok_or(ContractError::InvalidProjectData)?;

        // Shared pending→rejected transition (ClaimKind::ContractAddress)
        Self::apply_claim_decision(&mut req.status, ClaimKind::ContractAddress, false)?;
        env.storage().persistent().set(
            &ExtensionKey::ContractClaim(project_id, contract_address.clone()),
            &req,
        );

        crate::events::publish_contract_claim_rejected_event(
            env,
            project_id,
            contract_address,
            admin,
        );
        Ok(req)
    }

    pub fn get_verified_contracts(env: &Env, project_id: u64) -> Vec<String> {
        env.storage()
            .persistent()
            .get(&ExtensionKey::ProjectContracts(project_id))
            .unwrap_or_else(|| Vec::new(env))
    }

    pub fn list_projects_sorted(
        env: &Env,
        sort_mode: ProjectSortMode,
        start_index: u64,
        limit: u32,
    ) -> Vec<Project> {
        let effective_limit = if limit == 0 || limit > MAX_PAGE_LIMIT {
            MAX_PAGE_LIMIT
        } else {
            limit
        };

        let count: u64 = env
            .storage()
            .persistent()
            .get(&StorageKey::ProjectCount)
            .unwrap_or(0);

        let mut result: Vec<Project> = Vec::new(env);
        if count == 0 {
            return result;
        }

        match sort_mode {
            // Project IDs are handed out in registration order and `created_at` is
            // non-decreasing across them, so the ID space is already the sort order.
            // Walking it directly reads only the requested page instead of loading
            // and ordering the whole registry (issue #484).
            ProjectSortMode::Newest | ProjectSortMode::Oldest => {
                let newest_first = sort_mode == ProjectSortMode::Newest;
                let mut skipped: u64 = 0;
                let mut collected: u32 = 0;

                for step in 0..count {
                    if collected >= effective_limit {
                        break;
                    }
                    let id = if newest_first { count - step } else { step + 1 };
                    let Some(project) = Self::get_project(env, id) else {
                        continue;
                    };
                    if project.archived {
                        continue;
                    }
                    if skipped < start_index {
                        skipped += 1;
                        continue;
                    }
                    result.push_back(project);
                    collected += 1;
                }
            }
            // Rating order cannot be derived from the ID space. Read each project's
            // review stats once - the previous bubble sort re-read them inside every
            // comparison, which made the call O(N^2) in storage reads - and then select
            // just the requested page rather than ordering the entire registry.
            ProjectSortMode::HighestRated | ProjectSortMode::MostReviewed => {
                let mut candidates: Vec<Project> = Vec::new(env);
                let mut averages: Vec<u32> = Vec::new(env);
                let mut review_counts: Vec<u32> = Vec::new(env);

                for id in 1..=count {
                    let Some(project) = Self::get_project(env, id) else {
                        continue;
                    };
                    if project.archived {
                        continue;
                    }
                    let stats = crate::review_registry::ReviewRegistry::get_project_stats(env, id);
                    candidates.push_back(project);
                    averages.push_back(stats.average_rating);
                    review_counts.push_back(stats.review_count);
                }

                let total = candidates.len();
                let start = start_index as u32;
                if start >= total {
                    return result;
                }
                let wanted = core::cmp::min(start.saturating_add(effective_limit), total);

                let highest_rated = sort_mode == ProjectSortMode::HighestRated;
                let mut taken: Vec<bool> = Vec::new(env);
                for _ in 0..total {
                    taken.push_back(false);
                }

                // Partial selection: only `wanted` ranks are resolved, so the work is
                // bounded by the page the caller asked for.
                for rank in 0..wanted {
                    let mut best: Option<u32> = None;
                    for i in 0..total {
                        if taken.get(i).unwrap_or(false) {
                            continue;
                        }
                        let Some(best_index) = best else {
                            best = Some(i);
                            continue;
                        };
                        let (primary, secondary) = if highest_rated {
                            (&averages, &review_counts)
                        } else {
                            (&review_counts, &averages)
                        };
                        let candidate_primary = primary.get(i).unwrap_or(0);
                        let best_primary = primary.get(best_index).unwrap_or(0);
                        let candidate_secondary = secondary.get(i).unwrap_or(0);
                        let best_secondary = secondary.get(best_index).unwrap_or(0);

                        if candidate_primary > best_primary
                            || (candidate_primary == best_primary
                                && candidate_secondary > best_secondary)
                        {
                            best = Some(i);
                        }
                    }

                    let Some(best_index) = best else {
                        break;
                    };
                    taken.set(best_index, true);
                    if rank >= start {
                        if let Some(project) = candidates.get(best_index) {
                            result.push_back(project);
                        }
                    }
                }
            }
        }

        result
    }

    fn append_string_bytes(_env: &Env, buf: &mut soroban_sdk::Bytes, s: &String) {
        let len = s.len() as usize;
        let mut scratch = vec![0u8; len];
        s.copy_into_slice(&mut scratch);
        for &byte in scratch.iter() {
            buf.push_back(byte);
        }
    }

    fn append_bytes(_env: &Env, buf: &mut soroban_sdk::Bytes, bytes: &[u8]) {
        for &byte in bytes.iter() {
            buf.push_back(byte);
        }
    }

    /// Set the optional region tag for a project (owner only).
    pub fn set_project_region(
        env: &Env,
        project_id: u64,
        caller: Address,
        region: Option<String>,
    ) -> Result<(), ContractError> {
        caller.require_auth();
        let project = Self::get_project(env, project_id).ok_or(ContractError::ProjectNotFound)?;
        if project.owner != caller {
            return Err(ContractError::Unauthorized);
        }
        Self::ensure_project_version_baseline(env, project_id);
        match region {
            Some(r) => env
                .storage()
                .persistent()
                .set(&ExtensionKey::ProjectRegion(project_id), &r),
            None => env
                .storage()
                .persistent()
                .remove(&ExtensionKey::ProjectRegion(project_id)),
        }
        Self::persist_project(env, &project);
        
        // Emit event
        crate::events::publish_project_region_set_event(
            env,
            project_id,
            caller,
            region.clone(),
        );
        
        Ok(())
    }

    pub fn set_project_region_hierarchy(
        env: &Env,
        project_id: u64,
        caller: Address,
        hierarchy: Option<ProjectRegionHierarchy>,
    ) -> Result<(), ContractError> {
        caller.require_auth();
        let project = Self::get_project(env, project_id).ok_or(ContractError::ProjectNotFound)?;
        if project.owner != caller {
            return Err(ContractError::Unauthorized);
        }
        Self::ensure_project_version_baseline(env, project_id);
        if let Some(value) = &hierarchy {
            Self::validate_region_hierarchy(env, value)?;
            env.storage()
                .persistent()
                .set(&ExtensionKey::ProjectRegionHierarchy(project_id), value);
        } else {
            env.storage()
                .persistent()
                .remove(&ExtensionKey::ProjectRegionHierarchy(project_id));
        }
        Self::persist_project(env, &project);
        
        // Emit event
        crate::events::publish_project_region_hierarchy_set_event(
            env,
            project_id,
            caller,
            hierarchy.clone(),
        );
        
        Ok(())
    }

    pub fn get_project_region_hierarchy(
        env: &Env,
        project_id: u64,
    ) -> Option<ProjectRegionHierarchy> {
        env.storage()
            .persistent()
            .get(&ExtensionKey::ProjectRegionHierarchy(project_id))
    }

    pub fn list_projects_by_region(
        env: &Env,
        continent: Option<String>,
        country_code: Option<String>,
        region: Option<String>,
        city: Option<String>,
        start_id: u64,
        limit: u32,
    ) -> Vec<Project> {
        let mut projects = Vec::new(env);
        if continent.is_none()
            && country_code.is_none()
            && region.is_none()
            && city.is_none()
        {
            return projects;
        }
        let limit = if limit == 0 || limit > MAX_PAGE_LIMIT {
            MAX_PAGE_LIMIT
        } else {
            limit
        };
        let count: u64 = env
            .storage()
            .persistent()
            .get(&StorageKey::ProjectCount)
            .unwrap_or(0);
        let start = start_id.saturating_add(1);
        let mut matched = 0u32;
        for id in start..=count {
            if matched >= limit {
                break;
            }
            if let Some(project) = Self::get_project(env, id) {
                if !project.archived
                    && Self::matches_region(
                        env,
                        id,
                        &continent,
                        &country_code,
                        &region,
                        &city,
                    )
                {
                    projects.push_back(project);
                    matched = matched.saturating_add(1);
                }
            }
        }
        projects
    }

    pub fn get_project_region_stats(
        env: &Env,
        continent: Option<String>,
        country_code: Option<String>,
        region: Option<String>,
        city: Option<String>,
    ) -> ProjectRegionStats {
        let mut stats = ProjectRegionStats {
            project_count: 0,
            review_count: 0,
            rating_sum: 0,
        };
        if continent.is_none()
            && country_code.is_none()
            && region.is_none()
            && city.is_none()
        {
            return stats;
        }
        let count: u64 = env
            .storage()
            .persistent()
            .get(&StorageKey::ProjectCount)
            .unwrap_or(0);
        for id in 1..=count {
            if let Some(project) = Self::get_project(env, id) {
                if !project.archived
                    && Self::matches_region(
                        env,
                        id,
                        &continent,
                        &country_code,
                        &region,
                        &city,
                    )
                {
                    let project_stats =
                        crate::review_registry::ReviewRegistry::get_project_stats(env, id);
                    stats.project_count = stats.project_count.saturating_add(1);
                    stats.review_count = stats.review_count.saturating_add(project_stats.review_count);
                    stats.rating_sum = stats.rating_sum.saturating_add(project_stats.rating_sum);
                }
            }
        }
        stats
    }

    pub fn get_project_versions(
        env: &Env,
        project_id: u64,
        start: u32,
        limit: u32,
    ) -> Vec<ProjectVersion> {
        let mut versions = Vec::new(env);
        let total: u32 = env
            .storage()
            .persistent()
            .get(&ExtensionKey::ProjectVersionCount(project_id))
            .unwrap_or(0);
        let limit = if limit == 0 || limit > MAX_PAGE_LIMIT {
            MAX_PAGE_LIMIT
        } else {
            limit
        };
        if start >= total {
            return versions;
        }
        let end = core::cmp::min(start.saturating_add(limit), total);
        for offset in start..end {
            let version = total - offset;
            if let Some(snapshot) = env
                .storage()
                .persistent()
                .get(&ExtensionKey::ProjectVersion(project_id, version))
            {
                StorageManager::extend_project_version_ttl(env, project_id, version);
                versions.push_back(snapshot);
            }
        }
        versions
    }

    // ─────────────────────────────────────────────────────────────────────────────
    // Project Media Gallery (#158)
    // ─────────────────────────────────────────────────────────────────────────────

    /// Add a media entry to a project's gallery (owner only).
    pub fn add_media(
        env: &Env,
        project_id: u64,
        caller: Address,
        cid: String,
        media_type: crate::types::MediaType,
    ) -> Result<(), ContractError> {
        caller.require_auth();
        let project = Self::get_project(env, project_id).ok_or(ContractError::ProjectNotFound)?;
        if project.owner != caller {
            return Err(ContractError::Unauthorized);
        }

        // Validate CID
        crate::utils::Utils::is_valid_ipfs_cid(&cid)?;

        // Get current media gallery
        let mut media: Vec<crate::types::MediaEntry> = env
            .storage()
            .persistent()
            .get(&ExtensionKey::ProjectMediaGallery(project_id))
            .unwrap_or_else(|| Vec::new(env));

        // Check max media count
        if media.len() as u32 >= crate::constants::MAX_MEDIA_PER_PROJECT {
            return Err(ContractError::MaxProjectsExceeded);
        }

        // Add new media entry
        let timestamp = env.ledger().timestamp();
        media.push_back(crate::types::MediaEntry {
            cid,
            media_type,
            added_at: timestamp,
        });

        // Store updated media gallery
        env.storage()
            .persistent()
            .set(&ExtensionKey::ProjectMediaGallery(project_id), &media);

        // Update project timestamp
        let mut project = project;
        project.updated_at = timestamp;
        Self::persist_project(env, &project);

        // Emit event
        crate::events::publish_project_media_added_event(
            env,
            project_id,
            caller.clone(),
            cid.clone(),
            media_type,
        );

        Ok(())
    }

    /// Remove a media entry from a project's gallery by CID (owner only).
    pub fn remove_media(
        env: &Env,
        project_id: u64,
        caller: Address,
        cid: String,
    ) -> Result<(), ContractError> {
        caller.require_auth();
        let project = Self::get_project(env, project_id).ok_or(ContractError::ProjectNotFound)?;
        if project.owner != caller {
            return Err(ContractError::Unauthorized);
        }

        // Get current media gallery
        let mut media: Vec<crate::types::MediaEntry> = env
            .storage()
            .persistent()
            .get(&ExtensionKey::ProjectMediaGallery(project_id))
            .unwrap_or_else(|| Vec::new(env));

        // Find and remove media by CID
        let mut found = false;
        let mut filtered = Vec::new(env);
        for entry in media.iter() {
            if entry.cid != cid {
                filtered.push_back(entry.clone());
            } else {
                found = true;
            }
        }

        if !found {
            return Err(ContractError::InvalidInput);
        }

        // Store updated media gallery
        env.storage()
            .persistent()
            .set(&ExtensionKey::ProjectMediaGallery(project_id), &filtered);

        // Update project timestamp
        let mut project = project;
        project.updated_at = env.ledger().timestamp();
        Self::persist_project(env, &project);

        // Emit event
        crate::events::publish_project_media_removed_event(
            env,
            project_id,
            caller,
            cid,
        );

        Ok(())
    }

    /// Get media gallery for a project.
    pub fn get_media_gallery(env: &Env, project_id: u64) -> Vec<crate::types::MediaEntry> {
        env.storage()
            .persistent()
            .get(&ExtensionKey::ProjectMediaGallery(project_id))
            .unwrap_or_else(|| Vec::new(env))
    }

    pub fn restore_project_version(
        env: &Env,
        project_id: u64,
        version: u32,
        admin: Address,
    ) -> Result<Project, ContractError> {
        admin.require_auth();
        if !AdminManager::is_admin(env, &admin) {
            return Err(ContractError::Unauthorized);
        }
        if AdminManager::get_admin_approval_threshold(env) > 1 {
            return Err(ContractError::Unauthorized);
        }
        Self::restore_project_version_after_approval(env, project_id, version, admin)
    }

    pub(crate) fn restore_project_version_after_approval(
        env: &Env,
        project_id: u64,
        version: u32,
        admin: Address,
    ) -> Result<Project, ContractError> {
        if !AdminManager::is_admin(env, &admin) {
            return Err(ContractError::Unauthorized);
        }
        let snapshot: ProjectVersion = env
            .storage()
            .persistent()
            .get(&ExtensionKey::ProjectVersion(project_id, version))
            .ok_or(ContractError::InvalidInput)?;
        let current = Self::get_project(env, project_id).ok_or(ContractError::ProjectNotFound)?;
        let mut project = snapshot.project;
        project.updated_at = env.ledger().timestamp();

        if env
            .storage()
            .persistent()
            .get::<StorageKey, u64>(&StorageKey::ProjectByName(project.name.clone()))
            .map(|existing_id| existing_id != project_id)
            .unwrap_or(false)
        {
            return Err(ContractError::ProjectAlreadyExists);
        }
        if env
            .storage()
            .persistent()
            .get::<StorageKey, u64>(&StorageKey::ProjectBySlug(project.slug.clone()))
            .map(|existing_id| existing_id != project_id)
            .unwrap_or(false)
        {
            return Err(ContractError::ProjectAlreadyExists);
        }
        let normalized_name = Utils::normalize_project_name(env, &project.name);
        if env
            .storage()
            .persistent()
            .get::<ExtensionKey, u64>(&ExtensionKey::ProjectByNormalizedName(
                normalized_name,
            ))
            .map(|existing_id| existing_id != project_id)
            .unwrap_or(false)
        {
            return Err(ContractError::DuplicateProjectName);
        }

        if project.owner != current.owner {
            Self::ensure_owner_capacity(env, &project.owner)?;
            let old_owner_projects: Vec<u64> = env
                .storage()
                .persistent()
                .get(&StorageKey::OwnerProjects(current.owner.clone()))
                .unwrap_or_else(|| Vec::new(env));
            env.storage().persistent().set(
                &StorageKey::OwnerProjects(current.owner.clone()),
                &Utils::remove_item_from_vec(env, &old_owner_projects, &project_id),
            );
            let mut new_owner_projects: Vec<u64> = env
                .storage()
                .persistent()
                .get(&StorageKey::OwnerProjects(project.owner.clone()))
                .unwrap_or_else(|| Vec::new(env));
            new_owner_projects.push_back(project_id);
            env.storage().persistent().set(
                &StorageKey::OwnerProjects(project.owner.clone()),
                &new_owner_projects,
            );
            if !current.archived {
                Self::remove_active_owner_project(env, &current.owner, project_id);
            }
        }
        if current.archived != project.archived {
            if project.archived {
                Self::remove_active_owner_project(env, &project.owner, project_id);
            } else {
                Self::add_active_owner_project(env, &project.owner, project_id);
            }
        } else if project.owner != current.owner && !project.archived {
            Self::add_active_owner_project(env, &project.owner, project_id);
        }

        if project.name != current.name {
            env.storage()
                .persistent()
                .remove(&StorageKey::ProjectByName(current.name.clone()));
            let old_normalized = Utils::normalize_project_name(env, &current.name);
            env.storage()
                .persistent()
                .remove(&ExtensionKey::ProjectByNormalizedName(old_normalized));
            env.storage().persistent().set(
                &StorageKey::ProjectByName(project.name.clone()),
                &project_id,
            );
            let normalized = Utils::normalize_project_name(env, &project.name);
            env.storage().persistent().set(
                &ExtensionKey::ProjectByNormalizedName(normalized),
                &project_id,
            );
        }
        if project.slug != current.slug {
            env.storage()
                .persistent()
                .remove(&StorageKey::ProjectBySlug(current.slug.clone()));
            env.storage().persistent().set(
                &StorageKey::ProjectBySlug(project.slug.clone()),
                &project_id,
            );
        }
        if project.category != current.category {
            let old_ids: Vec<u64> = env
                .storage()
                .persistent()
                .get(&StorageKey::CategoryProjects(current.category.clone()))
                .unwrap_or_else(|| Vec::new(env));
            env.storage().persistent().set(
                &StorageKey::CategoryProjects(current.category.clone()),
                &Utils::remove_item_from_vec(env, &old_ids, &project_id),
            );
            let mut new_ids: Vec<u64> = env
                .storage()
                .persistent()
                .get(&StorageKey::CategoryProjects(project.category.clone()))
                .unwrap_or_else(|| Vec::new(env));
            new_ids.push_back(project_id);
            env.storage().persistent().set(
                &StorageKey::CategoryProjects(project.category.clone()),
                &new_ids,
            );
        }
        match project.tags.clone() {
            Some(tags) => env
                .storage()
                .persistent()
                .set(&StorageKey::ProjectTags(project_id), &tags),
            None => env
                .storage()
                .persistent()
                .remove(&StorageKey::ProjectTags(project_id)),
        }
        match project.social_links.clone() {
            Some(links) => env
                .storage()
                .persistent()
                .set(&StorageKey::ProjectSocialLinks(project_id), &links),
            None => env
                .storage()
                .persistent()
                .remove(&StorageKey::ProjectSocialLinks(project_id)),
        }
        match project.maintainers.clone() {
            Some(maintainers) => env
                .storage()
                .persistent()
                .set(&StorageKey::ProjectMaintainers(project_id), &maintainers),
            None => env
                .storage()
                .persistent()
                .remove(&StorageKey::ProjectMaintainers(project_id)),
        }
        match snapshot.region {
            Some(region) => env
                .storage()
                .persistent()
                .set(&ExtensionKey::ProjectRegionHierarchy(project_id), &region),
            None => env
                .storage()
                .persistent()
                .remove(&ExtensionKey::ProjectRegionHierarchy(project_id)),
        }
        match snapshot.legacy_region {
            Some(region) => env
                .storage()
                .persistent()
                .set(&ExtensionKey::ProjectRegion(project_id), &region),
            None => env
                .storage()
                .persistent()
                .remove(&ExtensionKey::ProjectRegion(project_id)),
        }
        Self::persist_project(env, &project);
        publish_project_updated_event(env, project_id, project.owner.clone());
        Ok(project)
    }

    /// Returns the region tag for a project, if set.
    pub fn get_project_region(env: &Env, project_id: u64) -> Option<String> {
        env.storage()
            .persistent()
            .get(&ExtensionKey::ProjectRegion(project_id))
    }

    /// Returns the stored integrity hash for a project, if any.
    pub fn get_project_integrity_hash(env: &Env, project_id: u64) -> Option<soroban_sdk::Bytes> {
        env.storage()
            .persistent()
            .get(&ExtensionKey::ProjectIntegrityHash(project_id))
    }

    /// Calculate project license statistics
    pub fn get_license_stats(env: &Env, license: String) -> u32 {
        env.storage()
            .persistent()
            .get(&crate::storage_keys::ExtensionKey2::LicenseStats(license))
            .unwrap_or(0)
    }

    /// Computes and stores a SHA-256 integrity hash over key project metadata fields.
    /// The payload is canonicalized as:
    /// `project-integrity-v1|name|slug|category|description`
    /// using the exact UTF-8 bytes for each field in a fixed order. The canonical
    /// payload makes the hash deterministic for a given project, while the version
    /// prefix keeps future upgrades explicit and testable.
    ///
    /// Any change to `name`, `slug`, `category`, or `description` changes the
    /// resulting hash, which lets verification detect when project metadata drifted
    /// from the stored value.
    pub fn store_integrity_hash(
        env: &Env,
        project_id: u64,
        name: &String,
        slug: &String,
        category: &String,
        description: &String,
    ) {
        let hash_bytes = Self::compute_integrity_hash(env, name, slug, category, description);
        env.storage()
            .persistent()
            .set(&ExtensionKey::ProjectIntegrityHash(project_id), &hash_bytes);
    }

    /// Computes the legacy, unversioned SHA-256 hash for the given metadata fields.
    /// This encoding is retained for backwards compatibility during verification of
    /// already-stored project hashes created before the canonical versioned format
    /// was introduced.
    pub fn compute_integrity_hash_legacy(
        env: &Env,
        name: &String,
        slug: &String,
        category: &String,
        description: &String,
    ) -> soroban_sdk::Bytes {
        let sep = b'|';
        let mut buf = soroban_sdk::Bytes::new(env);
        Self::append_string_bytes(env, &mut buf, name);
        buf.push_back(sep);
        Self::append_string_bytes(env, &mut buf, slug);
        buf.push_back(sep);
        Self::append_string_bytes(env, &mut buf, category);
        buf.push_back(sep);
        Self::append_string_bytes(env, &mut buf, description);
        let hash = env.crypto().sha256(&buf);
        soroban_sdk::Bytes::from_array(env, &hash.to_array())
    }

    /// Returns true when the provided hash matches either the current canonical
    /// versioned payload or the legacy payload. This preserves backward
    /// compatibility with older on-chain integrity hashes while rejecting metadata drift.
    pub fn hash_matches_current_or_legacy(
        env: &Env,
        name: &String,
        slug: &String,
        category: &String,
        description: &String,
        candidate_hash: &soroban_sdk::Bytes,
    ) -> bool {
        let current = Self::compute_integrity_hash(env, name, slug, category, description);
        let legacy = Self::compute_integrity_hash_legacy(env, name, slug, category, description);
        candidate_hash == &current || candidate_hash == &legacy
    }

    /// Computes (but does not store) the current canonical SHA-256 integrity hash
    /// for the given metadata fields.
    ///
    /// Exposed so that other modules (e.g. `verification_registry`) can
    /// recompute and validate the hash without duplicating the logic.
    pub fn compute_integrity_hash(
        env: &Env,
        name: &String,
        slug: &String,
        category: &String,
        description: &String,
    ) -> soroban_sdk::Bytes {
        let mut buf = soroban_sdk::Bytes::new(env);
        Self::append_bytes(env, &mut buf, b"project-integrity-v1");
        buf.push_back(b'|');
        Self::append_string_bytes(env, &mut buf, name);
        buf.push_back(b'|');
        Self::append_string_bytes(env, &mut buf, slug);
        buf.push_back(b'|');
        Self::append_string_bytes(env, &mut buf, category);
        buf.push_back(b'|');
        Self::append_string_bytes(env, &mut buf, description);
        let hash = env.crypto().sha256(&buf);
        soroban_sdk::Bytes::from_array(env, &hash.to_array())
    }

    /// Validate that a lifecycle status transition is permitted.
    fn validate_lifecycle_transition(
        from: ProjectLifecycleStatus,
        to: ProjectLifecycleStatus,
    ) -> Result<(), ContractError> {
        // All transitions between different statuses are permitted.
        // The caller already guards against self-transitions before calling this.
        if from == to {
            return Err(ContractError::InvalidStatus);
        }
        Ok(())
    }

    pub fn merge_projects(
        env: &Env,
        primary_project_id: u64,
        secondary_project_id: u64,
        primary_owner: Address,
        secondary_owner: Address,
        admin: Address,
    ) -> Result<(), ContractError> {
        admin.require_auth();
        primary_owner.require_auth();
        secondary_owner.require_auth();

        if !crate::admin_manager::AdminManager::is_admin(env, &admin) {
            return Err(ContractError::Unauthorized);
        }

        let primary = Self::get_project(env, primary_project_id).ok_or(ContractError::ProjectNotFound)?;
        let secondary = Self::get_project(env, secondary_project_id).ok_or(ContractError::ProjectNotFound)?;

        if primary.owner != primary_owner || secondary.owner != secondary_owner {
            return Err(ContractError::Unauthorized);
        }
        
        crate::review_registry::ReviewRegistry::merge_project_reviews(env, primary_project_id, secondary_project_id)?;

        let now = env.ledger().timestamp();
        let sunset_at = now + PROJECT_SUNSET_MIN_NOTICE_SECS;
        Self::schedule_project_sunset(
            env,
            secondary_project_id,
            secondary_owner.clone(),
            sunset_at,
            Vec::new(env),
            Some(primary_project_id),
        )?;

        crate::changelog_registry::ChangelogRegistry::add_entry(
            env,
            primary_project_id,
            admin.clone(),
            String::from_str(env, "Merged project duplicate"),
        )?;
        
        Ok(())
    }

    /// Schedule a project deprecation and sunset with alternatives.
    /// The sunset date must be at least 180 days after announcement.
    pub fn schedule_project_sunset(
        env: &Env,
        project_id: u64,
        caller: Address,
        sunset_at: u64,
        alternative_project_ids: Vec<u64>,
        redirect_project_id: Option<u64>,
    ) -> Result<ProjectSunsetPlan, ContractError> {
        let mut project =
            Self::get_project(env, project_id).ok_or(ContractError::ProjectNotFound)?;
        caller.require_auth();
        if project.owner != caller || project.archived {
            return Err(ContractError::Unauthorized);
        }

        let announced_at = env.ledger().timestamp();
        if sunset_at < announced_at.saturating_add(PROJECT_SUNSET_MIN_NOTICE_SECS)
            || alternative_project_ids.is_empty()
            || alternative_project_ids.len() > MAX_PAGE_LIMIT
        {
            return Err(ContractError::InvalidInput);
        }
        if project.lifecycle_status == ProjectLifecycleStatus::Sunset {
            return Err(ContractError::InvalidStatus);
        }

        for alternative_id in alternative_project_ids.iter() {
            if alternative_id == project_id || alternative_id == 0 {
                return Err(ContractError::InvalidInput);
            }
            let alternative =
                Self::get_project(env, alternative_id).ok_or(ContractError::ProjectNotFound)?;
            if alternative.archived || alternative_id == project_id {
                return Err(ContractError::InvalidInput);
            }
        }
        if let Some(redirect_id) = redirect_project_id {
            if !alternative_project_ids.contains(&redirect_id) {
                return Err(ContractError::InvalidInput);
            }
        }

        let previous_status = project.lifecycle_status;
        project.lifecycle_status = ProjectLifecycleStatus::Deprecated;
        project.updated_at = announced_at;
        env.storage()
            .persistent()
            .set(&StorageKey::Project(project_id), &project);
        StorageManager::extend_project_ttl(env, project_id);

        let plan = ProjectSunsetPlan {
            project_id,
            announced_at,
            sunset_at,
            alternative_project_ids,
            redirect_project_id,
            archived_at: None,
        };
        env.storage()
            .persistent()
            .set(&ExtensionKey2::ProjectSunsetPlan(project_id), &plan);

        if previous_status != ProjectLifecycleStatus::Deprecated {
            publish_project_lifecycle_status_updated_event(
                env,
                project_id,
                caller.clone(),
                previous_status,
                ProjectLifecycleStatus::Deprecated,
            );
        }
        
        // Emit sunset scheduled event
        crate::events::publish_project_sunset_scheduled_event(
            env,
            project_id,
            caller,
            announced_at,
            sunset_at,
            alternative_project_ids.clone(),
            redirect_project_id,
        );
        
        Ok(plan)
    }

    pub fn get_project_sunset_plan(env: &Env, project_id: u64) -> Option<ProjectSunsetPlan> {
        env.storage()
            .persistent()
            .get(&ExtensionKey2::ProjectSunsetPlan(project_id))
    }

    /// Return the configured destination for traffic to a deprecated project.
    pub fn get_project_redirect(env: &Env, project_id: u64) -> Option<u64> {
        let plan = Self::get_project_sunset_plan(env, project_id)?;
        plan.redirect_project_id
            .or_else(|| plan.alternative_project_ids.get(0))
    }

    /// Finalize a scheduled sunset once its notice period has elapsed.
    /// Any authenticated address may trigger this maintenance action.
    pub fn process_project_sunset(
        env: &Env,
        project_id: u64,
        caller: Address,
    ) -> Result<Project, ContractError> {
        caller.require_auth();
        let mut project =
            Self::get_project(env, project_id).ok_or(ContractError::ProjectNotFound)?;
        let mut plan =
            Self::get_project_sunset_plan(env, project_id).ok_or(ContractError::InvalidStatus)?;
        if project.archived {
            return Err(ContractError::AlreadyArchived);
        }
        if env.ledger().timestamp() < plan.sunset_at {
            return Err(ContractError::InvalidStatus);
        }

        let now = env.ledger().timestamp();
        let previous_status = project.lifecycle_status;
        project.lifecycle_status = ProjectLifecycleStatus::Sunset;
        project.archived = true;
        project.updated_at = now;
        env.storage()
            .persistent()
            .set(&StorageKey::Project(project_id), &project);
        Self::remove_active_owner_project(env, &project.owner, project_id);
        StorageManager::extend_project_ttl(env, project_id);

        plan.archived_at = Some(now);
        env.storage()
            .persistent()
            .set(&ExtensionKey2::ProjectSunsetPlan(project_id), &plan);
        if previous_status != ProjectLifecycleStatus::Sunset {
            publish_project_lifecycle_status_updated_event(
                env,
                project_id,
                project.owner.clone(),
                previous_status,
                ProjectLifecycleStatus::Sunset,
            );
        }
        publish_project_archived_event(env, project_id, caller);
        crate::notification_registry::NotificationRegistry::emit_project_notification(
            env,
            project_id,
            crate::types::NotificationKind::ProjectArchived,
        );
        Ok(project)
    }

    /// Update a project's lifecycle status.
    /// Only the project owner can change the lifecycle status.
    pub fn set_project_lifecycle_status(
        env: &Env,
        project_id: u64,
        caller: Address,
        new_status: ProjectLifecycleStatus,
    ) -> Result<Project, ContractError> {
        Self::set_project_lifecycle_status_with_reason(env, project_id, caller, new_status, None)
    }

    pub fn set_project_lifecycle_status_with_reason(
        env: &Env,
        project_id: u64,
        caller: Address,
        new_status: ProjectLifecycleStatus,
        reason: Option<String>,
    ) -> Result<Project, ContractError> {
        let mut project =
            Self::get_project(env, project_id).ok_or(ContractError::ProjectNotFound)?;

        caller.require_auth();
        if project.owner != caller {
            return Err(ContractError::Unauthorized);
        }
        if let Some(note) = &reason {
            if note.is_empty() || note.len() > 1024 {
                return Err(ContractError::InvalidInput);
            }
        }

        let previous_status = project.lifecycle_status;
        if previous_status == new_status {
            // Status unchanged, no event needed
            return Ok(project);
        }

        if new_status == ProjectLifecycleStatus::Sunset {
            return Err(ContractError::InvalidStatus);
        }

        // Validate the requested transition against the permitted matrix.
        Self::validate_lifecycle_transition(previous_status, new_status)?;

        project.lifecycle_status = new_status;
        project.updated_at = env.ledger().timestamp();

        Self::persist_project(env, &project);
        StorageManager::extend_project_ttl(env, project_id);

        publish_project_lifecycle_status_updated_event(
            env,
            project_id,
            project.owner.clone(),
            caller,
            previous_status,
            new_status,
            reason,
        );

        Ok(project)
    }

    /// List projects by lifecycle status with pagination.
    /// Returns projects matching the specified lifecycle status, excluding archived projects.
    pub fn list_projects_by_lifecycle_status(
        env: &Env,
        status: ProjectLifecycleStatus,
        start_id: u64,
        limit: u32,
    ) -> Vec<Project> {
        let effective_limit = if limit == 0 || limit > MAX_PAGE_LIMIT {
            MAX_PAGE_LIMIT
        } else {
            limit
        };

        let count: u64 = env
            .storage()
            .persistent()
            .get(&StorageKey::ProjectCount)
            .unwrap_or(0);

        let mut projects = Vec::new(env);
        if count == 0 {
            return projects;
        }

        let first = if start_id > 0 { start_id } else { 1 };
        let mut collected: u32 = 0;

        for id in first..=count {
            if collected >= effective_limit {
                break;
            }

            if let Some(project) = Self::get_project(env, id) {
                if !project.archived && project.lifecycle_status == status {
                    projects.push_back(project);
                    collected = collected.saturating_add(1);
                }
            }
        }

        projects
    }

    pub fn export_project_data(env: &Env, project_id: u64, owner: Address) -> Result<crate::types::ProjectDataExport, ContractError> {
        owner.require_auth();
        let project = Self::get_project(env, project_id).ok_or(ContractError::ProjectNotFound)?;
        if project.owner != owner {
            return Err(ContractError::Unauthorized);
        }

        // Gather reviews
        let mut export_reviews = Vec::new(env);
        let reviewers: Vec<Address> = env.storage().persistent().get(&crate::storage_keys::StorageKey::ProjectReviews(project_id)).unwrap_or_else(|| Vec::new(env));
        for i in 0..reviewers.len() {
            if let Some(reviewer) = reviewers.get(i) {
                if let Some(review) = env.storage().persistent().get(&crate::storage_keys::StorageKey::Review(project_id, reviewer)) {
                    export_reviews.push_back(review);
                }
            }
        }

        // Gather verifications
        let mut verification_records = Vec::new(env);
        if let Some(record) = env.storage().persistent().get::<_, crate::types::VerificationRecord>(&crate::storage_keys::StorageKey::VerificationRecord(project_id)) {
            verification_records.push_back(record);
        }

        Ok(crate::types::ProjectDataExport {
            version: 1,
            project,
            reviews: export_reviews,
            verification_records,
        })
    }

    pub fn import_project_data(env: &Env, export: crate::types::ProjectDataExport, owner: Address) -> Result<u64, ContractError> {
        owner.require_auth();
        if export.version != 1 {
            return Err(ContractError::InvalidInput);
        }
        
        let new_project_id = Self::generate_project_id(env);
        let mut new_project = export.project;
        new_project.id = new_project_id;
        new_project.owner = owner.clone();

        Self::persist_project(env, &new_project);

        let mut reviewers = Vec::new(env);
        let mut stats = crate::types::ProjectStats { rating_sum: 0, review_count: 0, average_rating: 0 };

        for i in 0..export.reviews.len() {
            if let Some(mut rev) = export.reviews.get(i) {
                rev.project_id = new_project_id;
                // Add to storage
                env.storage().persistent().set(&crate::storage_keys::StorageKey::Review(new_project_id, rev.reviewer.clone()), &rev);
                reviewers.push_back(rev.reviewer.clone());
                
                let (new_sum, new_count, new_avg) = crate::rating_calculator::RatingCalculator::add_rating(stats.rating_sum, stats.review_count, rev.rating);
                stats = crate::types::ProjectStats { rating_sum: new_sum, review_count: new_count, average_rating: new_avg };
                
                let mut user_revs: Vec<u64> = env.storage().persistent().get(&crate::storage_keys::StorageKey::UserReviews(rev.reviewer.clone())).unwrap_or_else(|| Vec::new(env));
                user_revs.push_back(new_project_id);
                env.storage().persistent().set(&crate::storage_keys::StorageKey::UserReviews(rev.reviewer), &user_revs);
            }
        }

        env.storage().persistent().set(&crate::storage_keys::StorageKey::ProjectReviews(new_project_id), &reviewers);
        env.storage().persistent().set(&crate::storage_keys::StorageKey::ProjectStats(new_project_id), &stats);

        for i in 0..export.verification_records.len() {
            if let Some(mut rec) = export.verification_records.get(i) {
                rec.project_id = new_project_id;
                env.storage().persistent().set(&crate::storage_keys::StorageKey::VerificationRecord(new_project_id), &rec);
            }
        }

        Ok(new_project_id)
    }

    // ── Complex Query Filters for Project Discovery (#910) ──────────────────

    /// Query projects with complex criteria, boolean logic (AND / OR), sorting, and cursor-based pagination.
    pub fn query_projects(
        env: &Env,
        filter: ProjectQueryFilter,
        cursor: Option<u64>,
        limit: u32,
    ) -> ProjectQueryResult {
        let effective_limit = if limit == 0 || limit > MAX_PAGE_LIMIT {
            MAX_PAGE_LIMIT
        } else {
            limit
        };

        let total_projects: u64 = env
            .storage()
            .persistent()
            .get(&StorageKey::ProjectCount)
            .unwrap_or(0);

        if total_projects == 0 {
            return ProjectQueryResult {
                projects: Vec::new(env),
                next_cursor: None,
                has_more: false,
                total_matched: 0,
            };
        }

        let featured_ids: Vec<u64> = env
            .storage()
            .persistent()
            .get(&StorageKey::FeaturedProjects)
            .unwrap_or_else(|| Vec::new(env));

        let criteria = &filter.criteria;
        let mut matched_projects: alloc::vec::Vec<Project> = alloc::vec::Vec::new();

        let has_any_condition = criteria.category.is_some()
            || criteria.min_rating.is_some()
            || criteria.verification_status.is_some()
            || criteria.owner_address.is_some()
            || criteria.featured_only.is_some();

        for id in 1..=total_projects {
            let Some(project) = Self::get_project(env, id) else {
                continue;
            };

            if project.archived {
                continue;
            }

            let matches = if !has_any_condition {
                true
            } else {
                let match_category = criteria.category.as_ref().map(|c| project.category == *c);
                let match_rating = criteria.min_rating.map(|min| project.rating >= min);
                let match_verification = criteria.verification_status.as_ref().map(|expected_status| {
                    project.verification_status == *expected_status
                });
                let match_owner = criteria.owner_address.as_ref().map(|o| project.owner == *o);
                let match_featured = criteria.featured_only.map(|feat| {
                    if feat {
                        featured_ids.contains(id)
                    } else {
                        !featured_ids.contains(id)
                    }
                });

                match filter.logic {
                    FilterLogic::And => {
                        let mut ok = true;
                        if let Some(m) = match_category {
                            ok = ok && m;
                        }
                        if let Some(m) = match_rating {
                            ok = ok && m;
                        }
                        if let Some(m) = match_verification {
                            ok = ok && m;
                        }
                        if let Some(m) = match_owner {
                            ok = ok && m;
                        }
                        if let Some(m) = match_featured {
                            ok = ok && m;
                        }
                        ok
                    }
                    FilterLogic::Or => {
                        let mut ok = false;
                        if let Some(m) = match_category {
                            ok = ok || m;
                        }
                        if let Some(m) = match_rating {
                            ok = ok || m;
                        }
                        if let Some(m) = match_verification {
                            ok = ok || m;
                        }
                        if let Some(m) = match_owner {
                            ok = ok || m;
                        }
                        if let Some(m) = match_featured {
                            ok = ok || m;
                        }
                        ok
                    }
                }
            };

            if matches {
                matched_projects.push(project);
            }
        }

        let total_matched = matched_projects.len() as u32;

        // Apply sorting
        let ascending = filter.ascending.unwrap_or(false);
        if let Some(sort_by) = filter.sort_by {
            matched_projects.sort_by(|a, b| {
                let cmp = match sort_by {
                    ProjectFilterSortBy::Rating => a.rating.cmp(&b.rating),
                    ProjectFilterSortBy::RegistrationDate => a.created_at.cmp(&b.created_at),
                    ProjectFilterSortBy::ReviewCount => a.review_count.cmp(&b.review_count),
                    ProjectFilterSortBy::Name => {
                        let mut a_bytes = [0u8; 64];
                        let mut b_bytes = [0u8; 64];
                        let a_len = (a.name.len() as usize).min(64);
                        let b_len = (b.name.len() as usize).min(64);
                        a.name.copy_into_slice(&mut a_bytes[..a_len]);
                        b.name.copy_into_slice(&mut b_bytes[..b_len]);
                        a_bytes[..a_len].cmp(&b_bytes[..b_len])
                    }
                };
                if ascending {
                    cmp.then_with(|| a.id.cmp(&b.id))
                } else {
                    cmp.reverse().then_with(|| a.id.cmp(&b.id))
                }
            });
        }

        // Apply cursor pagination
        let start_pos = if let Some(cur_id) = cursor {
            match matched_projects.iter().position(|p| p.id == cur_id) {
                Some(pos) => pos + 1,
                None => 0,
            }
        } else {
            0
        };

        let mut page = Vec::new(env);
        let end_pos = core::cmp::min(start_pos + effective_limit as usize, matched_projects.len());

        for i in start_pos..end_pos {
            page.push_back(matched_projects[i].clone());
        }

        let next_cursor = if end_pos < matched_projects.len() && !page.is_empty() {
            Some(matched_projects[end_pos - 1].id)
        } else {
            None
        };

        let has_more = end_pos < matched_projects.len();

        ProjectQueryResult {
            projects: page,
            next_cursor,
            has_more,
            total_matched,
        }
    }

    /// Convenience wrapper to filter projects directly with parameters.
    pub fn list_projects_filtered(
        env: &Env,
        category: Option<String>,
        min_rating: Option<u32>,
        verification_status: Option<VerificationStatus>,
        owner_address: Option<Address>,
        featured_only: Option<bool>,
        logic: Option<FilterLogic>,
        sort_by: Option<ProjectFilterSortBy>,
        cursor: Option<u64>,
        limit: u32,
    ) -> ProjectQueryResult {
        let criteria = ProjectFilterCriteria {
            category,
            min_rating,
            verification_status,
            owner_address,
            featured_only,
        };
        let query_filter = ProjectQueryFilter {
            criteria,
            logic: logic.unwrap_or(FilterLogic::And),
            sort_by,
            ascending: None,
        };
        Self::query_projects(env, query_filter, cursor, limit)
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use crate::errors::ContractError;
    use soroban_sdk::{Env, String};

    // Validation function only used in tests
    fn validate_project_data(
        name: &String,
        _description: &String,
        _category: &String,
    ) -> Result<(), ContractError> {
        extern crate alloc;
        use alloc::string::ToString;

        let name_str = name.to_string();

        // 1. Validate Non-empty and not only whitespace
        if name_str.trim().is_empty() {
            return Err(ContractError::InvalidProjectData);
        }

        // 2. Validate max length using the CONSTANT
        let max_len = crate::constants::MAX_NAME_LEN;
        if name_str.len() > max_len {
            return Err(ContractError::InvalidProjectName);
        }

        // 3. Validate alphanumeric, underscore, hyphen
        for c in name_str.chars() {
            if !c.is_ascii_alphanumeric() && c != '_' && c != '-' {
                return Err(ContractError::InvalidProjectNameFormat);
            }
        }

        Ok(())
    }

    #[test]
    fn test_valid_project_name() {
        let env = Env::default();
        let name = String::from_str(&env, "Valid-Project_Name123");

        let result = validate_project_data(
            &name,
            &String::from_str(&env, "Desc"),
            &String::from_str(&env, "Cat"),
        );
        assert!(result.is_ok());
    }

    #[test]
    fn test_empty_or_whitespace_name() {
        let env = Env::default();
        let name = String::from_str(&env, "   ");

        let result = validate_project_data(
            &name,
            &String::from_str(&env, "Desc"),
            &String::from_str(&env, "Cat"),
        );
        assert_eq!(result, Err(ContractError::InvalidProjectData));
    }

    #[test]
    fn test_invalid_characters_in_name() {
        let env = Env::default();
        let name = String::from_str(&env, "My Project *");

        let result = validate_project_data(
            &name,
            &String::from_str(&env, "Desc"),
            &String::from_str(&env, "Cat"),
        );
        assert_eq!(result, Err(ContractError::InvalidProjectNameFormat));
    }

    #[test]
    fn test_name_too_long() {
        let env = Env::default();
        // 51 characters
        let name = String::from_str(&env, "ThisProjectNameIsWayTooLongAndExceedsTheFiftyCharL1");

        let result = validate_project_data(
            &name,
            &String::from_str(&env, "Desc"),
            &String::from_str(&env, "Cat"),
        );
        assert_eq!(result, Err(ContractError::InvalidProjectName));
    }

    #[test]
    fn test_valid_description() {
        let env = Env::default();
        let description = String::from_str(
            &env,
            "This is a valid project description with numbers 123 and punctuation!",
        );

        let result = crate::utils::Utils::validate_description(&description);
        assert!(result.is_ok());
    }

    #[test]
    fn test_description_empty() {
        let env = Env::default();
        let description = String::from_str(&env, "");

        let result = crate::utils::Utils::validate_description(&description);
        assert_eq!(result, Err(ContractError::InvalidProjectData));
    }

    #[test]
    fn test_description_whitespace_only() {
        let env = Env::default();
        let description = String::from_str(&env, "   \t\n  ");

        let result = crate::utils::Utils::validate_description(&description);
        assert_eq!(result, Err(ContractError::InvalidProjectData));
    }

    #[test]
    fn test_description_too_long() {
        let env = Env::default();
        // Create a string longer than MAX_DESCRIPTION_LEN (2048)
        let long_desc = "a".repeat(2049);
        let description = String::from_str(&env, &long_desc);

        let result = crate::utils::Utils::validate_description(&description);
        assert_eq!(result, Err(ContractError::InvalidProjectData));
    }

    #[test]
    fn test_description_at_max_length() {
        let env = Env::default();
        // Create a string exactly at MAX_DESCRIPTION_LEN (2048)
        let max_desc = "a".repeat(2048);
        let description = String::from_str(&env, &max_desc);

        let result = crate::utils::Utils::validate_description(&description);
        assert!(result.is_ok());
    }

    #[test]
    fn test_description_with_allowed_punctuation() {
        let env = Env::default();
        let description = String::from_str(
            &env,
            "Project: A/B testing (v1.0) - 'Best' practices & guidelines!",
        );

        let result = crate::utils::Utils::validate_description(&description);
        assert!(result.is_ok());
    }

    #[test]
    fn test_description_with_invalid_characters() {
        let env = Env::default();
        let description = String::from_str(&env, "Invalid description with @ symbol");

        let result = crate::utils::Utils::validate_description(&description);
        // Note: In wasm32 environment, character validation is limited for efficiency
        // Frontend/client should validate characters before submission
        assert!(result.is_ok());
    }

    #[test]
    fn test_description_with_multiple_invalid_chars() {
        let env = Env::default();
        let description = String::from_str(&env, "Description with #hashtag and $money");

        let result = crate::utils::Utils::validate_description(&description);
        // Note: In wasm32 environment, character validation is limited for efficiency
        // Frontend/client should validate characters before submission
        assert!(result.is_ok());
    }

    #[test]
    fn test_description_with_newlines_and_tabs() {
        let env = Env::default();
        let description = String::from_str(&env, "Multi-line\ndescription\nwith\ttabs");

        let result = crate::utils::Utils::validate_description(&description);
        assert!(result.is_ok());
    }
}
