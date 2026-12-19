use soroban_sdk::{contracttype, Address, BytesN, Map, String, Vec};

/// Parameters supplied to `register_project`. All required fields must be
/// non-empty; optional fields default to `None` when omitted.
#[contracttype]
#[derive(Clone, Debug)]
pub struct ProjectRegistrationParams {
    /// Address that will own the project and may update it.
    pub owner: Address,
    /// Human-readable project name (max `MAX_NAME_LEN` bytes, non-empty).
    pub name: String,
    /// URL-safe slug used as a stable identifier in links and queries
    /// (max `MAX_SLUG_LEN` bytes, `[a-z0-9-]` only, non-empty).
    pub slug: String,
    /// Short description of the project (max `MAX_DESCRIPTION_LEN` bytes).
    pub description: String,
    /// Project category label (max `MAX_CATEGORY_LEN` bytes, non-empty).
    pub category: String,
    /// Project website URL (max `MAX_WEBSITE_LEN` bytes, must start with
    /// `https://` when present).
    pub website: Option<String>,
    /// SPDX license identifier or free-text license note
    /// (max `MAX_LICENSE_LEN` bytes).
    pub license: Option<String>,
    /// IPFS CID of the project's logo image (max `MAX_CID_LEN` bytes).
    pub logo_cid: Option<String>,
    /// IPFS CID of the off-chain metadata document (max `MAX_CID_LEN` bytes).
    /// Must conform to `docs/project-metadata.schema.json`.
    pub metadata_cid: Option<String>,
    /// Up to `MAX_TAGS_PER_PROJECT` short tag strings
    /// (each max `MAX_TAG_LENGTH` bytes, `[A-Za-z0-9_-]` only).
    pub tags: Option<Vec<String>>,
    /// Map of platform name → URL for social/community links
    /// (max `MAX_SOCIAL_LINKS` entries; key max `MAX_SOCIAL_LINK_PLATFORM_LEN`,
    /// value max `MAX_SOCIAL_LINK_URL_LEN`).
    pub social_links: Option<Map<String, String>>,
    /// Unix timestamp (seconds) when the project publicly launched.
    /// Optional; purely informational for frontends.
    pub launch_timestamp: Option<u64>,
    /// URL of the project's bug-bounty or security-disclosure programme.
    pub bounty_url: Option<String>,
    /// URL of the project's source-code repository.
    pub repository_url: Option<String>,
    /// Optional ISO 639-1 two-letter language code for the project (e.g., "en", "es").
    pub language_code: Option<String>,
    /// Custom verification requirements for this project, stored as IPFS CIDs
    /// pointing to off-chain requirement definition documents.
    pub verification_requirements: Option<Vec<String>>,
}

/// Parameters supplied to `update_project`. Each field is an `Option`
/// containing the new value; `None` means "leave unchanged". Fields that are
/// themselves nullable on the `Project` struct are wrapped in `Option<Option<T>>`
/// so callers can explicitly clear them (`Some(None)`) versus leaving them
/// alone (`None`).
///
/// **Note:** `lifecycle_status` is intentionally absent here — it has its own
/// entry point (`set_project_lifecycle_status`) which emits a dedicated event.
#[contracttype]
#[derive(Clone, Debug)]
pub struct ProjectUpdateParams {
    /// ID of the project to update.
    pub project_id: u64,
    /// Address calling the update; must be the project owner.
    pub caller: Address,
    /// New project name, or `None` to leave unchanged.
    pub name: Option<String>,
    /// New URL-safe slug, or `None` to leave unchanged.
    /// Immutable once the project is `Verified`.
    pub slug: Option<String>,
    /// New description, or `None` to leave unchanged.
    pub description: Option<String>,
    /// New category, or `None` to leave unchanged.
    pub category: Option<String>,
    /// `Some(Some(url))` to set, `Some(None)` to clear, `None` to leave unchanged.
    pub website: Option<Option<String>>,
    /// `Some(Some(id))` to set, `Some(None)` to clear, `None` to leave unchanged.
    pub license: Option<Option<String>>,
    /// `Some(Some(cid))` to set, `Some(None)` to clear, `None` to leave unchanged.
    pub logo_cid: Option<Option<String>>,
    /// `Some(Some(cid))` to set, `Some(None)` to clear, `None` to leave unchanged.
    /// Changing this field invalidates an active verification (major-metadata rule).
    pub metadata_cid: Option<Option<String>>,
    /// `Some(Some(tags))` to replace the tag list, `Some(None)` to clear,
    /// `None` to leave unchanged.
    pub tags: Option<Option<Vec<String>>>,
    /// `Some(Some(map))` to replace social links, `Some(None)` to clear,
    /// `None` to leave unchanged.
    pub social_links: Option<Option<Map<String, String>>>,
    /// `Some(Some(ts))` to set launch timestamp, `Some(None)` to clear,
    /// `None` to leave unchanged.
    pub launch_timestamp: Option<Option<u64>>,
    /// `Some(Some(url))` to set bounty URL, `Some(None)` to clear,
    /// `None` to leave unchanged.
    pub bounty_url: Option<Option<String>>,
    /// `Some(Some(url))` to set repository URL, `Some(None)` to clear,
    /// `None` to leave unchanged.
    pub repository_url: Option<Option<String>>,
    /// `Some(Some(code))` to set language code, `Some(None)` to clear,
    /// `None` to leave unchanged.
    pub language_code: Option<Option<String>>,
    /// `Some(Some(cids))` to set verification requirements, `Some(None)` to clear,
    /// `None` to leave unchanged.
    pub verification_requirements: Option<Option<Vec<String>>>,
    // NOTE: lifecycle status is deliberately not updatable here. It has its own
    // entry point, `set_project_lifecycle_status`, which emits a dedicated
    // event. A `lifecycle_status` field previously sat here but was never read
    // by `update_project`, so it silently did nothing — while its
    // `Option<unit-enum>` type broke every `testutils` build (soroban-sdk 22
    // generates only `TryFrom<T> for ScVal` on unit enums, and `Option<T>`
    // needs the by-value `From`). That is why `cargo build` passed while
    // `cargo test` could not compile at all.
}

/// Aggregated rating statistics for a single project.
///
/// Stored separately from `Project` so it can be updated on every review
/// write without re-serialising the full project entry.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectStats {
    /// Sum of all individual ratings (1–5 each). Divide by `review_count` to
    /// compute the raw average, or use `average_rating` for the pre-computed
    /// Bayesian-weighted value.
    pub rating_sum: u64,
    /// Total number of non-deleted reviews submitted for this project.
    /// Deleted reviews are excluded and their ratings are subtracted from
    /// `rating_sum` at deletion time.
    pub review_count: u32,
    /// Bayesian-weighted average rating scaled by 100 (e.g. 350 = 3.50 stars).
    /// Computed as:
    /// `(prior_count × prior_mean + rating_sum) / (prior_count + review_count)`
    /// See `WEIGHTED_RATING_PRIOR_COUNT` and `WEIGHTED_RATING_PRIOR_MEAN` in
    /// `constants.rs` for the prior parameters.
    pub average_rating: u32,
}

/// A single on-chain review submitted for a project.
///
/// Reviews are keyed by `(project_id, reviewer)` — one review per reviewer
/// per project. Use `update_review` to change the rating or content.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Review {
    /// ID of the project being reviewed.
    pub project_id: u64,
    /// Address of the reviewer. Unique per project.
    pub reviewer: Address,
    /// Whether the reviewer identity is exposed by public query endpoints.
    pub attribution: ReviewAttribution,
    /// Optional name shown with an attributed review.
    pub reviewer_name: Option<String>,
    /// Rating in the range `[RATING_MIN, RATING_MAX]` (currently 1–5 inclusive).
    pub rating: u32,
    /// Canonical content CID - replaces the redundant ipfs_cid/comment_cid pair.
    /// Points to an off-chain JSON document conforming to `docs/review-cid.schema.json`.
    /// `None` when the review was submitted without off-chain content.
    pub content_cid: Option<String>,
    /// Optional reply written by the project owner in response to this review.
    /// Set via `set_owner_response`; only the current project owner may write it.
    pub owner_response: Option<String>,

    /// Unix timestamp (seconds) when the review was first submitted.
    pub created_at: u64,

    /// Unix timestamp (seconds) of the most recent modification to this review.
    pub updated_at: u64,

    /// Unix timestamp (seconds) of the most recent reviewer update.
    /// Zero means the review has not been updated since submission.
    pub last_updated_at: u64,

    /// Whether the review is hidden by moderation.
    /// Set to `true` by admins via `hide_review`; cleared by `restore_review`.
    /// Hidden reviews are excluded from public listing endpoints but the record
    /// is retained on-chain for auditability.
    pub hidden: bool,

    /// Number of times this review has been reported via `report_review`.
    /// Admins may inspect high-count reviews and choose to hide them.
    /// Does not automatically trigger hiding — that requires an explicit admin
    /// action.
    pub report_count: u32,

    /// Optional list of attached evidence links (max MAX_EVIDENCE_LINKS_PER_REVIEW).
    pub evidence_links: Vec<EvidenceLink>,
    
    /// Optional ISO 639-1 two-letter language code indicating the primary
    /// language of the review content (e.g., "en", "es"). Used for filtering
    /// and international discovery.
    pub language_code: Option<String>,
}

/// Controls whether a review is publicly attributed to its author.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReviewAttribution {
    /// Public review views omit both the reviewer address and name.
    Anonymous,
    /// Public review views include the reviewer address and optional name.
    Attributed,
}

/// Public projection of a review. The reviewer address is only populated for
/// attributed reviews, so anonymous review queries cannot disclose it.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PublicReview {
    pub project_id: u64,
    pub reviewer: Option<Address>,
    pub reviewer_name: Option<String>,
    pub attribution: ReviewAttribution,
    pub rating: u32,
    pub content_cid: Option<String>,
    pub owner_response: Option<String>,
    pub created_at: u64,
    pub updated_at: u64,
    pub last_updated_at: u64,
    pub hidden: bool,
    pub report_count: u32,
    pub evidence_links: Vec<EvidenceLink>,
}

impl Review {
    pub fn public_view(&self) -> PublicReview {
        let attributed = self.attribution == ReviewAttribution::Attributed;
        PublicReview {
            project_id: self.project_id,
            reviewer: if attributed { Some(self.reviewer.clone()) } else { None },
            reviewer_name: if attributed {
                self.reviewer_name.clone()
            } else {
                None
            },
            attribution: self.attribution,
            rating: self.rating,
            content_cid: self.content_cid.clone(),
            owner_response: self.owner_response.clone(),
            created_at: self.created_at,
            updated_at: self.updated_at,
            last_updated_at: self.last_updated_at,
            hidden: self.hidden,
            report_count: self.report_count,
            evidence_links: self.evidence_links.clone(),
        }
    }
}

/// Identifies the lifecycle event that produced a `ReviewEventData` emission.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ReviewAction {
    /// First submission of the review via `submit_review` / `add_review`.
    Submitted,
    /// Reviewer updated rating or content via `update_review`.
    Updated,
    /// Internal edit step that also stored a `ReviewRevision` snapshot.
    Revised,
    /// Review deleted by the reviewer or an admin via `delete_review`.
    Deleted,
}

/// Payload carried by review lifecycle events (submitted, updated, deleted).
/// Mirrors the most-read fields of `Review` so indexers do not need a
/// separate storage read after observing an event.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReviewEventData {
    /// ID of the reviewed project.
    pub project_id: u64,
    /// Address that owns the review.
    pub reviewer: Option<Address>,
    /// Lifecycle event that triggered this emission.
    pub action: ReviewAction,
    /// Ledger timestamp (seconds) at the time of the event.
    pub timestamp: u64,
    /// Canonical content CID - consolidates the review content.
    pub content_cid: Option<String>,
    /// Project owner's reply at the time of the event (may be stale for
    /// `Updated` / `Revised` events if the response was set independently).
    pub owner_response: Option<String>,
    /// Original submission timestamp; unchanged across edits.
    pub created_at: u64,
    /// Timestamp of the most recent modification at the time of the event.
    pub updated_at: u64,
    /// Snapshot of evidence links at the time this event was emitted.
    pub evidence_links: Vec<EvidenceLink>,
}

/// Snapshot of a review before an edit. Stored in ascending revision_index order (0 = first edit).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReviewRevision {
    /// Zero-based position of this revision in the edit history for the review.
    /// Increments by 1 on each `update_review` call that actually changes
    /// content. Oldest revisions are dropped when `MAX_REVIEW_REVISIONS` is
    /// exceeded (the index value of retained revisions is not renumbered).
    pub revision_index: u32,
    /// Rating at the time this snapshot was taken (before the edit that
    /// produced this revision).
    pub rating: u32,
    /// Content CID at the time of the snapshot (`None` if there was no
    /// off-chain content before the edit).
    pub content_cid: Option<String>,
    /// Unix timestamp (seconds) when this revision was recorded.
    pub revised_at: u64,
}

/// Audit trail event emitted when a reviewer updates their review rating or content.
/// This provides transparency for all rating changes, allowing tracking of:
/// - When a rating was changed (timestamp)
/// - Who changed it (reviewer)
/// - What the previous rating was (previous_rating)
/// - What the new rating is (new_rating)
/// - The revision index for ordering changes (revision_index)
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReviewRevisionEvent {
    /// ID of the reviewed project.
    pub project_id: u64,
    /// Address that owns the review.
    pub reviewer: Address,
    /// Zero-based index of the revision being recorded (matches the
    /// corresponding `ReviewRevision::revision_index`).
    pub revision_index: u32,
    /// Rating value before this edit.
    pub previous_rating: u32,
    /// Content CID before this edit (`None` if there was none).
    pub previous_content_cid: Option<String>,
    /// Rating value after this edit.
    pub new_rating: u32,
    /// Content CID after this edit (`None` if cleared).
    pub new_content_cid: Option<String>,
    /// Ledger timestamp (seconds) of the edit.
    pub timestamp: u64,
}

/// Shared three-state status for all claim workflows (ownership + contract-address).
///
/// ## State Machine
///
/// ```text
///         submit_claim_request
///              │
///              ▼
///           Pending  ──── approve ────► Approved  (terminal)
///              │
///              └──── reject ────────► Rejected  (terminal)
/// ```
///
/// ### Valid transitions
///
/// | From    | To       | Triggered by                      |
/// |---------|----------|-----------------------------------|
/// | Pending | Approved | admin calls `approve_claim_request` |
/// | Pending | Rejected | admin calls `reject_claim_request`  |
///
/// ### Terminal states
///
/// `Approved` and `Rejected` are terminal — once a claim reaches either state
/// no further transition is permitted.  Attempts to transition out of a
/// terminal state return [`crate::errors::ContractError::InvalidStatus`].
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClaimStatus {
    /// The claim has been submitted and is awaiting admin review.
    Pending,
    /// The claim was approved by an admin. **Terminal state.**
    Approved,
    /// The claim was rejected by an admin. **Terminal state.**
    Rejected,
}

/// Distinguishes claim workflow kinds that share [`ClaimStatus`] transitions.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClaimKind {
    /// Claim ownership of a claimable project.
    Ownership,
    /// Claim a contract address for a project.
    ContractAddress,
}

impl ClaimStatus {
    /// Shared pending→approved / pending→rejected guard used by every claim kind.
    pub fn require_pending(self) -> Result<(), crate::errors::ContractError> {
        if self != Self::Pending {
            Err(crate::errors::ContractError::InvalidStatus)
        } else {
            Ok(())
        }
    }

    /// Transition Pending → Approved.
    pub fn transition_to_approved(&mut self) -> Result<(), crate::errors::ContractError> {
        self.require_pending()?;
        *self = Self::Approved;
        Ok(())
    }

    /// Transition Pending → Rejected.
    pub fn transition_to_rejected(&mut self) -> Result<(), crate::errors::ContractError> {
        self.require_pending()?;
        *self = Self::Rejected;
        Ok(())
    }

    /// Returns `true` if this status is a terminal state (no further transitions allowed).
    ///
    /// Terminal states are `Approved` and `Rejected`.  Once a claim reaches
    /// either of these states it cannot be transitioned further.
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Approved | Self::Rejected)
    }

    /// Returns `true` if transitioning `self → next` is a valid state-machine step.
    ///
    /// Only `Pending → Approved` and `Pending → Rejected` are valid.
    /// All other combinations (including self-transitions) return `false`.
    pub fn can_transition_to(self, next: ClaimStatus) -> bool {
        matches!(
            (self, next),
            (Self::Pending, Self::Approved) | (Self::Pending, Self::Rejected)
        )
    }
}

/// A pending or resolved ownership-claim request.
///
/// The `status` field follows the [`ClaimStatus`] state machine:
/// `Pending` (initial) → `Approved` or `Rejected` (terminal).
/// See [`ClaimStatus`] for the full state diagram and transition rules.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ClaimRequest {
    /// Unique monotonically-increasing claim identifier.
    pub id: u64,
    /// ID of the project being claimed.
    pub project_id: u64,
    /// Address that submitted the claim.
    pub claimant: Address,
    /// IPFS CID of the proof document supplied by the claimant.
    pub proof_cid: String,
    /// Current status of the claim (see [`ClaimStatus`]).
    pub status: ClaimStatus,
    /// Unix timestamp (seconds) when the claim was submitted.
    pub created_at: u64,
}

/// A pending or resolved contract-address claim for a project.
///
/// Lets a project owner prove on-chain that a given Stellar contract address
/// belongs to their project. The workflow mirrors ownership claims but is
/// specific to contract-address attestation.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContractClaimRequest {
    /// ID of the project the contract address is being claimed for.
    pub project_id: u64,
    /// The Stellar contract address (56-char Strkey starting with `C`)
    /// being claimed.
    pub contract_address: String,
    /// Address that submitted the claim.
    pub claimant: Address,
    /// IPFS CID of the proof document supplied by the claimant.
    pub proof_cid: String,
    /// Current status of the claim (see [`ClaimStatus`]).
    pub status: ClaimStatus,
    /// Unix timestamp (seconds) when the claim was submitted.
    pub created_at: u64,
    /// Unix timestamp (seconds) after which this pending claim is considered expired.
    /// A value of 0 means no expiry (legacy). New claims always set this to
    /// `created_at + CLAIM_EXPIRY_SECONDS`.
    pub expires_at: u64,
}

/// The primary on-chain record for a registered project.
///
/// Written by `register_project`; mutated by `update_project`,
/// `archive_project`, `reactivate_project`, `initiate_transfer`,
/// `accept_transfer`, and several verification/verification-renewal paths.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Project {
    /// Unique monotonically-increasing project identifier assigned at
    /// registration time.
    pub id: u64,
    /// Address that currently owns the project. Updated by
    /// `accept_transfer` when an ownership transfer completes.
    pub owner: Address,
    /// Human-readable project name (max `MAX_NAME_LEN` bytes).
    /// Changing this field while the project is `Verified` invalidates the
    /// current verification (major-metadata rule).
    pub name: String,
    /// URL-safe slug (`[a-z0-9-]`). Used as a stable human-readable key in
    /// external links. Immutable once the project is `Verified`.
    pub slug: String,
    /// Short description of the project.
    pub description: String,
    /// Category label (e.g. "DeFi", "NFT", "Infrastructure").
    pub category: String,
    /// Project website URL. Changing this field while `Verified` invalidates
    /// the current verification (major-metadata rule).
    pub website: Option<String>,
    /// SPDX license identifier or free-text note (e.g. "Apache-2.0").
    pub license: Option<String>,
    /// IPFS CID of the project's logo image.
    pub logo_cid: Option<String>,
    /// IPFS CID of the off-chain metadata document. Changing this field while
    /// `Verified` invalidates the current verification (major-metadata rule).
    /// Must conform to `docs/project-metadata.schema.json`.
    pub metadata_cid: Option<String>,
    /// Current verification status of the project. Transitions are validated
    /// by `VerificationStateMachine` — see `verification_registry/state_machine.rs`.
    pub verification_status: VerificationStatus,
    /// ID of the most recent active `VerificationRecord` for this project.
    /// `None` until the first verification request is submitted. Updated each
    /// time a new request is created (the old record is retained for history).
    pub current_verification_id: Option<u64>,
    /// Whether the project has been archived by its owner.
    /// Archived projects cannot be updated, receive reviews, or request
    /// verification until reactivated via `reactivate_project`.
    pub archived: bool,
    /// Whether the project is open for ownership claims.
    /// Set by the current owner via `set_project_claimable`. When `true`,
    /// any address may submit a claim request; when `false` claims are blocked.
    pub claimable: bool,
    /// Lifecycle maturity signal set by the owner via
    /// `set_project_lifecycle_status`. Used by frontends to surface project
    /// stability (Active, Beta, Paused, Deprecated, Sunset). Does not affect
    /// any on-chain permissions.
    pub lifecycle_status: ProjectLifecycleStatus,
    /// Who may read the project (#874). Defaults to `Public` at registration.
    /// Changed by the owner via `set_project_visibility`.
    pub visibility: ProjectVisibility,
    /// Unix timestamp (seconds) when the project was first registered.
    pub created_at: u64,
    /// Unix timestamp (seconds) of the most recent update to any project field.
    pub updated_at: u64,
    /// Up to `MAX_TAGS_PER_PROJECT` short tag strings for discovery.
    pub tags: Option<Vec<String>>,
    /// Map of platform name → URL for social/community links.
    pub social_links: Option<Map<String, String>>,
    /// Optional Unix timestamp (seconds) of the project's public launch.
    /// Informational only.
    pub launch_timestamp: Option<u64>,
    /// Optional list of maintainer addresses. Maintainers have no on-chain
    /// privilege beyond being listed here; they cannot update the project or
    /// request verification on the owner's behalf.
    pub maintainers: Option<Vec<Address>>,
    /// URL of the project's bug-bounty or security-disclosure programme.
    pub bounty_url: Option<String>,
    /// URL of the project's source-code repository.
    pub repository_url: Option<String>,
    /// Published security contact (e-mail, URL, or `security.txt` reference).
    /// Settable by the owner via `set_security_contact`.
    pub security_contact: Option<String>,
    /// IPFS CID of the proof document for the security contact attestation.
    /// Set alongside `security_contact` when the owner calls
    /// `set_security_contact` with a non-empty proof CID.
    /// Cleared when `security_contact` is removed.
    pub security_contact_proof_cid: Option<String>,
    /// Whether the security contact has been verified by an admin via
    /// `verify_security_contact`. Automatically cleared when
    /// `security_contact` is updated or removed.
    pub security_contact_verified: bool,
    /// Optional ISO 639-1 two-letter language code indicating the primary
    /// language of the project's documentation and interface (e.g., "en", "es").
    /// Used for international discovery and filtering.
    pub language_code: Option<String>,
    /// Custom verification requirements for this project, stored as IPFS CIDs
    /// pointing to off-chain requirement definition documents. These define
    /// additional criteria that must be met before verification approval.
    /// The contract validates these requirements before allowing verification.
    pub verification_requirements: Option<Vec<String>>,
    /// Unix timestamp (seconds) when the project was soft-deleted (#875).
    /// `None` while the project is live.
    pub deleted_at: Option<u64>,
    /// Unix timestamp (seconds) after which a soft-deleted project may be
    /// auto-purged. Zero while the project is live.
    pub recoverable_until: u64,
}

/// Verification requirement record containing metadata about custom requirements.
///
/// Stored separately from Project to allow querying requirements without
/// fetching the full project struct.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectVerificationRequirements {
    /// ID of the project these requirements belong to.
    pub project_id: u64,
    /// List of IPFS CIDs pointing to requirement definition documents.
    /// Each CID should reference a JSON document conforming to a
    /// verification-requirements schema.
    pub requirement_cids: Vec<String>,
    /// Unix timestamp (seconds) when requirements were last updated.
    pub updated_at: u64,
    /// Address that last updated the requirements (owner or admin).
    pub updated_by: Option<Address>,
}

/// Result of an admin audit to check requirement-tier consistency.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerificationRequirementAudit {
    /// ID of the project that was audited.
    pub project_id: u64,
    /// Whether the requirements are consistent with the project's tier.
    pub is_consistent: bool,
    /// List of inconsistencies found (empty if consistent).
    pub inconsistencies: Vec<String>,
    /// Unix timestamp when the audit was performed.
    pub audited_at: u64,
    /// Admin who performed the audit.
    pub audited_by: Address,
}

/// Read-only view of a project's security contact, returned by
/// `get_security_contact_status`. Avoids fetching the full `Project`
/// struct when only the security-contact fields are needed.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectRegionHierarchy {
    pub continent: String,
    pub country_code: String,
    pub region: Option<String>,
    pub city: Option<String>,
}

#[contracttype]
#[derive(Clone, Debug)]
pub struct ProjectVersion {
    pub project_id: u64,
    pub version: u32,
    pub project: Project,
    pub region: Option<ProjectRegionHierarchy>,
    pub legacy_region: Option<String>,
    pub timestamp: u64,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectRegionStats {
    pub project_count: u64,
    pub review_count: u32,
    pub rating_sum: u64,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SecurityContactStatus {
    /// The published security contact string (e-mail, URL, etc.), if any.
    pub contact: Option<String>,
    /// IPFS CID of the supporting proof document, if provided.
    pub proof_cid: Option<String>,
    /// Whether the contact has been verified by an admin.
    pub verified: bool,
}

/// Type of media entry for project gallery.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MediaType {
    /// Screenshot or static image.
    Image,
    /// Video demonstration or walkthrough.
    Video,
    /// Interactive demo or embedded content.
    Demo,
    /// Other media type.
    Other,
}

/// A single media entry in a project's gallery.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MediaEntry {
    /// IPFS CID of the media content.
    pub cid: String,
    /// Type of media.
    pub media_type: MediaType,
    /// Unix timestamp when this media was added.
    pub added_at: u64,
}

/// A moderation report submitted against a project.
///
/// Reports are stored as a `Vec<ProjectReport>` under
/// `ExtensionKey::ProjectReports(project_id)`. The count is cached
/// separately for cheap access without deserialising the full list.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectReport {
    /// ID of the reported project.
    pub project_id: u64,
    /// Address that submitted the report.
    pub reporter: Address,
    /// IPFS CID of the report content / evidence document.
    pub reason_cid: String,
    /// Unix timestamp (seconds) when the report was submitted.
    pub timestamp: u64,
    /// Globally unique report ID (#920).
    pub report_id: u64,
    /// Category used to route the report to a specialised review team (#920).
    pub category: ReportCategory,
    /// Moderator currently assigned to review the report, if routed (#920).
    pub assigned_moderator: Option<Address>,
    /// Evidence documents (screenshots, archives) attached as IPFS CIDs.
    /// Append-only, capped at `MAX_REPORT_EVIDENCE` (#921).
    pub evidence_cids: Vec<String>,
}

/// Outcome of a moderator's review of a report (#922).
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReportDecision {
    /// The report was found to be without merit.
    Dismissed,
    /// The report was upheld and moderation action was taken.
    ActionTaken,
}

/// Moderation decision recorded against a report (#922).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReportDecisionRecord {
    pub report_id: u64,
    pub decision: ReportDecision,
    /// Moderator that made the decision.
    pub moderator: Address,
    /// Optional IPFS CID of the moderator's notes.
    pub notes_cid: Option<String>,
    pub decided_at: u64,
}

/// Lifecycle of a moderation appeal (#922).
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AppealStatus {
    /// Awaiting review by the assigned senior moderator.
    Pending,
    /// The original decision was confirmed.
    Upheld,
    /// The original decision was reversed.
    Overturned,
}

/// An appeal against a moderation decision, routed to a senior moderator (#922).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppealRecord {
    pub appeal_id: u64,
    /// Report whose decision is being appealed.
    pub report_id: u64,
    pub project_id: u64,
    /// Reporter or project owner that filed the appeal.
    pub appellant: Address,
    /// Decision being appealed.
    pub original_decision: ReportDecision,
    /// Moderator that made the original decision.
    pub original_moderator: Address,
    pub appeal_reason: String,
    /// Senior moderator the appeal was routed to.
    pub assigned_senior_moderator: Address,
    pub status: AppealStatus,
    /// Resolution explanation from the senior moderator.
    pub resolution: Option<String>,
    pub resolved_by: Option<Address>,
    pub filed_at: u64,
    pub resolved_at: Option<u64>,
}

/// Appeal counters, tracked per original moderator and globally (#922).
#[contracttype]
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct AppealStats {
    pub total: u32,
    pub pending: u32,
    pub upheld: u32,
    pub overturned: u32,
}

/// Audit-trail entry recorded each time evidence is attached to a report.
/// Entries are append-only and never removed (#921).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReportEvidenceAttachment {
    /// Report the evidence was attached to.
    pub report_id: u64,
    /// IPFS CID of the evidence document.
    pub evidence_cid: String,
    /// Position of the CID in the report's `evidence_cids`.
    pub index: u32,
    /// Address that attached the evidence.
    pub attached_by: Address,
    /// Unix timestamp (seconds) when the evidence was attached.
    pub attached_at: u64,
}

/// Category of a project report. Each category can be routed to its own
/// moderator team via a `ReportRoutingRule` (#920).
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReportCategory {
    Spam,
    Abuse,
    Copyright,
    Scam,
    LowQuality,
    Other,
}

/// Routing rule mapping a report category to the moderators that handle it.
/// Reports are distributed round-robin across `moderators` (#920).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReportRoutingRule {
    /// Category this rule applies to.
    pub category: ReportCategory,
    /// Moderators (admins) that review reports in this category.
    pub moderators: Vec<Address>,
    /// Index into `moderators` of the next moderator to receive a report.
    pub next_index: u32,
    /// Admin that last updated the rule.
    pub updated_by: Address,
    /// Unix timestamp (seconds) of the last update.
    pub updated_at: u64,
}

/// Record of a report being assigned to a moderator (#920).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReportAssignment {
    /// Report that was assigned.
    pub report_id: u64,
    /// Moderator the report is assigned to.
    pub moderator: Address,
    /// Category the report was routed under.
    pub category: ReportCategory,
    /// Admin that triggered the assignment (`None` when auto-routed on submission).
    pub assigned_by: Option<Address>,
    /// Unix timestamp (seconds) of the assignment.
    pub assigned_at: u64,
}

/// Verification lifecycle status for a project.
///
/// Transitions are enforced by `VerificationStateMachine`. Only the paths
/// below are valid; any other transition returns `InvalidStatus`.
///
/// ```text
/// Unverified ──request──► Pending ──approve──► Verified ──revoke──► Unverified
///                │                  └──reject──► Rejected
///                ◄──────────── re-request ───────────┘
/// ```
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VerificationStatus {
    /// No verification request has been submitted, or a previous verification
    /// was revoked by an admin.
    Unverified,
    /// A verification request has been submitted and is awaiting admin review.
    Pending,
    /// The project has been verified by an admin.
    Verified,
    /// The project's verification is temporarily unavailable while it is investigated.
    Suspended,
    /// The most recent verification request was rejected by an admin.
    /// The owner may re-pay the fee and re-submit.
    Rejected,
    /// The project is within its initial 30-day probationary period under enhanced monitoring.
    Probationary,
}

/// Project lifecycle status for managing project activity state.
/// Allows project owners to signal project maturity, stability, and maintenance status.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProjectLifecycleStatus {
    /// Active development - project is regularly maintained
    Active,
    /// Beta/experimental - not yet stable for production use
    Beta,
    /// Paused - temporarily not maintained
    Paused,
    /// Deprecated - no longer recommended for new use
    Deprecated,
    /// Sunset - officially discontinued
    Sunset,
    /// Abandoned with no expected further maintenance
    Abandoned,
}

/// Project visibility mode (#874).
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProjectVisibility {
    /// Readable by anyone and included in public listings.
    Public,
    /// Readable only by the owner and contract admins.
    Private,
    /// Readable by the owner, listed maintainers, and contract admins.
    Restricted,
}

/// Reason recorded when a project is archived (#873).
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArchiveReason {
    /// Temporarily archived while the project undergoes maintenance.
    Maintenance,
    /// Archived because the project moved to a new home or contract.
    Migration,
    /// Archived because the project has been discontinued.
    Discontinuation,
}

/// Archive lifecycle operation recorded in the archive audit log (#873).
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArchiveAction {
    Archived,
    Reactivated,
}

/// Append-only audit log entry for archive/unarchive operations (#873).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ArchiveAuditEntry {
    pub project_id: u64,
    pub action: ArchiveAction,
    pub caller: Address,
    /// Reason supplied at archive time; `None` for reactivation or when the
    /// project was archived without a reason (e.g. `archive_project`).
    pub reason: Option<ArchiveReason>,
    pub timestamp: u64,
}

/// Scheduled deprecation and sunset metadata for a project.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectSunsetPlan {
    pub project_id: u64,
    pub announced_at: u64,
    pub sunset_at: u64,
    pub alternative_project_ids: Vec<u64>,
    pub redirect_project_id: Option<u64>,
    pub archived_at: Option<u64>,
}

/// Complete record of a single verification request, including its outcome.
///
/// One record is created per `request_verification` call. Records are
/// immutable after their final state is set (`decided_at > 0`). The
/// project's `current_verification_id` always points to the most recently
/// created record; older records are retained for history.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerificationRecord {
    /// Unique monotonically-increasing identifier for this request.
    pub request_id: u64,
    /// ID of the project this request belongs to.
    pub project_id: u64,
    /// Address that submitted the verification request (must be the
    /// project owner at the time of submission).
    pub requester: Address,
    /// Current status of this record. Starts as `Pending`; transitions to
    /// `Verified` on approval, `Rejected` on rejection, or `Unverified` on
    /// revocation.
    pub status: VerificationStatus,
    /// IPFS CID of the evidence document provided by the requester.
    /// Must conform to `docs/verification-evidence.schema.json`.
    pub evidence_cid: String,
    /// Unix timestamp (seconds) when the request was submitted.
    pub requested_at: u64,
    /// Unix timestamp (seconds) when an admin approved, rejected, or revoked
    /// this request. Zero while the request is still `Pending`.
    pub decided_at: u64,
    /// Fee amount (in the smallest unit of the configured token) that was
    /// consumed when this request was submitted. Stored here so a refund can
    /// be issued without re-reading the payment record (which is cleared on
    /// consumption).
    pub fee_amount: u128,
    /// Optional admin-supplied reason for a revocation. Non-`None` only when
    /// `status == Unverified` and the transition was triggered by an admin
    /// calling `revoke_verification`.
    pub revoke_reason: Option<String>,
    /// Unix timestamp when verification expires (0 = no expiry).
    /// Set to `requested_at + verification_duration` on approval. After this
    /// timestamp the project's verified status is considered lapsed and it
    /// must renew via `request_renewal`.
    pub expires_at: u64,
    /// Unix timestamp when verification was last renewed.
    /// Updated by `approve_renewal`; zero until the first renewal.
    pub last_renewed_at: u64,
    /// Admin assigned to review this verification request via
    /// `assign_verification`. `None` until explicitly assigned.
    pub assigned_admin: Option<Address>,
    /// Admin who approved this request. `None` until the request is approved.
    pub approver: Option<Address>,
    /// Unix timestamp when the request was approved. Zero until approved.
    pub approved_at: u64,
    /// Free-form notes supplied by the approver. Empty when none were given.
    pub approval_notes: String,
}

/// Immutable record of a single verification rejection.
///
/// Rejections are kept separately from `VerificationRecord` so that a project
/// with several rejected attempts retains every rejection even after a later
/// request supersedes the record pointed to by `current_verification_id`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RejectionRecord {
    /// One-based index of this rejection within the project's rejections.
    pub rejection_id: u32,
    pub project_id: u64,
    pub request_id: u64,
    /// Address that submitted the rejected request.
    pub requester: Address,
    /// Admin who rejected the request.
    pub rejected_by: Address,
    pub rejected_at: u64,
    /// Admin-supplied reason. Empty when none was given.
    pub reason: String,
}

/// Kind of verification decision captured in the audit trail.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VerificationAuditAction {
    Approved,
    Rejected,
    Revoked,
    Suspended,
    Restored,
    RenewalApproved,
    RenewalRejected,
}

/// Append-only audit trail entry for a verification decision. Entries are
/// never updated or removed once written.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerificationAuditEntry {
    /// Globally unique, monotonically increasing entry ID.
    pub entry_id: u64,
    pub project_id: u64,
    pub request_id: u64,
    pub action: VerificationAuditAction,
    /// Admin who made the decision.
    pub actor: Address,
    pub timestamp: u64,
    /// Approval notes or rejection/revocation/suspension reason.
    pub notes: String,
}

/// Filter applied to audit trail queries and exports. Every `None` field
/// matches all entries; `from_ts` / `to_ts` are inclusive bounds.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerificationAuditFilter {
    pub actor: Option<Address>,
    pub from_ts: Option<u64>,
    pub to_ts: Option<u64>,
    pub action: Option<VerificationAuditAction>,
}

/// Batch export of verification audit data in a stable compliance format.
///
/// `digest` is the SHA-256 of the XDR-encoded `entries` vector so auditors
/// can verify an export has not been altered after it was produced.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerificationAuditExport {
    /// Export format version; bumped on any breaking layout change.
    pub format_version: u32,
    pub generated_at: u64,
    pub project_ids: Vec<u64>,
    pub filter: VerificationAuditFilter,
    pub entries: Vec<VerificationAuditEntry>,
    pub rejections: Vec<RejectionRecord>,
    pub total_entries: u32,
    /// True when the export hit `MAX_AUDIT_EXPORT_ENTRIES` and was cut short.
    pub truncated: bool,
    pub digest: BytesN<32>,
}

/// Immutable snapshot of the evidence CID used by a verification request.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerificationEvidenceVersion {
    /// One-based version number within the verification request.
    pub version: u32,
    /// Evidence CID at this version.
    pub evidence_cid: String,
    /// Address that submitted this version.
    pub submitted_by: Address,
    /// Unix timestamp when this version was recorded.
    pub submitted_at: u64,
}

/// Probationary verification status record tracking the initial monitoring period after approval.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProbationRecord {
    /// ID of the project in probation.
    pub project_id: u64,
    /// ID of the verification request that was approved into probation.
    pub request_id: u64,
    /// Admin that approved the verification.
    pub approved_by: Address,
    /// Ledger timestamp when the 30-day probationary period started.
    pub started_at: u64,
    /// Ledger timestamp when the probationary period ends (started_at + 30 days).
    pub probation_until: u64,
    /// Whether the project has completed probation and auto-promoted to full verification.
    pub is_promoted: bool,
    /// Whether the project was revoked during probation without a full review.
    pub is_revoked: bool,
    /// Whether enhanced monitoring rules and lower reporting thresholds apply.
    pub enhanced_monitoring: bool,
    /// Count of incidents or flags recorded during the probationary period.
    pub incident_count: u32,
}

/// Incident or alert recorded against a probationary project during enhanced monitoring.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProbationIncident {
    /// Sequential incident index for this project.
    pub incident_id: u32,
    /// Project ID under monitoring.
    pub project_id: u64,
    /// Address that reported the incident or alert.
    pub reporter: Address,
    /// Description of the incident or discrepancy observed.
    pub details: String,
    /// Ledger timestamp when the incident was recorded.
    pub recorded_at: u64,
}

/// Configuration settings for the probationary verification system.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProbationConfig {
    /// Configured probationary duration in seconds (default: 30 days).
    pub duration_secs: u64,
    /// Whether enhanced monitoring is actively enforced during probation.
    pub enhanced_monitoring_active: bool,
}

/// Pair of immutable evidence snapshots selected for comparison.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerificationEvidenceComparison {
    pub first: VerificationEvidenceVersion,
    pub second: VerificationEvidenceVersion,
    pub changed: bool,
}

// ── Recommendation system (#749) ─────────────────────────────────────────────

/// Algorithm used to rank or explain a recommendation.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecommendationAlgorithm {
    Popular,
    TopRated,
    Similar,
    Trending,
    Featured,
    Personalised,
    Custom,
}

/// Downstream engagement that can be attributed to a recommendation.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecommendationEngagementKind {
    Impression,
    Click,
    Follow,
    Bookmark,
    Endorse,
    Review,
}

/// Persisted recommendation with immutable creation-time signals and score.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Recommendation {
    pub id: u64,
    pub target_project_id: u64,
    pub algorithm: RecommendationAlgorithm,
    pub reference_project_id: Option<u64>,
    pub audience: Option<Address>,
    pub score: Option<u64>,
    pub label: Option<String>,
    pub created_at: u64,
    pub variant: RecommendationVariant,
}

/// User-supplied thumbs up/down feedback, submitted once per recommendation.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecommendationFeedback {
    pub recommendation_id: u64,
    pub user: Address,
    pub helpful: bool,
    pub created_at: u64,
}

/// Aggregated recommendation funnel and effectiveness metrics.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecommendationAnalytics {
    pub recommendation_id: u64,
    pub impressions: u64,
    pub clicks: u64,
    pub conversions: u64,
    pub click_through_rate_ppm: u32,
    pub conversion_rate_ppm: u32,
    pub helpful_count: u64,
    pub not_helpful_count: u64,
    pub helpful_ratio_ppm: u32,
    pub follow_engagements: u64,
    pub bookmark_engagements: u64,
    pub endorse_engagements: u64,
    pub review_engagements: u64,
    pub effectiveness_score_bps: u32,
}

/// A/B experiment arm assigned deterministically to a viewer.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecommendationVariant {
    VariantA,
    VariantB,
}

/// Active algorithm A/B test. `split_bps` is the share assigned to variant B.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecommendationABConfig {
    pub enabled: bool,
    pub split_bps: u32,
    pub variant_a: RecommendationAlgorithm,
    pub variant_b: RecommendationAlgorithm,
    /// Human-readable experiment hypothesis (max `MAX_AB_TEST_DESC_LEN`).
    pub description: String,
}

/// Aggregate funnel metrics for one A/B arm.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecommendationABAnalytics {
    pub variant: RecommendationVariant,
    pub impressions: u64,
    pub clicks: u64,
    pub conversions: u64,
    pub click_through_rate_ppm: u32,
    pub conversion_rate_ppm: u32,
}

/// One entry in a viewer's bounded project-viewing history.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectView {
    pub project_id: u64,
    pub viewed_at: u64,
}

/// Operation applied by a batch verification decision.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VerificationBatchAction {
    Approve,
    Reject,
}

/// Result for one request in a successful batch decision.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerificationBatchResult {
    pub request_id: u64,
    pub project_id: u64,
    pub status: VerificationStatus,
    pub decided_at: u64,
}

/// Report returned after an atomic batch verification decision.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerificationBatchReport {
    pub action: VerificationBatchAction,
    pub total: u32,
    pub results: Vec<VerificationBatchResult>,
}

/// A formal appeal against a rejection, including the additional evidence
/// submitted by the owner and the result of the appeal review.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerificationAppeal {
    /// Project whose verification was rejected.
    pub project_id: u64,
    /// Request ID that was rejected.
    pub request_id: u64,
    /// Project owner that submitted the appeal.
    pub owner: Address,
    /// Admin whose rejection is being appealed.
    pub rejected_by: Address,
    /// Additional evidence CID submitted with the appeal.
    pub evidence_cid: String,
    /// Ledger timestamp when the appeal was submitted.
    pub submitted_at: u64,
    /// Admin who reviewed the appeal, if reviewed.
    pub reviewed_by: Option<Address>,
    /// The appeal outcome, if a review has occurred.
    pub approved: Option<bool>,
    /// Timestamp when the appeal was reviewed, or zero if still pending.
    pub reviewed_at: u64,
}

/// Per-project rejection state used to track the current rejection and the
/// number of appeals already filed for it.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerificationRejectionState {
    pub project_id: u64,
    pub request_id: u64,
    pub rejected_by: Address,
    pub rejected_at: u64,
    pub appeal_count: u32,
}

/// An auditable verification suspension and its eventual restoration.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerificationSuspension {
    pub project_id: u64,
    pub request_id: u64,
    pub admin: Address,
    pub reason: String,
    pub investigation_ticket: String,
    pub suspended_at: u64,
    pub restore_at: u64,
    pub restored_at: Option<u64>,
    pub restored_by: Option<Address>,
}

/// Configurable coefficients for the deterministic on-chain risk model.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerificationRiskModel {
    pub model_version: u32,
    pub age_weight: u32,
    pub reputation_weight: u32,
    pub rating_weight: u32,
    pub threshold: u32,
}

/// Risk assessment captured when a verification request is submitted.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerificationRiskAssessment {
    pub request_id: u64,
    pub project_id: u64,
    pub model_version: u32,
    pub project_age_score: u32,
    pub reputation_score: u32,
    pub rating_score: u32,
    pub score: u32,
    pub threshold: u32,
    pub flagged: bool,
    pub override_flag: Option<bool>,
    pub overridden_by: Option<Address>,
    pub assessed_at: u64,
}

/// Record of a completed verification renewal.
///
/// Created by `approve_renewal` and stored alongside the canonical
/// `VerificationRecord` to give indexers a full renewal history.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerificationRenewalRecord {
    /// ID of the project whose verification was renewed.
    pub project_id: u64,
    /// Address that submitted the renewal request (must be the project owner).
    pub requester: Address,
    /// Status of the project's verification at the time of renewal
    /// (always `Verified` for a successful renewal record).
    pub status: VerificationStatus,
    /// IPFS CID of the evidence document submitted with the renewal request.
    pub evidence_cid: String,
    /// Unix timestamp (seconds) when the renewal was approved.
    pub timestamp: u64,
    /// Fee amount (in the smallest unit of the configured token) consumed for
    /// this renewal.
    pub fee_amount: u128,
    /// Unix timestamp when the renewed verification expires.
    pub expires_at: u64,
}

/// Fee configuration for contract operations
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FeeConfig {
    /// SAC token address used for fee payments, or `None` when fees are
    /// free (zero-amount). When non-`None`, `verification_fee` and
    /// `registration_fee` must be transferred in this token.
    pub token: Option<Address>,
    /// Fee amount (smallest token unit) charged per `request_verification`
    /// call. Zero disables the verification fee.
    pub verification_fee: u128,
    /// Fee amount (smallest token unit) charged per `register_project` call.
    /// Zero disables the registration fee.
    pub registration_fee: u128,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RewardPoolConfig {
    pub token: Address,
    pub period_duration: u64,
    pub max_reviewers: u32,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReviewerReward {
    pub period_id: u64,
    pub reviewer: Address,
    pub quality_score: u128,
    pub amount: u128,
    pub claimed_at: Option<u64>,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RewardPeriod {
    pub id: u64,
    pub start_at: u64,
    pub end_at: u64,
    pub pool_amount: u128,
    pub total_quality_score: u128,
    pub rewards: Vec<ReviewerReward>,
}

/// The lifecycle state of a fee payment for a single operation.
///
/// # State Machine
///
/// ```text
/// [Unpaid]
///     │  pay_fee() / pay_registration_fee()
///     ▼
/// [Pending]   ← FeePaidForProject flag set, FeePaymentRecord stored
///     │  request_verification() / register_project()
///     │  (consume_fee_payment / consume_registration_fee_payment)
///     ├──────────────────────────────────────────────┐
///     ▼                                              ▼
/// [Consumed]                                   [Cancelled]
///     │  (flag cleared, record retained)            │  cancel_fee_payment()
///     │  reject_verification()                      │  (flag cleared, refund transferred)
///     │  record_verification_refund()               ▼
///     ▼                                         [terminal]
/// [RefundPending]  ← FeeRefundRecord { claimed_at: None }
///     │  claim_fee_refund()
///     ▼
/// [Refunded]       ← FeeRefundRecord { claimed_at: Some(ts) }
/// ```
///
/// # Transition Rules
///
/// | From          | To            | Trigger                             | Guard                          |
/// |---------------|---------------|-------------------------------------|-------------------------------|
/// | Unpaid        | Pending       | `pay_fee` / `pay_registration_fee`  | Token transfer succeeds        |
/// | Pending       | Consumed      | `consume_fee_payment`               | Paid flag set, not expired     |
/// | Pending       | Cancelled     | `cancel_fee_payment`                | Payer or admin; not Pending/Verified |
/// | Consumed      | RefundPending | `record_verification_refund`        | Verification rejected; amount > 0 |
/// | RefundPending | Refunded      | `claim_fee_refund`                  | Payer or admin; not already claimed |
///
/// Any transition not listed above is invalid and returns `InvalidStatus` or
/// `RefundAlreadyClaimed`.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FeePaymentStatus {
    /// No fee has been paid yet for this operation.
    Unpaid,
    /// Fee has been paid and is waiting to be consumed by the operation.
    Pending,
    /// Fee was consumed when the operation was submitted for review.
    Consumed,
    /// Fee payment was cancelled and funds were returned to the payer.
    Cancelled,
    /// Verification was rejected; a refund is recorded but not yet claimed.
    RefundPending,
    /// Refund has been paid out to the original payer.
    Refunded,
}

impl FeePaymentStatus {
    /// Validate that a state transition is permitted.
    ///
    /// Returns `Ok(())` for all valid transitions; `Err(InvalidStatus)` for
    /// any invalid transition.  This is the single source of truth for which
    /// transitions are legal in the fee state machine.
    pub fn validate_transition(
        from: FeePaymentStatus,
        to: FeePaymentStatus,
    ) -> Result<(), crate::errors::ContractError> {
        let valid = matches!(
            (from, to),
            (Self::Unpaid, Self::Pending)
                | (Self::Pending, Self::Consumed)
                | (Self::Pending, Self::Cancelled)
                | (Self::Consumed, Self::RefundPending)
                | (Self::RefundPending, Self::Refunded)
        );
        if valid {
            Ok(())
        } else {
            Err(crate::errors::ContractError::InvalidStatus)
        }
    }
}

/// Record of a completed fee payment. Stored under
/// `ExtensionKey::FeePaymentDetails(project_id)` for verification fees
/// or `ExtensionKey::RegistrationFeePaymentDetails(address)` for
/// registration fees. Retained as an audit trail even after the payment
/// flag is consumed.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FeePaymentRecord {
    /// Unix timestamp (seconds) when the payment was made.
    pub paid_at: u64,
    /// Address that executed the payment (must be the project owner or
    /// registrant).
    pub payer: Address,
    /// Amount paid in the smallest unit of `token`.
    pub amount: u128,
    /// Token the fee was paid in. `None` when the fee was configured as
    /// free (zero-amount) and no token transfer occurred.
    pub token: Option<Address>,
}

/// A refund owed to a project owner after their verification request was
/// rejected (issue #472).
///
/// Rejection records the debt rather than transferring immediately: paying out
/// requires the treasury's authorization, and the rejecting admin cannot be
/// expected to hold the treasury key. The payer (or an admin acting for them)
/// settles it later via `claim_fee_refund`, and that transaction carries the
/// treasury signature.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FeeRefundRecord {
    /// Project whose verification fee is being refunded.
    pub project_id: u64,
    /// Verification request that was rejected.
    pub request_id: u64,
    /// Address that paid the fee and is owed the refund.
    pub payer: Address,
    /// Amount owed, in the smallest unit of `token`.
    /// Accumulated across multiple rejections if the owner re-paid and was
    /// rejected again before claiming the outstanding refund.
    pub amount: u128,
    /// Token the fee was paid in. `None` when the fee was configured as free.
    pub token: Option<Address>,
    /// Ledger timestamp at which the refund became claimable.
    pub created_at: u64,
    /// Ledger timestamp of the payout, or `None` while still outstanding.
    pub claimed_at: Option<u64>,
}

/// Immutable snapshot of one fee-configuration change, appended to the history
/// list whenever `set_fee` (or an equivalent timelock/proposal path) succeeds.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FeeConfigHistoryEntry {
    /// Admin address that executed the change.
    pub admin: Address,
    /// Token address before the change, or `None` if fees were free.
    pub old_token: Option<Address>,
    /// Verification fee before the change, or `None` for the initial entry.
    pub old_verification_fee: Option<u128>,
    /// Registration fee before the change, or `None` for the initial entry.
    pub old_registration_fee: Option<u128>,
    /// Treasury address before the change, or `None` for the initial entry.
    pub old_treasury: Option<Address>,
    /// New token address after the change.
    pub token: Option<Address>,
    /// New verification fee after the change.
    pub verification_fee: u128,
    /// New registration fee after the change.
    pub registration_fee: u128,
    /// New treasury address after the change.
    pub treasury: Address,
    /// Unix timestamp (seconds) when the change was applied.
    pub timestamp: u64,
}

// ── Project dependencies ─────────────────────────────────────────────────────

/// External dependency reference can point to an internal project id,
/// an external IPFS CID, an external URL, or a Stellar contract address.
///
/// Exactly one of the four fields should be `Some`; the others should be
/// `None`. Using more than one field in a single `DependencyRef` is
/// permitted by the type but semantically ambiguous.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DependencyRef {
    /// Another project inside this contract.
    pub project_id: Option<u64>,
    /// External content-addressed reference (e.g. ipfs cid).
    pub external_cid: Option<String>,
    /// External URL reference (http/https).
    pub external_url: Option<String>,
    /// External Stellar contract address (56-char Strkey, starts with 'C').
    pub external_contract: Option<String>,
    /// Compatible versions of the dependency (#923). Not part of the
    /// dependency's identity: two refs that differ only here are the same
    /// dependency.
    pub version_requirement: Option<VersionSpec>,
}

/// Comparison operator of a dependency version requirement (#923).
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VersionOperator {
    /// `1.2.3` — exactly this version.
    Exact,
    /// `^1.2` — same leftmost non-zero component, at or above the version.
    Caret,
    /// `~1.2.3` — same major.minor (same major if only major given).
    Tilde,
    /// `>=1.0` — this version or any later one.
    GreaterOrEqual,
}

/// A dependency version requirement such as `"^1.2"` (#923).
///
/// Callers only need to set `raw`; the contract re-parses it on
/// `add_dependency` / `update_dependency` and overwrites the parsed fields
/// with the canonical values.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VersionSpec {
    /// The spec as written, e.g. `"~1.2.3"`.
    pub raw: String,
    pub operator: VersionOperator,
    pub major: u32,
    pub minor: Option<u32>,
    pub patch: Option<u32>,
}

/// A single entry in a project's dependency list.
///
/// Dependencies are stored in a `Vec<ProjectDependency>` under
/// `ExtensionKey::ProjectDependencies(project_id)`. Adding a dependency
/// that creates a cycle or exceeds `MAX_DEPENDENCY_DEPTH` is rejected.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectDependency {
    /// The unique reference identifying the dependency.
    pub reference: DependencyRef,
    /// Optional free-form label (e.g. "oracle", "token", "protocol").
    pub label: Option<String>,
    /// Optional metadata CID describing the dependency.
    pub metadata_cid: Option<String>,
    /// Unix timestamp (seconds) when the dependency was added.
    pub added_at: u64,
    /// Unix timestamp (seconds) when the dependency was last updated.
    pub updated_at: u64,
}

/// Relationship type carried by an edge of a `DependencyGraph` (issue #924).
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DependencyRelation {
    /// `from` declares a project dependency on `to`.
    DependsOn,
    /// `from` is used by `to` (the reverse of `DependsOn`).
    UsedBy,
    /// `from` and `to` are linked via `link_project`; no dependency implied.
    RelatedTo,
}

/// A project reached while building a `DependencyGraph`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DependencyGraphNode {
    pub project_id: u64,
    /// Hops from the root project (the root itself is depth 0).
    pub depth: u32,
}

/// A directed, typed edge of a `DependencyGraph`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DependencyGraphEdge {
    pub from: u64,
    pub to: u64,
    pub relation: DependencyRelation,
}

/// Structured dependency graph rooted at one project, returned by
/// `get_dependency_graph` for indexers and frontends (issue #924).
///
/// The struct is XDR-encoded on chain and maps one-to-one onto a JSON object
/// (`{ root, max_depth, nodes: [...], edges: [...], ... }`) when decoded by an
/// RPC client, so no separate JSON serialisation is performed in the contract.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DependencyGraph {
    pub root: u64,
    /// Effective depth limit used for the traversal, after clamping to
    /// `MAX_DEPENDENCY_GRAPH_DEPTH`.
    pub max_depth: u32,
    /// Every project in the graph, root first, in breadth-first order.
    pub nodes: Vec<DependencyGraphNode>,
    pub edges: Vec<DependencyGraphEdge>,
    /// True when the `DependsOn` edges in the graph contain a cycle.
    pub has_cycle: bool,
    /// Projects that lie on (or between) dependency cycles. Empty when
    /// `has_cycle` is false.
    pub cycle_nodes: Vec<u64>,
    /// True when the traversal stopped early because of the depth limit or
    /// `MAX_DEPENDENCY_GRAPH_NODES`, i.e. more of the graph exists.
    pub truncated: bool,
}

/// Emitted when a project's featured status changes.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FeaturedProjectEvent {
    /// ID of the project whose featured status changed.
    pub project_id: u64,
    /// `true` when the project was featured; `false` when unfeatured.
    pub featured: bool,
    /// Admin address that made the change.
    pub admin: Address,
    /// Unix timestamp (seconds) when the change was applied.
    pub timestamp: u64,
}

/// A curated collection of projects, managed by admins.
///
// ── Bookmark Folder Types (#815) ─────────────────────────────────────────────

/// A user-owned folder for organizing bookmarks.
///
/// Folders are scoped per user (`owner`) and identified by a monotonically-
/// increasing `id` within the user's folder namespace (not global).  Each
/// folder stores a `Vec<u64>` of project IDs as its bookmark list under
/// `BookmarkKey::FolderBookmarks(owner, folder_id)`.
///
/// Nested folders are represented by an optional `parent_id`.  The depth limit
/// is enforced at creation time by `BookmarkRegistry`.  A `None` parent means
/// the folder is at the root level.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BookmarkFolder {
    /// Folder identifier (monotonically increasing, scoped per user).
    pub id: u64,
    /// Address that owns this folder.
    pub owner: Address,
    /// Human-readable folder name (max `MAX_FOLDER_NAME_LEN` bytes).
    pub name: String,
    /// Optional parent folder ID.  `None` = root-level folder.
    pub parent_id: Option<u64>,
    /// Unix timestamp (seconds) when the folder was created.
    pub created_at: u64,
    /// Unix timestamp (seconds) when the folder was last modified.
    pub updated_at: u64,
}

/// A smart folder that derives its bookmark list dynamically by applying a
/// `SmartFolderFilter` to the user's full bookmark set.  Smart folders are
/// read-only: bookmarks cannot be manually added or removed from them.
///
/// The smart folder record is stored but the resolved project-ID list is
/// computed on every `get_smart_folder_bookmarks` call (no caching).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SmartFolder {
    /// Smart folder identifier (scoped per user, separate counter from regular
    /// folders).
    pub id: u64,
    /// Address that owns this smart folder.
    pub owner: Address,
    /// Human-readable folder name.
    pub name: String,
    /// Filter criteria used to select bookmarks.
    pub filter: SmartFolderFilter,
    /// Unix timestamp (seconds) when the smart folder was created.
    pub created_at: u64,
    /// Unix timestamp (seconds) when the smart folder was last modified.
    pub updated_at: u64,
}

/// Optional verification-status filter for a smart folder.
///
/// `None` is represented as `Any` — the filter matches regardless of
/// verification status.  Using a dedicated enum avoids the Soroban-SDK
/// limitation that prevents `Option<ContractType-enum>` from being used
/// inside another `#[contracttype]` struct.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum VerificationStatusFilter {
    /// No filter — match any verification status.
    Any,
    /// Match only projects with the given verification status.
    Is(VerificationStatus),
}

/// Filter criteria for a smart folder.
///
/// A smart folder resolves to the set of bookmarked projects that match **all**
/// of the non-`Any` fields (AND semantics).  Fields set to `None`/`Any` are
/// ignored.
///
/// Callers can create a "match-all" smart folder by setting every field to
/// `None` — this mirrors the full bookmark list.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SmartFolderFilter {
    /// Only include bookmarks for projects in this category, if set.
    pub category: Option<String>,
    /// Only include bookmarks for projects carrying this tag, if set.
    pub tag: Option<String>,
    /// Only include bookmarks for projects with this verification status
    /// (`VerificationStatusFilter::Is(...)`) or any status (`Any`).
    pub verification_status: VerificationStatusFilter,
}

/// Rules used to auto-populate a smart bookmark collection (#914).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SmartBookmarkRules {
    /// Only include bookmarks for projects carrying this tag, if set.
    pub tag: Option<String>,
    /// Only include bookmarks for projects in this category, if set.
    pub category: Option<String>,
    /// Minimum registration date timestamp (seconds), inclusive, if set.
    pub min_date: Option<u64>,
    /// Maximum registration date timestamp (seconds), inclusive, if set.
    pub max_date: Option<u64>,
    /// Optional parent folder ID for nesting within user bookmarks.
    pub parent_id: Option<u64>,
}

/// A smart bookmark collection that auto-populates bookmarked projects based on rules (#914).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SmartBookmarkCollection {
    /// Monotonically increasing unique collection ID.
    pub id: u64,
    /// Owner address who created this collection.
    pub owner: Address,
    /// Human-readable collection name.
    pub name: String,
    /// Filtering rules.
    pub rules: SmartBookmarkRules,
    /// Optional parent folder ID (for nesting).
    pub parent_id: Option<u64>,
    /// Auto-populated project IDs matching the rules from user bookmarks.
    pub project_ids: Vec<u64>,
    /// Unix timestamp when created.
    pub created_at: u64,
    /// Unix timestamp when last refreshed / modified.
    pub updated_at: u64,
}


/// The member list is stored separately under
/// `ExtensionKey::CollectionProjects(id)` as a `Vec<u64>` of project IDs.
/// The collection record itself only stores metadata.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Collection {
    /// Unique monotonically-increasing collection identifier.
    pub id: u64,
    /// Address that owns and administers this collection.
    pub owner: Address,
    /// Human-readable collection name (max `MAX_COLLECTION_NAME_LEN` bytes).
    pub name: String,
    /// Short description of the collection's theme or curation criteria
    /// (max `MAX_COLLECTION_DESCRIPTION_LEN` bytes).
    pub description: String,
    /// Whether the collection is public (searchable/discoverable) or private (owner-only).
    pub is_public: bool,
    /// Whether community members may vote on this collection's membership
    /// (issue #907). When `false` the collection is curated exclusively by its
    /// owner / admins and `vote_on_collection_membership` rejects every call.
    pub voting_enabled: bool,
    /// Approval ratio (in basis points) required before a membership vote is
    /// auto-accepted (issue #907). `7_500` = 75 % approval.
    pub vote_threshold_bps: u32,
    /// Unix timestamp (seconds) when the collection was created.
    pub created_at: u64,
    /// Unix timestamp (seconds) when the collection metadata was last updated.
    pub updated_at: u64,
    /// Identifier of the parent collection when this collection is nested
    /// inside another one (`None` for a top-level collection).
    ///
    /// The hierarchy is a **forest**: every collection has at most one
    /// parent and the parent chain is acyclic (enforced by
    /// `CollectionRegistry::set_collection_parent`) and at most
    /// `MAX_COLLECTION_DEPTH` levels deep.
    ///
    /// Part of issue #905 ("Collection Hierarchies and Nesting").
    pub parent_collection_id: Option<u64>,
}

/// A node of a collection subtree returned by `get_collection_tree`.
///
/// The tree is returned in **breadth-first order** with explicit
/// parent/child links (`parent_id` / `child_ids`) rather than as a
/// recursively nested Rust type: a recursive `#[contracttype]` cannot be
/// represented in the contract ABI without risking unbounded recursion in
/// the generated conversion code, and the flat representation keeps every
/// node independently addressable for indexers.
///
/// Part of issue #905 ("Collection Hierarchies and Nesting").
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CollectionTreeNode {
    /// The collection record itself.
    pub collection: Collection,
    /// Depth of the node relative to the requested root (`0` for the root).
    pub depth: u32,
    /// Identifier of the parent collection (`None` for the root node).
    pub parent_id: Option<u64>,
    /// Identifiers of the direct children of this collection.
    pub child_ids: Vec<u64>,
}

/// Fine-grained pause state of the contract (issue #902).
///
/// Replaces the previous boolean pause flag.  The state describes *which*
/// family of operations is currently blocked:
///
/// | State | Effect |
/// |-------|--------|
/// | `Running` | Nothing is blocked. |
/// | `PausedAll` | Every mutating operation is blocked (read operations still work). |
/// | `PausedVerification` | Only verification operations are blocked. |
/// | `PausedFees` | Only fee operations are blocked. |
/// | `PausedReviews` | Only review operations are blocked. |
/// | `PausedVerificationAndFees` | Verification **and** fee operations are blocked (staged recovery phase 2). |
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PauseState {
    /// Normal operation — nothing is paused.
    Running,
    /// Emergency stop: every mutating operation is blocked.
    PausedAll,
    /// Only verification requests/approvals are blocked.
    PausedVerification,
    /// Only fee payments/refunds are blocked.
    PausedFees,
    /// Only review submission/moderation is blocked.
    PausedReviews,
    /// Verification and fee operations are blocked (used by the staged
    /// recovery plan of issue #904 — phase "reviews resumed").
    PausedVerificationAndFees,
}

/// The family of operations a pause check applies to (issue #902).
///
/// Every mutating entry point declares which family it belongs to; the
/// pause gate then decides whether that family is currently blocked.
/// See `PAUSE_MATRIX.md` for the full matrix.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PauseOperation {
    /// A generic mutating operation (project lifecycle, links, transfers,
    /// collections, bookmarks, changelog, …).  Blocked by `PausedAll` and
    /// during a staged recovery that has not reached its final phase.
    All,
    /// A read-only operation.  Read operations are **never** blocked by the
    /// pause gate — they are always available.
    Read,
    /// Verification requests, reviews of verification requests, renewals
    /// and appeals.
    Verification,
    /// Fee payments, cancellations and refunds.
    Fees,
    /// Review submission, editing and moderation.
    Reviews,
}

/// Full emergency-pause record (issues #901, #902 and #904).
///
/// Stored as a single ledger entry under `PauseKey::PauseState`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EmergencyPauseState {
    /// Current fine-grained pause state.
    pub state: PauseState,
    /// Human-readable reason for the pause (issue #901).  `None` when the
    /// contract was paused without giving a reason.
    pub pause_reason: Option<String>,
    /// Estimated resume time as a Unix timestamp (issue #901).  `None` when
    /// no estimate was supplied.
    pub estimated_resume: Option<u64>,
    /// Unix timestamp (seconds) of the most recent pause transition.
    pub paused_at: u64,
    /// Current staged-recovery phase (issue #904).  `0` means "no staged
    /// recovery in progress"; `MAX_RESUME_PHASE` means "fully resumed".
    pub resume_phase: u32,
}

/// Snapshot of the contract's operational status (issue #901).
///
/// Returned by the `get_contract_status` endpoint so frontends and
/// indexers can surface *why* the contract is paused (if it is) and which
/// operation families are currently blocked.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContractStatus {
    /// True when at least one operation family is blocked.
    pub is_paused: bool,
    /// Current fine-grained pause state.
    pub pause_state: PauseState,
    /// Human-readable pause reason (issue #901).
    pub pause_reason: Option<String>,
    /// Estimated resume time as a Unix timestamp (issue #901).
    pub estimated_resume: Option<u64>,
    /// Unix timestamp (seconds) of the most recent pause transition.
    pub paused_at: u64,
    /// Current staged-recovery phase (issue #904).
    pub resume_phase: u32,
    /// The operation families that are currently blocked.
    pub paused_operations: Vec<PauseOperation>,
}

// ── Collection membership voting (issue #907) ─────────────────────────────────

/// Direction of a community vote cast on a collection-membership proposal.
///
/// `Approve` asks for the project to be added to the collection, `Reject` asks
/// for it to be removed (or kept out).
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VoteDirection {
    Approve,
    Reject,
}

/// Terminal / non-terminal state of a collection-membership vote tally.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MembershipVoteOutcome {
    /// Not enough votes (or no threshold crossing) yet — the proposal is still open.
    Pending,
    /// The approval threshold was crossed — the project was added to the collection.
    Approved,
    /// The rejection threshold was crossed — the project was rejected.
    Rejected,
}

/// A single community vote on a collection-membership proposal.
///
/// Votes are append-only: one vote per `(collection_id, project_id, voter)`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CollectionMembershipVote {
    /// Collection the vote was cast in.
    pub collection_id: u64,
    /// Project the vote is about.
    pub project_id: u64,
    /// Address that cast the vote.
    pub voter: Address,
    /// Direction of the vote.
    pub direction: VoteDirection,
    /// Unix timestamp (seconds) when the vote was cast.
    pub created_at: u64,
}

/// Aggregated vote state for one `(collection_id, project_id)` pair.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CollectionVoteTally {
    /// Collection the tally belongs to.
    pub collection_id: u64,
    /// Project the tally is about.
    pub project_id: u64,
    /// Number of `Approve` votes.
    pub approve_votes: u32,
    /// Number of `Reject` votes.
    pub reject_votes: u32,
    /// Total number of votes cast.
    pub total_votes: u32,
    /// Approval ratio in basis points (`approve_votes * 10_000 / total_votes`).
    pub approval_bps: u32,
    /// Threshold (in basis points) that triggers auto-accept / auto-reject.
    pub threshold_bps: u32,
    /// Current resolution state of the proposal.
    pub outcome: MembershipVoteOutcome,
    /// Whether the proposal has been resolved (accept / reject applied).
    pub resolved: bool,
}

// ── Smart collections / rule-based curation (issue #906) ──────────────────────

/// A single curation rule used to auto-populate a smart collection.
///
/// A rule is a conjunction of the conditions that are set: a project matches
/// the rule when it satisfies **every** populated condition (tag, minimum
/// rating and/or category). A project is added to a smart collection when it
/// matches **at least one** of the collection's rules (disjunction across
/// rules).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CurationRule {
    /// Project tag the project must carry (exact, case-insensitive match).
    pub tag: Option<String>,
    /// Minimum average rating, scaled by 100 (`350` = 3.5 stars). The
    /// project's Bayesian-weighted `ProjectStats::average_rating` must be
    /// greater than or equal to this value.
    pub min_rating: Option<u32>,
    /// Category the project must belong to (case-insensitive match).
    pub category: Option<String>,
}

/// A rule-based ("smart") collection whose membership is derived from
/// [`CurationRule`]s instead of being hand-picked.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SmartCollection {
    /// Unique monotonically-increasing smart-collection identifier.
    pub id: u64,
    /// Admin address that owns the smart collection.
    pub owner: Address,
    /// Human-readable collection name.
    pub name: String,
    /// Description of the curation intent.
    pub description: String,
    /// The active rule set (version `rule_version`).
    pub rules: Vec<CurationRule>,
    /// Monotonically-increasing version of the active rule set.
    pub rule_version: u32,
    /// Whether the collection is public (discoverable) or private.
    pub is_public: bool,
    /// Unix timestamp (seconds) when the collection was created.
    pub created_at: u64,
    /// Unix timestamp (seconds) when the collection or its rules were updated.
    pub updated_at: u64,
    /// Unix timestamp (seconds) of the last successful refresh.
    pub last_refreshed_at: Option<u64>,
}

/// An immutable snapshot of a smart collection's rule set.
///
/// Snapshots are what makes rule versioning and rollback possible: every
/// rule change stores the *new* rule set under the next version number, and
/// `rollback_smart_collection_rules` re-activates a stored snapshot.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SmartCollectionRuleVersion {
    /// The smart collection this snapshot belongs to.
    pub collection_id: u64,
    /// Version number of the snapshot (1-based, monotonically increasing).
    pub version: u32,
    /// The rule set captured by this snapshot.
    pub rules: Vec<CurationRule>,
    /// Unix timestamp (seconds) when the snapshot was created.
    pub created_at: u64,
    /// Admin that created the snapshot.
    pub created_by: Address,
    /// Optional human-readable note (e.g. the rollback reason).
    pub note: Option<String>,
}

/// Result of a smart-collection refresh (lazy evaluation / background job).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CurationRefreshResult {
    /// The smart collection that was refreshed.
    pub collection_id: u64,
    /// Rule version that was applied.
    pub rule_version: u32,
    /// Number of projects added to the collection by this refresh.
    pub added: u32,
    /// Number of projects removed from the collection by this refresh.
    pub removed: u32,
    /// Number of projects that matched the rules and were already members.
    pub unchanged: u32,
    /// Total number of projects that matched the rules.
    pub total_matched: u32,
    /// Number of projects that were scanned.
    pub scanned: u32,
    /// Unix timestamp (seconds) when the refresh ran.
    pub refreshed_at: u64,
}

// ── Staged pause recovery (issue #903) ───────────────────────────────────────

/// Current state of the staged pause-recovery plan.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PauseRecoveryState {
    /// Whether the contract is currently paused.
    pub is_paused: bool,
    /// The recovery phases that have been resumed (phase codes, ascending).
    pub enabled_phases: Vec<u32>,
    /// The recovery phases that have been completed (and may be rolled back).
    pub completed_phases: Vec<u32>,
    /// The full recovery plan (ordered phase codes), defaulting to the
    /// canonical read → core → reviews → verification → fees → all ladder.
    pub plan: Vec<u32>,
    /// Unix timestamp (seconds) of the last phase change.
    pub last_changed_at: u64,
    /// Admin that performed the last phase change.
    pub last_changed_by: Option<Address>,
}

// ── Admin key rotation schedules (issue #900) ────────────────────────────────

/// Configuration of the automatic admin-key rotation schedule.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdminRotationSchedule {
    /// Whether the schedule is armed.
    pub enabled: bool,
    /// Rotation interval in days (30, 60 or 90).
    pub interval_days: u32,
    /// Unix timestamp (seconds) at which the next rotation becomes due.
    pub next_rotation_at: u64,
    /// Unix timestamp (seconds) of the last executed rotation.
    pub last_rotation_at: Option<u64>,
    /// Addresses eligible to be promoted into the admin set during a rotation.
    pub replacement_pool: Vec<Address>,
    /// Whether an admin has confirmed the pre-flight checklist for the
    /// pending rotation.
    pub preflight_confirmed: bool,
    /// Unix timestamp (seconds) when the pre-flight checklist was confirmed.
    pub preflight_confirmed_at: Option<u64>,
    /// Number of rotations executed so far.
    pub rotation_count: u32,
}

/// One line of the admin-rotation pre-flight checklist.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RotationChecklistItem {
    /// Machine-readable identifier of the check.
    pub code: String,
    /// Human-readable description of the check.
    pub description: String,
    /// Whether the check currently passes.
    pub satisfied: bool,
}

/// Outcome of an executed admin rotation.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdminRotationRecord {
    /// Monotonically-increasing rotation identifier.
    pub rotation_id: u64,
    /// Admins removed by this rotation.
    pub removed_admins: Vec<Address>,
    /// Admins added by this rotation.
    pub added_admins: Vec<Address>,
    /// Unix timestamp (seconds) when the rotation executed.
    pub executed_at: u64,
    /// Address that triggered the execution.
    pub executed_by: Address,
}

/// Notification emitted for every admin affected by a rotation.
///
/// Off-chain operators (and the admin UI) subscribe to these to notify the
/// outgoing and incoming key holders.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdminRotationNotification {
    /// The rotation this notification belongs to.
    pub rotation_id: u64,
    /// The admin affected by the rotation (removed or added).
    pub admin: Address,
    /// Whether the admin was removed (`true`) or added (`false`).
    pub removed: bool,
    /// Unix timestamp (seconds) when the notification was created.
    pub created_at: u64,
}

/// Types of admin actions recorded in the admin action log.
///
/// **Variant-count ceiling:** Soroban encodes `#[contracttype]` enums as
/// `u32` discriminants, but XDR union types have a practical limit of
/// **50 variants** before SDK tooling and contract-size constraints become
/// problematic (same constraint as [`StorageKey`] / [`ExtensionKey`]).
/// This enum currently has **49 variants**; stay under 50. If you need
/// more, introduce an `AdminActionTypeExt` enum (mirroring the
/// `ExtensionKey` pattern) rather than pushing past the ceiling.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AdminActionType {
    AdminAdded,
    AdminRemoved,
    VerificationApproved,
    VerificationRejected,
    VerificationAppealSubmitted,
    VerificationAppealApproved,
    VerificationAppealRejected,
    VerificationRevoked,
    VerificationSuspended,
    VerificationRestored,
    VerificationRiskModelUpdated,
    VerificationRiskOverridden,
    VerificationRenewalApproved,
    VerificationRenewalRejected,
    FeeChanged,
    MinProjectAgeSet,
    ReviewHidden,
    ReviewRestored,
    ReviewDeletedByAdmin,
    ProjectReportsCleared,
    VerificationHistoryCleared,
    RenewalHistoryCleared,
    CollectionCreated,
    CollectionUpdated,
    CollectionDeleted,
    ProjectAddedToCollection,
    ProjectRemovedFromCollection,
    ProjectFeatured,
    ProjectUnfeatured,
    DuplicateDisputeResolved,
    DuplicateDisputeRejected,
    VerificationDurationSet,
    ThresholdChanged,
    FeeRefunded,
    ProjectVersionRestored,
    VerificationAssigned,
    ReservedNameAdded,
    ReservedNameRemoved,
    /// Admin toggled the global pause flag on (`true` was the new value).
    ContractPaused,
    /// Admin toggled the global pause flag off (`false` was the new value).
    ContractResumed,
    /// Admin updated the configurable maximum reviews per project.
    MaxReviewsPerProjectSet,
    /// Admin approved an ownership claim request.
    ClaimRequestApproved,
    /// Admin rejected an ownership claim request.
    ClaimRequestRejected,
    /// Admin accepted a verification assignment.
    VerificationAssignmentAccepted,
    /// Admin declined a verification assignment.
    VerificationAssignmentDeclined,
    /// Verification assignment escalated due to SLA breach.
    VerificationAssignmentEscalated,
    /// Admin expertise was set or updated.
    AdminExpertiseSet,
    /// Verification SLA was configured.
    VerificationSlaSet,
    /// Timelock emergency bypass was proposed or executed.
    EmergencyBypass,
    /// Admin role was assigned or updated.
    AdminRoleSet,
    /// Review flagged for moderator follow-up via batch moderation.
    ReviewFlagged,
    /// Admin audited verification requirements for consistency with tier.
    VerificationRequirementsAudited,
}

/// Current state of a duplicate-project dispute.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DisputeStatus {
    /// Dispute has been submitted and is awaiting admin resolution.
    Pending,
    /// Admin determined the dispute was unfounded. **Terminal state.**
    Rejected,
    /// Admin resolved the dispute (e.g. archived the duplicate or linked
    /// the projects). **Terminal state.**
    Resolved,
}

/// A duplicate-project dispute raised by any user against a project they
/// believe is a duplicate of another.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DuplicateDispute {
    /// Unique monotonically-increasing dispute identifier.
    pub id: u64,
    /// ID of the project alleged to be a duplicate.
    pub project_id: u64,
    /// ID of the project alleged to be the original.
    pub original_project_id: u64,
    /// Address that opened the dispute.
    pub creator: Address,
    /// IPFS CID of the evidence document supplied by the creator.
    pub evidence_cid: String,
    /// Current state of the dispute (see [`DisputeStatus`]).
    pub status: DisputeStatus,
    /// Unix timestamp (seconds) when the dispute was opened.
    pub created_at: u64,
    /// Unix timestamp (seconds) when the dispute was resolved or rejected.
    /// Zero while the dispute is still `Pending`.
    pub resolved_at: u64,
}

/// Action an admin takes when resolving a duplicate dispute.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DisputeResolutionAction {
    /// Dispute is unfounded; no action taken on the projects.
    Reject,
    /// Archive the project with the given ID (typically the alleged duplicate).
    ArchiveProject(u64),
    /// Link the two projects as related rather than archiving either.
    LinkDuplicates,
}

/// A comment/discussion entry on a proposal (#736).
///
/// Comments are attached to proposals and are immutable once voting starts.
/// They provide a transparent discussion thread before governance decisions.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProposalComment {
    /// Unique comment identifier within a proposal's comment list.
    pub comment_id: u64,
    /// ID of the proposal this comment belongs to.
    pub proposal_id: u64,
    /// Admin address that posted the comment.
    pub author: Address,
    /// Comment content (IPFS CID or inline text).
    pub content: String,
    /// Unix timestamp when the comment was created.
    pub created_at: u64,
}

/// Tracks admin activity timestamps for inactive admin detection (#739).
///
/// Stored under `GovKey::AdminActivity(address)`. Updated on every admin
/// action (proposal creation, approval, rejection, etc.).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdminActivityRecord {
    /// Unix timestamp of the last admin action by this address.
    pub last_action_at: u64,
    /// Unix timestamp when the admin was first recorded as inactive (> 90 days).
    pub flagged_inactive_at: Option<u64>,
    /// Whether the admin has been auto-flagged for removal due to > 180 days inactivity.
    pub removal_proposed: bool,
}

/// Emergency admin recovery request (#738).
///
/// Allows recovery of admin access in case of key loss. Requires approval
/// from 2/3 of remaining admins and has a 7-day voting period.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EmergencyRecoveryRequest {
    /// Unique recovery request ID.
    pub request_id: u64,
    /// Address of the admin whose key was lost (the account being recovered).
    pub lost_admin: Address,
    /// New admin address to replace the lost key.
    pub new_admin: Address,
    /// Map of admin addresses that have approved this recovery.
    pub approvals: Map<Address, bool>,
    /// Number of approvals required (2/3 of remaining admins).
    pub required_approvals: u32,
    /// Unix timestamp when the request was created.
    pub created_at: u64,
    /// Unix timestamp when the 7-day voting period ends.
    pub voting_deadline: u64,
    /// Whether the recovery has been executed.
    pub executed: bool,
}

/// A single entry in the admin action log.
///
/// Entries are appended by `AdminActionLog::record_action` after every
/// successful admin operation and are never mutated. Indexed under
/// `ExtensionKey::AdminActionLog` as a `Vec<AdminActionEntry>`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdminActionEntry {
    /// Unique monotonically-increasing log entry identifier.
    pub id: u64,
    /// Admin address that performed the action.
    pub admin: Address,
    /// Type of admin action performed (see [`AdminActionType`]).
    pub action_type: AdminActionType,
    /// ID of the project, review, collection, or other entity affected by
    /// the action. `None` for actions that do not target a specific entity
    /// (e.g. `FeeChanged`, `ThresholdChanged`).
    pub target_id: Option<u64>,
    /// Address of the entity affected by the action (e.g. the new admin
    /// address for `AdminAdded`). `None` when not applicable.
    pub target_address: Option<Address>,
    /// Unix timestamp (seconds) when the action was recorded.
    pub timestamp: u64,
    /// Optional IPFS CID of a rationale or evidence document supplied at
    /// the time of the action (e.g. revocation reason, moderation note).
    pub reason_cid: Option<String>,
}

// ── Admin Timelock ───────────────────────────────────────────────────────────

/// A scheduled action in the admin timelock.
///
/// Created by `schedule_*` functions and executed by `execute_timelock_action`
/// after `execution_timestamp` has passed. The delay must be within
/// `[TIMELOCK_MIN_DELAY, TIMELOCK_MAX_DELAY]`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TimelockAction {
    /// Unique monotonically-increasing timelock action identifier.
    pub id: u64,
    /// Admin address that scheduled the action.
    pub admin: Address,
    /// Type of action to be executed (see [`AdminActionType`]).
    pub action_type: AdminActionType,
    /// Unix timestamp (seconds) on or after which the action may be executed.
    pub execution_timestamp: u64,
    /// Whether the action has already been executed. Once `true`, the action
    /// cannot be executed again.
    pub executed: bool,
    /// Whether the action was cancelled before execution. Once `true`, the
    /// action cannot be executed or cancelled again.
    pub cancelled: bool,
    /// Unix timestamp (seconds) when the action was scheduled.
    pub created_at: u64,
}

/// Parameters for a scheduled fee change via timelock.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TimelockFeeParams {
    /// New token address (see `FeeConfig::token`).
    pub token: Option<Address>,
    /// New verification fee amount.
    pub verification_fee: u128,
    /// New registration fee amount.
    pub registration_fee: u128,
    /// New treasury address to receive fees.
    pub treasury: Address,
}

/// Parameters for a scheduled admin addition via timelock.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TimelockAdminAddParams {
    /// Address to be granted admin privileges.
    pub new_admin: Address,
}

/// Parameters for a scheduled admin removal via timelock.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TimelockAdminRemoveParams {
    /// Admin address to be removed.
    pub admin_to_remove: Address,
}

/// Lifecycle status of a multi-sig admin proposal.
///
/// ```text
/// Pending ──(threshold met)──► Approved ──execute──► Executed  (terminal)
///         └──(any admin rejects)──────────────────► Rejected   (terminal)
/// ```
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProposalStatus {
    /// Created and collecting approvals. Transitions to `Approved` once
    /// the required threshold is reached, or `Rejected` if cancelled.
    Pending,
    /// Approval threshold has been met; the proposal may now be executed.
    Approved,
    /// Proposal has been executed. **Terminal state.**
    Executed,
    /// Proposal was rejected before reaching the threshold. **Terminal state.**
    Rejected,
}

/// The operation encoded inside an `AdminProposal`.
///
/// The variant name and contained values are hashed at creation time
/// (`payload_hash`) and re-verified at execution time to prevent
/// payload-substitution attacks.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProposalPayload {
    /// Grant admin privileges to the enclosed address.
    AddAdmin(Address),
    /// Revoke admin privileges from the enclosed address.
    RemoveAdmin(Address),
    /// Update fee configuration: `(token, verification_fee, registration_fee, treasury)`.
    SetFee(Option<Address>, u128, u128, Address),
    /// Change the admin approval threshold to the enclosed value.
    SetThreshold(u32),
    /// Approve the verification request with the enclosed `request_id`.
    ApproveVerification(u64),
    /// Reject the verification request with the enclosed `request_id`.
    RejectVerification(u64),
    /// Revoke the verification for the project with the enclosed `project_id`,
    /// with the enclosed reason string.
    RevokeVerification(u64, String),
    RestoreProjectVersion(u64, u32),
}

/// An admin proposal in the multi-sig workflow.
///
/// Proposals are created by any admin and collect approvals from other admins
/// until the configured threshold is met, at which point any admin may execute
/// the proposal. The `payload_hash` is a SHA-256 digest of the XDR-serialised
/// `payload` and is re-verified at execution time to prevent tampering.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdminProposal {
    /// Unique monotonically-increasing proposal identifier.
    pub id: u64,
    /// Admin address that created the proposal.
    pub proposer: Address,
    /// High-level category of the proposed action (for logging and filtering).
    pub action_type: AdminActionType,
    /// SHA-256 digest of the XDR-encoded `payload`. Verified at execution
    /// time — a mismatch returns `PayloadHashMismatch`.
    pub payload_hash: soroban_sdk::BytesN<32>,
    /// Full operation parameters. Must hash to `payload_hash`.
    pub payload: ProposalPayload,
    /// Map of `admin_address → true` for each admin that has approved this
    /// proposal. An admin can only appear once; re-approving is rejected.
    pub approvals: Map<Address, bool>,
    /// Current lifecycle status of the proposal (see [`ProposalStatus`]).
    pub status: ProposalStatus,
    /// Unix timestamp (seconds) when the proposal was created.
    pub created_at: u64,
    /// Optional expiry timestamp (Unix seconds). When non-zero, `execute_proposal`
    /// will reject the proposal if the current ledger time is at or past this value.
    /// Zero means no expiry (legacy / always executable once approved).
    pub expires_at: u64,
}

/// Tombstone stored when a review is deleted so indexers can distinguish
/// deleted reviews from reviews that never existed.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReviewTombstone {
    /// ID of the project the deleted review belonged to.
    pub project_id: u64,
    /// Address of the reviewer who submitted (and deleted) the review.
    pub reviewer: Address,
    /// Unix timestamp (seconds) when the review was deleted.
    pub deleted_at: u64,
}

/// Compact on-chain record created when a review is archived by `archive_old_reviews`.
///
/// The full `Review` is removed from primary persistent storage (freeing storage
/// rent) and replaced by this lighter record stored at a shorter TTL. Off-chain
/// consumers that observe the `ReviewArchivedEvent` should persist the full
/// review payload to permanent storage (e.g., Arweave/IPFS) before the on-chain
/// archived record expires.
///
/// `get_archived_review` returns this type so callers can still query basic
/// review metadata and the Arweave/IPFS reference after archival.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ArchivedReview {
    /// ID of the project the review belonged to.
    pub project_id: u64,
    /// Address of the reviewer.
    pub reviewer: Address,
    /// Rating at the time of archival (1–5).
    pub rating: u32,
    /// Canonical content CID pointing to off-chain review content.
    /// `None` when the original review had no off-chain content.
    pub content_cid: Option<String>,
    /// Unix timestamp (seconds) when the original review was submitted.
    pub created_at: u64,
    /// Unix timestamp (seconds) when the review was last updated before archival.
    pub updated_at: u64,
    /// Unix timestamp (seconds) when this review was archived.
    pub archived_at: u64,
    /// Optional Arweave transaction ID set by an off-chain job after the full
    /// review payload has been written to permanent storage. `None` until an
    /// off-chain indexer calls `set_archived_review_arweave_tx`.
    pub arweave_tx_id: Option<String>,
}

/// Optional anti-sybil review eligibility constraints.
///
/// When all constraints are zero/false (default), any address may review
/// any project without restriction — preserving full backward compatibility.
///
/// Admins may relax or tighten these knobs via `set_review_eligibility_config`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReviewEligibilityConfig {
    /// Minimum seconds that must have elapsed since the reviewer's first
    /// interaction with the contract (e.g. first review, project registration,
    /// endorsement, follow, or bookmark). Zero = no age check.
    pub min_reviewer_age_seconds: u64,
    /// If true, the reviewer must have previously endorsed the project
    /// (`EndorsementRegistry::has_endorsed`) before submitting a review.
    pub require_endorsement: bool,
    /// Fee amount (in the configured fee token) required to submit a review.
    /// Zero = no fee required. When non-zero, the caller must have paid this
    /// amount to the treasury before submitting the review.
    pub review_fee: u128,
}

/// Sort order retained for `list_reviews_sorted` ABI compatibility.
/// Sorting is performed client-side.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReviewSortMode {
    /// Newest reviews first (highest created_at).
    Newest,
    /// Oldest reviews first (lowest created_at).
    Oldest,
    /// Highest rating first.
    RatingHigh,
    /// Lowest rating first.
    RatingLow,
}

/// Sort order for `list_projects_sorted`. Sorting is performed on-chain in-memory.
/// To prevent unbounded loops, this fetches up to a maximum limit.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProjectSortMode {
    /// Newest projects first (highest created_at).
    Newest,
    /// Oldest projects first (lowest created_at).
    Oldest,
    /// Highest rated first.
    HighestRated,
    /// Most reviewed first.
    MostReviewed,
}

/// Project changelog entry for publishing update notes or release history.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChangelogEntry {
    /// Unique identifier for the changelog entry
    pub id: u64,
    /// Project ID this changelog belongs to
    pub project_id: u64,
    /// IPFS CID containing the changelog content
    pub cid: String,
    /// Timestamp when the changelog was added
    pub created_at: u64,
    /// Optional description/title for the changelog entry
    pub description: Option<String>,
    /// Optional semantic version string for this release (e.g. "1.2.3").
    /// Allows indexers to correlate changelog entries with project releases.
    pub version: Option<String>,
    /// Optional IPFS CID pointing to a structured release-notes document.
    /// Complements `cid` when separate machine-readable release metadata is needed.
    pub changelog_cid: Option<String>,
    /// Approval state. Only `Published` entries appear in the public
    /// changelog (#930).
    pub status: ChangelogStatus,
    /// Admin that approved the entry, if it went through approval.
    pub approved_by: Option<Address>,
    /// When the entry was published, if it has been.
    pub published_at: Option<u64>,
}

/// Approval state of a changelog entry (#930).
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChangelogStatus {
    /// Submitted by the owner, awaiting admin approval.
    Draft,
    /// Approved by an admin, waiting to be published.
    Approved,
    /// Visible in the public changelog.
    Published,
}

/// Outcome of a bulk changelog approval operation (#930).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChangelogBatchResult {
    pub succeeded: Vec<u64>,
    /// IDs skipped because they do not exist or are in the wrong status.
    pub failed: Vec<u64>,
}

/// Changelog sort order for paginated reads
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChangelogSortMode {
    /// Newest changelog entries first (highest created_at)
    Newest,
    /// Oldest changelog entries first (lowest created_at)
    Oldest,
}

// ── Contract configuration view (returned by `get_config`) ──────────────────

/// User-facing limits surfaced through `get_config`. Only the most relevant
/// limits for frontend validation are exposed — internal string-length
/// bounds (e.g. `MAX_WEBSITE_LEN`) are intentionally omitted to keep the
/// response shape stable.
///
/// **Stability:** Adding fields here is backwards-compatible. Removing or
/// renaming a field is a breaking change and requires a `CONTRACT_VERSION`
/// bump in `constants.rs`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContractLimits {
    /// Maximum items per paginated list call (`MAX_PAGE_LIMIT`).
    pub max_page_limit: u32,
    /// Maximum projects a single owner may register (`MAX_PROJECTS_PER_USER`).
    pub max_projects_per_user: u32,
    /// Maximum reviewers indexed per project (`MAX_REVIEWS_PER_PROJECT`).
    pub max_reviews_per_project: u32,
    /// Maximum project name length in bytes (`MAX_NAME_LEN`).
    pub max_name_len: u32,
    /// Maximum project description length in bytes (`MAX_DESCRIPTION_LEN`).
    pub max_description_len: u32,
    /// Verification validity period in seconds (`VERIFICATION_VALIDITY_PERIOD`).
    pub verification_validity_period: u64,
    /// Maximum number of projects that can be featured simultaneously
    /// (`MAX_FEATURED_PROJECTS`). When this limit is reached, the oldest
    /// featured project is evicted (FIFO) to make room for the new one.
    pub max_featured_projects: u32,
    /// Maximum evidence links attachable to a single review (`MAX_EVIDENCE_LINKS_PER_REVIEW`).
    pub max_evidence_links_per_review: u32,
}

/// Aggregated, read-only contract configuration snapshot. Frontends and
/// indexers call `get_config` to read this in one round-trip instead of
/// walking the individual getters (`get_fee_config`, `get_admin_count`,
/// …).
///
/// **Stability:** The shape of this struct is part of the public contract
/// interface. New fields may be appended at the end; never reorder,
/// rename, or remove existing fields without bumping `CONTRACT_VERSION`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContractConfigView {
    /// Semantic version of the contract (`CONTRACT_VERSION`).
    pub version: String,
    /// Number of admin addresses currently registered.
    pub admin_count: u32,
    /// Approval threshold for multi-admin proposal workflows
    /// (`get_admin_approval_threshold`).
    pub admin_approval_threshold: u32,
    /// Global pause flag. Read by frontends to disable mutating UX. Set
    /// by admins via `set_pause`.
    pub paused: bool,
    /// Treasury address that receives fees. `None` until `set_fee` is
    /// called for the first time.
    pub treasury: Option<Address>,
    /// Current fee configuration (token + verification + registration fee).
    pub fees: FeeConfig,
    /// User-facing limits (see `ContractLimits` doc for stability rules).
    pub limits: ContractLimits,
}

// ── Batch TTL extension result (#666) ─────────────────────────────────────────

/// Result returned by batch TTL extension calls.
///
/// The batch is **fail-fast**: the operation stops at the first hard error
/// (e.g. storage failure). Missing projects/reviews are *not* hard errors —
/// they are recorded in `skipped_ids` and processing continues (continue
/// semantics). Only `refreshed` + `skipped` + any partial completion is
/// surfaced here so callers can detect partial-failure states.
///
/// ## Partial-failure states
///
/// | `refreshed` | `skipped_ids.len()` | Meaning |
/// |-------------|---------------------|---------|
/// | N | 0 | Full success, all N items extended |
/// | N | M | Partial: N extended, M not found/skipped |
/// | 0 | M | All items were missing |
///
/// The batch makes a best-effort pass and is **not** transactional: if the
/// call panics mid-way (contract budget exhausted, etc.) some TTLs may have
/// been extended already. Callers that require all-or-nothing semantics should
/// validate all IDs before calling, or check `refreshed == ids.len()`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BatchTtlResult {
    /// Number of items whose TTL was successfully extended.
    pub refreshed: u32,
    /// IDs that were skipped because the item does not exist in storage.
    /// For project batches these are project IDs; for review batches these
    /// are encoded as `project_id * 1_000_000_007 ^ reviewer_index` — use
    /// `skipped_project_ids` / `skipped_reviewer_indices` instead for reviews.
    pub skipped_ids: Vec<u64>,
}

// ── Notification preference types (#811) ──────────────────────────────────────

/// How frequently the user wants to receive digest notifications.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DigestFrequency {
    /// No digest — immediate event-based notifications only.
    None,
    /// Receive a daily digest of queued project updates.
    Daily,
    /// Receive a weekly digest of queued project updates.
    Weekly,
}

/// The kind of project update that can trigger a notification.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NotificationKind {
    /// The project's metadata was updated by its owner.
    ProjectUpdate,
    /// The project's verification was approved by an admin.
    VerificationApproved,
    /// The project's verification was rejected by an admin.
    VerificationRejected,
    /// The project's verification was revoked by an admin.
    VerificationRevoked,
    /// Verification is within the renewal reminder window.
    VerificationExpiringSoon,
    /// The project was archived.
    ProjectArchived,
    /// The project was reactivated from an archived state.
    ProjectReactivated,
}

/// Delivery state recorded for an expiry reminder attempt.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NotificationDeliveryStatus {
    Pending,
    Delivered,
    Failed,
}

/// Tracks expiry reminder delivery, resend timing, and owner response.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerificationExpiryNotification {
    pub project_id: u64,
    pub request_id: u64,
    pub owner: Address,
    pub expires_at: u64,
    pub renewal_instructions: String,
    pub first_sent_at: u64,
    pub last_sent_at: u64,
    pub resend_count: u32,
    pub delivery_status: NotificationDeliveryStatus,
    pub owner_responded: bool,
}

/// Scheduled verification revocation with advance notice.
/// Allows admins to schedule a verification revocation to take effect at a future time.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerificationRevocationSchedule {
    /// Project ID whose verification is scheduled for revocation.
    pub project_id: u64,
    /// ID of the verification request being revoked.
    pub request_id: u64,
    /// Admin who scheduled the revocation.
    pub scheduled_by: Address,
    /// Unix timestamp when the revocation should take effect.
    pub revoke_at: u64,
    /// Unix timestamp when the revocation was scheduled.
    pub scheduled_at: u64,
    /// Admin-supplied reason for the revocation.
    pub reason: String,
    /// Whether the scheduled revocation has been executed.
    pub executed: bool,
    /// Timestamp when the revocation was executed (0 if not yet executed).
    pub executed_at: u64,
    /// Whether the scheduled revocation was cancelled.
    pub cancelled: bool,
    /// Timestamp when the revocation was cancelled (0 if not cancelled).
    pub cancelled_at: u64,
    /// Admin who cancelled the scheduled revocation (None if not cancelled).
    pub cancelled_by: Option<Address>,
    /// Flags for which reminder notifications have been sent.
    /// Bit 0: 7-day reminder sent
    /// Bit 1: 24-hour reminder sent
    /// Bit 2: final reminder sent at schedule time
    pub reminder_flags: u8,
}

/// Global notification preferences for a user.
///
/// Controls which project-update events are forwarded to the user
/// across all projects they follow, and whether digests are enabled.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UserNotificationPrefs {
    /// Digest frequency preference.
    pub digest_frequency: DigestFrequency,
    /// When `true` the user wants notifications for every `NotificationKind`
    /// on every followed project (overrides `kinds`).
    pub notify_on_all: bool,
    /// When `true` the user has globally opted out and receives no notifications.
    pub opted_out: bool,
    /// Specific notification kinds the user wants when `notify_on_all` is false.
    pub kinds: Vec<NotificationKind>,
}

/// Per-project notification override for a specific user.
///
/// When present, overrides the user's global `UserNotificationPrefs`
/// for the given project.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectNotificationOverride {
    /// When `true`, no notifications for this project regardless of global prefs.
    pub opted_out: bool,
    /// `Some(kinds)` overrides the user's global `kinds` list for this project.
    /// `None` means fall back to global preferences.
    pub kinds: Option<Vec<NotificationKind>>,
}

// ── Review content integrity types (#809) ────────────────────────────────────

/// Result of a review integrity verification check.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ReviewIntegrityStatus {
    /// The review's current content matches the stored integrity seal.
    Valid,
    /// The review's current content does NOT match the stored seal.
    /// The on-chain data may have been tampered with or the seal is stale.
    Tampered,
    /// No integrity seal exists for this review (e.g. submitted before
    /// integrity sealing was enabled). The review is unverifiable.
    Unverifiable,
}

/// Stored integrity record for a single review.
///
/// Written at create / update time and read back by `verify_review_integrity`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReviewIntegrityRecord {
    /// SHA-256 seal over the canonical review payload at the time of last write.
    /// 32-byte SHA-256 digest stored as raw bytes.
    pub integrity_hash: soroban_sdk::Bytes,
    /// Ledger timestamp (seconds) when the seal was last written.
    pub sealed_at: u64,
    /// The content CID that was included in the sealed payload, if any.
    /// `None` means the review had no off-chain content when sealed.
    pub sealed_content_cid: Option<String>,
    /// The rating that was included in the sealed payload.
    pub sealed_rating: u32,
}

// ── Featured algorithm and A/B testing types (#816) ──────────────────────────

/// Algorithm type selection for generating or querying featured projects.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FeaturedAlgorithmType {
    /// Balanced algorithm weighing rating, recency, activity, and verification.
    Quality,
    /// Fast-paced algorithm emphasizing velocity, recent activity, and shorter recency window.
    Trending,
    /// Algorithm prioritizing high Bayesian rating with moderate activity.
    HighRating,
    /// User-defined or custom configured weights.
    Custom,
}

/// Scoring weights and parameters for project ranking algorithms.
/// All weight values are in basis points (10_000 = 100.00%).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AlgorithmWeights {
    /// Basis points allocated to the rating score (0..=10_000).
    pub rating_weight: u32,
    /// Basis points allocated to the recency score (0..=10_000).
    pub recency_weight: u32,
    /// Basis points allocated to the user activity score (0..=10_000).
    pub activity_weight: u32,
    /// Bonus basis points awarded to verified projects.
    pub verification_bonus: u32,
    /// Recency window in seconds; projects older than this window receive 0 recency score.
    pub recency_window_secs: u64,
}

/// Configuration for an active A/B test between two ranking algorithms.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ABTestConfig {
    /// Whether the A/B test is currently active.
    pub enabled: bool,
    /// Percentage of traffic directed to Variant B (0..=100). The remainder goes to Variant A.
    pub split_percentage: u32,
    /// Weight configuration for Variant A (control).
    pub variant_a: AlgorithmWeights,
    /// Weight configuration for Variant B (treatment).
    pub variant_b: AlgorithmWeights,
    /// Descriptive name or hypothesis for the experiment.
    pub description: String,
}

/// Distinguishes the two variants in an A/B test experiment.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ABTestVariant {
    VariantA,
    VariantB,
}

/// A project paired with its detailed algorithmic score breakdown.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScoredProject {
    /// ID of the evaluated project.
    pub project_id: u64,
    /// Composite score (scaled basis points + bonus).
    pub total_score: u64,
    /// Normalized rating score (0..=10_000).
    pub rating_score: u32,
    /// Normalized recency score (0..=10_000).
    pub recency_score: u32,
    /// Normalized user engagement activity score (0..=10_000).
    pub activity_score: u32,
}

/// Response from an A/B test project query containing the assigned variant and ranked projects.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ABTestResult {
    /// The variant bucket assigned to the caller or session.
    pub variant: ABTestVariant,
    /// Ranked list of projects produced by the assigned variant's algorithm.
    pub projects: Vec<Project>,
}

// =========================================================================
// Trust and Safety Features (#788, #789, #790, #791)
// =========================================================================

/// Fraud tracking record for a project (#788)
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FraudRecord {
    pub is_flagged: bool,
    pub flag_reason: Option<String>,
    pub rejection_count: u32,
    pub reversal_count: u32,
}

/// Approved license configuration for a project category (#789)
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CategoryLicenseConfig {
    pub approved_licenses: Vec<String>,
    pub exceptions_allowed: bool,
}

/// Reviewer identity verification status (#790)
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReviewerIdentity {
    pub is_verified: bool,
    pub email_verified: bool,
    pub social_proof_verified: bool,
    pub verification_method: Option<String>,
}

/// Reviewer rewards and points (#791)
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReviewerPoints {
    pub total_points: u64,
    pub quality_reviews_count: u32,
    pub badges: Vec<String>,
}
// ── Verification Assignment & Routing Types ─────────────────────────────────

/// Lifecycle status of an admin verification assignment.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VerificationAssignmentStatus {
    /// Assignment created and awaiting admin acceptance.
    Assigned = 0,
    /// Admin accepted the assignment to review.
    Accepted = 1,
    /// Admin declined the assignment.
    Declined = 2,
    /// Assignment exceeded SLA without completion and was escalated.
    Escalated = 3,
    /// Verification has been approved or rejected (completed).
    Completed = 4,
}

/// A persistent record tracking a verification assignment to a specialized admin.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerificationAssignment {
    /// Unique monotonically-increasing assignment ID.
    pub assignment_id: u64,
    /// ID of the project being verified.
    pub project_id: u64,
    /// ID of the underlying verification request.
    pub request_id: u64,
    /// Admin who made or routed the assignment.
    pub assigner: Address,
    /// Admin assigned to review the request.
    pub assignee: Address,
    /// Specialized expertise area required for this assignment (if specified).
    pub expertise: Option<String>,
    /// Current lifecycle status of the assignment.
    pub status: VerificationAssignmentStatus,
    /// Unix timestamp when the assignment was made.
    pub assigned_at: u64,
    /// Unix timestamp when the assignee accepted or declined (if responded).
    pub responded_at: Option<u64>,
    /// Unix timestamp representing the SLA deadline for review completion.
    pub sla_deadline: u64,
    /// Reason provided by admin if the assignment was declined.
    pub decline_reason: Option<String>,
    /// Reason provided when the assignment was escalated.
    pub escalation_reason: Option<String>,
}

/// Summary of an admin's current assignment workload.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdminWorkload {
    pub admin: Address,
    pub active_assignments: u32,
    pub total_assigned: u32,
    pub total_completed: u32,
    pub total_declined: u32,
    pub total_escalated: u32,
}

// ── Verification Performance Metrics (#perf) ──────────────────────────────────

/// Global aggregate snapshot of verification-system performance for one
/// calendar month.
///
/// Stored under `PerformanceKey::GlobalPerformance(month_num)` where
/// `month_num` is the compact `YYYYMM` integer (e.g. `202609`).
///
/// ## Histogram buckets (approval-time distribution)
///
/// ```text
/// hist_b0  0 – 3 600 s    (< 1 hour)
/// hist_b1  3 600 – 21 600 s    (1 – 6 hours)
/// hist_b2  21 600 – 86 400 s   (6 hours – 1 day)
/// hist_b3  86 400 – 259 200 s  (1 – 3 days)
/// hist_b4  259 200 – 604 800 s (3 – 7 days)
/// hist_b5  604 800 – 2 592 000 s (7 – 30 days)
/// hist_b6  >= 2 592 000 s  (30+ days)
/// ```
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerificationPerformanceSnapshot {
    /// Human-readable month label, e.g. `"2026-09"`.
    pub month_key: String,
    /// Total verification requests received in this month.
    pub total_requests: u32,
    /// Total requests approved (including via appeal reversal).
    pub total_approved: u32,
    /// Total requests rejected.
    pub total_rejected: u32,
    /// Total appeals filed.
    pub total_appeals: u32,
    /// Total reversals — appeals that overturned a rejection.
    pub total_reversed: u32,
    /// Cumulative approval time in seconds (for average computation).
    pub approval_time_sum_secs: u64,
    /// Number of approvals counted in `approval_time_sum_secs`.
    pub approval_time_count: u32,
    /// Approval-time histogram bucket 0: elapsed < 1 hour.
    pub hist_b0: u32,
    /// Approval-time histogram bucket 1: 1 h – 6 h.
    pub hist_b1: u32,
    /// Approval-time histogram bucket 2: 6 h – 1 day.
    pub hist_b2: u32,
    /// Approval-time histogram bucket 3: 1 day – 3 days.
    pub hist_b3: u32,
    /// Approval-time histogram bucket 4: 3 days – 7 days.
    pub hist_b4: u32,
    /// Approval-time histogram bucket 5: 7 days – 30 days.
    pub hist_b5: u32,
    /// Approval-time histogram bucket 6: >= 30 days.
    pub hist_b6: u32,
    /// Estimated 50th-percentile approval time in seconds (bucket-midpoint method).
    pub p50_approval_time_secs: u64,
    /// Estimated 90th-percentile approval time in seconds (bucket-midpoint method).
    pub p90_approval_time_secs: u64,
    /// Ledger timestamp of the most recent update to this snapshot.
    pub last_updated_at: u64,
}

/// Per-admin performance summary for a single calendar month.
///
/// Stored under `PerformanceKey::AdminPerformance(admin, month_num)`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdminVerificationPerformance {
    /// Admin address these metrics belong to.
    pub admin: Address,
    /// Human-readable month label, e.g. `"2026-09"`.
    pub month_key: String,
    /// Number of verifications this admin approved.
    pub approvals: u32,
    /// Number of verifications this admin rejected.
    pub rejections: u32,
    /// Number of appeals filed against this admin's rejections.
    pub appeals_against: u32,
    /// Number of this admin's rejections that were overturned on appeal.
    pub reversals: u32,
    /// Cumulative approval time in seconds for this admin's approvals.
    pub approval_time_sum_secs: u64,
    /// Number of approvals counted in `approval_time_sum_secs`.
    pub approval_time_count: u32,
    /// Ledger timestamp of this admin's most recent action this month.
    pub last_action_at: u64,
}

/// One data point in the monthly performance trend series.
///
/// Rates use basis points: `10_000 bps == 100%`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerificationTrendPoint {
    /// Human-readable month label, e.g. `"2026-09"`.
    pub month_key: String,
    /// Total verification requests received that month.
    pub total_requests: u32,
    /// Total approved verifications.
    pub total_approved: u32,
    /// Total rejected verifications.
    pub total_rejected: u32,
    /// Appeal rate in basis points: `appeals / requests * 10_000`.
    pub appeal_rate_bps: u32,
    /// Reversal rate in basis points: `reversals / appeals * 10_000`.
    pub reversal_rate_bps: u32,
    /// Average approval time in seconds for this month.
    pub avg_approval_time_secs: u64,
}

/// Complete monthly verification-performance report.
///
/// Returned by `get_monthly_verification_report`. Combines the global
/// aggregate, all per-admin summaries, and the full trend series.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerificationPerformanceReport {
    /// Human-readable month label for the primary month being reported.
    pub month_key: String,
    /// Global aggregate metrics for the reported month.
    pub global: VerificationPerformanceSnapshot,
    /// Per-admin summaries for every admin active in the reported month.
    pub admin_summaries: Vec<AdminVerificationPerformance>,
    /// Month-by-month trend data (up to the last 24 months, oldest first).
    pub trend: Vec<VerificationTrendPoint>,
}


// ═══════════════════════════════════════════════════════════════════════════
// Issue #757 — Security contact email verification (challenge-response)
// ═══════════════════════════════════════════════════════════════════════════

/// Full verification record for a security contact challenge-response flow.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SecurityContactVerificationRecord {
    /// Project this record belongs to.
    pub project_id: u64,
    /// The security contact string at the time the challenge was issued.
    pub contact: String,
    /// One-time token the contact must confirm.
    pub token: String,
    /// Ledger timestamp when the token was generated.
    pub token_issued_at: u64,
    /// Ledger timestamp after which the pending token is expired.
    pub token_expires_at: u64,
    /// Whether the contact has been successfully verified.
    pub verified: bool,
    /// Ledger timestamp of the successful confirmation (0 if unverified).
    pub verified_at: u64,
    /// Ledger timestamp after which annual re-verification is required (0 if unverified).
    pub verification_expires_at: u64,
}

/// Read-only view returned by `get_security_contact_verification_status`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SecurityContactVerificationStatus {
    pub project_id: u64,
    /// Current security contact string, if set.
    pub contact: Option<String>,
    /// Whether verification is current (verified and not expired).
    pub verified: bool,
    /// Timestamp of most recent successful verification (0 if never verified).
    pub verified_at: u64,
    /// Timestamp when annual re-verification is due (0 if unverified).
    pub verification_expires_at: u64,
    /// Whether annual re-verification is now required (verified but expired).
    pub re_verification_required: bool,
    /// Whether a challenge token has been issued and is still pending confirmation.
    pub challenge_pending: bool,
}

// ═══════════════════════════════════════════════════════════════════════════
// Issue #756 — Project health score
// ═══════════════════════════════════════════════════════════════════════════

/// Configuration for the health score weights (must sum to 100).
///
/// The four components are: rating, activity, verification, and engagement.
/// All four weights must sum to exactly 100.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HealthScoreConfig {
    /// Points allocated to the rating component (0–100).
    pub rating_weight: u32,
    /// Points allocated to the activity (recency) component (0–100).
    pub activity_weight: u32,
    /// Points allocated to the verification status component (0–100).
    pub verification_weight: u32,
    /// Points allocated to the community-engagement component (0–100).
    /// Engagement is measured by endorsements + bookmarks above the project.
    pub engagement_weight: u32,
    /// Minimum interval (seconds) between automatic recomputations.
    pub update_frequency_secs: u64,
}

/// Breakdown of score contributions from each component.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HealthScoreBreakdown {
    /// Points contributed by the rating component.
    pub rating_score: u32,
    /// Points contributed by the activity/recency component.
    pub activity_score: u32,
    /// Points contributed by the verification status component.
    pub verification_score: u32,
    /// Points contributed by the community-engagement component.
    pub engagement_score: u32,
    /// Number of reviews at time of computation.
    pub review_count: u32,
    /// Bayesian average rating × 100 at time of computation.
    pub average_rating: u32,
    /// Timestamp of the project's most recent update.
    pub last_updated_at: u64,
    /// Verification status at time of computation.
    pub verification_status: VerificationStatus,
    /// Number of endorsements at time of computation.
    pub endorsement_count: u32,
}

/// A historical snapshot of a project's health score.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HealthScoreSnapshot {
    /// Score at time of snapshot (0–100).
    pub score: u32,
    /// Ledger timestamp when the snapshot was taken.
    pub computed_at: u64,
    /// Component breakdown at time of snapshot.
    pub breakdown: HealthScoreBreakdown,
}

/// The current health score for a project plus the latest breakdown.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectHealthScore {
    pub project_id: u64,
    /// Composite score 0–100.
    pub score: u32,
    /// Ledger timestamp of the most recent computation.
    pub computed_at: u64,
    /// Breakdown of how the score was arrived at.
    pub breakdown: HealthScoreBreakdown,
}

// ═══════════════════════════════════════════════════════════════════════════
// Issue #759 — Project activity feed / timeline
// ═══════════════════════════════════════════════════════════════════════════

/// Discriminant for the kind of activity recorded in the feed.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ActivityKind {
    /// A new review was submitted.
    ReviewSubmitted,
    /// An existing review was updated.
    ReviewUpdated,
    /// A review was deleted.
    ReviewDeleted,
    /// Project metadata was updated.
    ProjectUpdated,
    /// Verification was requested.
    VerificationRequested,
    /// Verification was approved.
    VerificationApproved,
    /// Verification was rejected.
    VerificationRejected,
    /// Verification was revoked.
    VerificationRevoked,
    /// Project ownership was transferred.
    OwnershipTransferred,
    /// Project was archived.
    ProjectArchived,
    /// Project was reactivated.
    ProjectReactivated,
    /// A project link was added.
    ProjectLinked,
    /// Security contact was updated.
    SecurityContactUpdated,
    /// Metadata enrichment suggestion was approved.
    EnrichmentApproved,
}

/// A single entry in a project's activity feed.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ActivityEntry {
    /// ID of the project this activity belongs to.
    pub project_id: u64,
    /// Address that performed the action.
    pub actor: Address,
    /// Type of activity.
    pub kind: ActivityKind,
    /// Optional detail string (e.g. reviewer address, new owner, etc.).
    pub detail: Option<String>,
    /// Ledger timestamp when the activity occurred.
    pub timestamp: u64,
}

// ═══════════════════════════════════════════════════════════════════════════
// Issue #760 — Automatic metadata enrichment
// ═══════════════════════════════════════════════════════════════════════════

/// Status of an enrichment suggestion.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EnrichmentSuggestionStatus {
    /// Awaiting owner review.
    Pending,
    /// Approved and applied by the owner.
    Approved,
    /// Rejected by the owner.
    Rejected,
}

/// Fields that may be populated by the enrichment suggestion.
/// Each `Option` field is `None` if not suggested by the source.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MetadataEnrichmentFields {
    /// Suggested tags (from GitHub topics, NPM keywords, etc.).
    pub tags: Option<Vec<String>>,
    /// Suggested social links map (platform → URL).
    pub social_links: Option<Map<String, String>>,
    /// Suggested repository URL.
    pub repository_url: Option<String>,
    /// Suggested website URL.
    pub website: Option<String>,
    /// Suggested description.
    pub description: Option<String>,
}

/// A pending or resolved enrichment suggestion for a project.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EnrichmentSuggestion {
    /// Unique monotonically-increasing suggestion ID.
    pub id: u64,
    /// Project this suggestion applies to.
    pub project_id: u64,
    /// Data source label (e.g. `"github"`, `"npm"`, `"crates_io"`).
    pub source: String,
    /// Suggested metadata fields.
    pub fields: MetadataEnrichmentFields,
    /// Current status.
    pub status: EnrichmentSuggestionStatus,
    /// Admin/relayer that submitted the suggestion.
    pub submitted_by: Address,
    /// Ledger timestamp of submission.
    pub submitted_at: u64,
    /// Ledger timestamp when the suggestion was reviewed (0 if still pending).
    pub reviewed_at: u64,
}

// ── Governance Parameter Ranges (#740) ─────────────────────────────────────

/// A governance parameter whose accepted values are bounded by a
/// configurable `[min, max]` range (issue #740).
///
/// Every setter for these parameters validates the new value against the
/// range stored in `GovernanceRanges` before writing it, so a parameter can
/// never be pushed into a state the contract cannot operate in (e.g. a
/// threshold above the admin count, or a fee large enough to lock every
/// user out of registering).
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GovernanceParam {
    /// Number of admin approvals required to execute a proposal.
    ApprovalThreshold,
    /// Verification fee, in token base units.
    VerificationFee,
    /// Project registration fee, in token base units.
    RegistrationFee,
    /// Review submission fee, in token base units.
    ReviewFee,
    /// How long an approved verification stays valid, in seconds.
    VerificationDuration,
    /// Maximum number of reviews allowed per project.
    MaxReviewsPerProject,
}

/// Inclusive `[min, max]` bounds for a [`GovernanceParam`].
///
/// Both bounds are inclusive and are expressed in the parameter's natural
/// unit (raw token base units for fees, seconds for durations, counts for
/// thresholds and limits).
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ParamRange {
    /// Smallest accepted value (inclusive).
    pub min: u64,
    /// Largest accepted value (inclusive).
    pub max: u64,
}

impl ParamRange {
    /// Returns `true` when `value` lies inside the range.
    ///
    /// Fee parameters are `u128` on the wire; a value above `u64::MAX` can
    /// never fit a `u64` bound and is therefore always out of range.
    pub fn contains(&self, value: u128) -> bool {
        if value > u64::MAX as u128 {
            return false;
        }
        let v = value as u64;
        v >= self.min && v <= self.max
    }
}

// ── Verification SLA Tracking (#741) ───────────────────────────────────────

/// Where a pending verification request stands relative to its SLA deadline
/// (issue #741).
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SlaStatus {
    /// No pending verification request exists for the project, so there is
    /// nothing to track.
    Untracked = 0,
    /// The request is pending and has more than `SLA_ALERT_LEAD_SECONDS`
    /// left before its deadline.
    OnTrack = 1,
    /// The request is pending and its deadline is within
    /// `SLA_ALERT_LEAD_SECONDS` (24h by default) — an alert is due.
    ApproachingBreach = 2,
    /// The request is pending and its deadline has passed.
    Breached = 3,
    /// The request was decided at or before its deadline.
    Met = 4,
    /// The request was decided after its deadline.
    Missed = 5,
}

/// Per-request SLA bookkeeping for a verification request (issue #741).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SlaRecord {
    /// Project the request belongs to.
    pub project_id: u64,
    /// Verification request ID.
    pub request_id: u64,
    /// SLA duration applied to this request, in seconds. Resolved from the
    /// region override, the assigned-admin override, or the global default
    /// at the time the request was tracked.
    pub sla_seconds: u64,
    /// Ledger timestamp at which the SLA clock started.
    pub started_at: u64,
    /// `started_at + sla_seconds`: the instant the SLA is breached.
    pub deadline: u64,
    /// Ledger timestamp of the 24h-before-breach alert, once emitted.
    pub alerted_at: u64,
    /// Ledger timestamp at which the breach was recorded, once detected.
    pub breached_at: u64,
    /// Ledger timestamp of the decision, or zero while still pending.
    pub decided_at: u64,
}

/// Aggregate SLA counters surfaced for reporting (issue #741).
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VerificationSlaMetrics {
    /// Verification requests that currently have an open SLA record.
    pub tracked_requests: u32,
    /// Pre-breach alerts emitted so far.
    pub alerts_emitted: u32,
    /// Requests detected past their deadline and not yet decided.
    pub open_breaches: u32,
    /// Requests that breached their deadline at any point.
    pub total_breaches: u32,
    /// Requests decided on or before their deadline.
    pub decided_on_time: u32,
    /// Requests decided after their deadline.
    pub decided_late: u32,
}

// ── Bulk Project Import (#742) ─────────────────────────────────────────────

/// A single rejected entry in a bulk-import dry run (issue #742).
///
/// `error_code` carries the [`crate::errors::ContractError`] code that
/// `import_projects` would have returned for this entry, so a caller can map
/// it back to a human-readable message without re-running validation.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ImportFailure {
    /// Zero-based index of the offending entry in the submitted batch.
    pub index: u32,
    /// Name of the offending entry, for log correlation.
    pub name: String,
    /// `ContractError` code describing why the entry was rejected.
    pub error_code: u32,
}

/// Outcome of a bulk project import (issue #742).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ImportReport {
    /// Number of entries in the submitted batch.
    pub total: u32,
    /// Entries written to storage.
    pub imported: u32,
    /// Entries skipped because they duplicate an existing project (by name,
    /// slug, or metadata CID). Skipping a duplicate is not a failure.
    pub duplicates_skipped: u32,
    /// Entries that failed validation. Always `0` in the report returned by
    /// `import_projects`: a single failure aborts the whole batch, so the
    /// per-entry failure counts are only observable from the
    /// `validate_bulk_import` dry run.
    pub failed: u32,
    /// ID of the first project created by the import (`0` when none were).
    pub first_project_id: u64,
    /// ID of the last project created by the import (`0` when none were).
    pub last_project_id: u64,
    /// Per-entry validation failures, populated by `validate_bulk_import`.
    pub failures: Vec<ImportFailure>,
}

// ── Project Ownership Recovery (#747) ──────────────────────────────────────

/// Lifecycle state of a project-ownership recovery case (issue #747).
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecoveryStatus {
    /// Case open, collecting endorsements. Votes are not accepted yet.
    Nominating = 0,
    /// Enough endorsements collected; the community vote is open until
    /// `voting_ends_at`.
    Voting = 1,
    /// The vote passed and ownership was transferred. The previous owner may
    /// still reclaim until `reclaim_deadline`.
    Transferred = 2,
    /// The vote did not reach the required approval ratio. Ownership is
    /// unchanged. **Terminal.**
    Rejected = 3,
    /// The previous owner reclaimed the project inside the reclaim window.
    Reclaimed = 4,
    /// Withdrawn by the nominator or nominee before the vote was decided.
    Cancelled = 5,
}

/// A community-backed attempt to recover a project whose owner is no longer
/// reachable (issue #747).
///
/// Flow: `Nominating` → 10 endorsements → `Voting` (7 days) → 75 % approval
/// → `Transferred` with a 30-day reclaim window for the previous owner.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OwnershipRecoveryCase {
    /// Unique monotonically-increasing case identifier.
    pub id: u64,
    /// Project whose ownership is being contested.
    pub project_id: u64,
    /// Owner at the time the case was opened. Retained so they can reclaim.
    pub previous_owner: Address,
    /// Address nominated to take over the project.
    pub nominee: Address,
    /// Address that opened the case.
    pub nominator: Address,
    /// Current lifecycle state.
    pub status: RecoveryStatus,
    /// Number of distinct endorsements collected so far.
    pub endorsements: u32,
    /// Number of approvals cast during the community vote.
    pub approvals: u32,
    /// Number of rejections cast during the community vote.
    pub rejections: u32,
    /// Ledger timestamp when the case was opened.
    pub created_at: u64,
    /// Ledger timestamp when voting opened, or `0` while `Nominating`.
    pub voting_started_at: u64,
    /// Ledger timestamp when voting closes, or `0` while `Nominating`.
    pub voting_ends_at: u64,
    /// Ledger timestamp when the vote was decided, or `0` while open.
    pub decided_at: u64,
    /// Ledger timestamp until which `previous_owner` may reclaim
    /// (`decided_at + RECOVERY_RECLAIM_WINDOW_SECS`), or `0` before a
    /// successful transfer.
    pub reclaim_deadline: u64,
    /// Ledger timestamp when `previous_owner` reclaimed the project, or `0`.
    pub reclaimed_at: u64,
}

// ── Types restored from the recommendation / community-collection /
// social-analytics features (issues #820, #821, #822) ──────────────────────
//
// Lost when merge 5608c72 kept the three registry modules but resolved
// `types.rs` to the `main` side of the merge. The registries reference every
// type below, so their absence breaks compilation of the whole crate.
// Content is verbatim from f74e102.

// ── Recommendation & Recommendation Feedback ──────────────────────────────────
/// Identifies why / how a project was recommended. The recommendation engine
/// (off-chain or future on-chain) sets this when it creates a `Recommendation`
/// so analytics can compare algorithm effectiveness side-by-side.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecommendationAlgorithm {
    /// Simple popularity / most-reviewed ranking.
    Popular,
    /// Highest weighted-rating (see `RatingCalculator`).
    TopRated,
    /// Same category / same tags as a reference project.
    Similar,
    /// Recently registered / trending.
    Trending,
    /// Featured + manually curated admin recommendation.
    Featured,
    /// Personalised for a user (follow graph, bookmarks, endorsements, …).
    Personalised,
    /// Catch-all for any future / custom algorithm.
    Custom,
}
/// What kind of interaction was recorded when tracking a recommendation's
/// click-through and engagement.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecommendationEngagementKind {
    /// Recommendation was rendered and shown to a user (impression). Used
    /// as the denominator for click-through rate.
    Impression,
    /// User clicked / tapped the recommendation card to view the project.
    Click,
    /// User followed the project after arriving via the recommendation.
    Follow,
    /// User bookmarked the project after arriving via the recommendation.
    Bookmark,
    /// User endorsed the project after arriving via the recommendation.
    Endorse,
    /// User submitted a review for the project after arriving via the recommendation.
    Review,
}
/// A single recommendation. Each recommendation points at a single *target*
/// project (`target_project_id`) and is labelled with the algorithm that
/// produced it. Optional `reference_project_id` + `audience` fields make it
/// possible to group recommendations by the context in which they were shown
/// (e.g. "similar to project X" vs "for-you feed for user Y").
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Recommendation {
    pub id: u64,
    /// Project being recommended (what the user will click into).
    pub target_project_id: u64,
    /// Algorithm used to produce the recommendation.
    pub algorithm: RecommendationAlgorithm,
    /// Optional reference project used as the seed for "similar" recs.
    pub reference_project_id: Option<u64>,
    /// Optional audience user the recommendation was personalised for.
    pub audience: Option<Address>,
    /// Algorithm-provided score / confidence (unsigned integer, unscaled;
    /// higher = stronger signal). `None` for unranked recommendations.
    pub score: Option<u64>,
    /// Free-form short label ("trending now", "you may like", …).
    pub label: Option<String>,
    /// Ledger timestamp when this recommendation was created.
    pub created_at: u64,
}
/// Per-user, per-recommendation thumbs-up / thumbs-down feedback. Stored
/// explicitly (rather than aggregated into a counter) so recommendation
/// engines can inspect *who* liked or disliked a recommendation, which
/// enables collaborative filtering and fraud / Sybil detection off-chain.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecommendationFeedback {
    pub recommendation_id: u64,
    pub user: Address,
    /// `true` = thumbs up / helpful; `false` = thumbs down / not helpful.
    pub helpful: bool,
    /// Ledger timestamp when feedback was submitted.
    pub created_at: u64,
}
/// Aggregated, read-only analytics snapshot for a single recommendation.
/// Returned by `get_recommendation_analytics` so indexers and UIs can
/// present effectiveness numbers without doing N storage reads on the client.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecommendationAnalytics {
    pub recommendation_id: u64,
    /// Number of times the recommendation was marked as rendered (impressions).
    pub impressions: u64,
    /// Number of clicks on the recommendation card.
    pub clicks: u64,
    /// Click-through rate scaled by `1_000_000` (ppm).
    /// `clicks / impressions * 1_000_000`; 0 if impressions == 0.
    pub click_through_rate_ppm: u32,
    /// Thumbs-up count (helpful == true).
    pub helpful_count: u64,
    /// Thumbs-down count (helpful == false).
    pub not_helpful_count: u64,
    /// Helpful ratio scaled by `1_000_000` (ppm).
    /// `helpful_count / total_feedback * 1_000_000`; 0 if no feedback exists.
    pub helpful_ratio_ppm: u32,
    /// Count of Follow engagements triggered from this recommendation.
    pub follow_engagements: u64,
    /// Count of Bookmark engagements triggered from this recommendation.
    pub bookmark_engagements: u64,
    /// Count of Endorse engagements triggered from this recommendation.
    pub endorse_engagements: u64,
    /// Count of Review engagements triggered from this recommendation.
    pub review_engagements: u64,
    /// Composite effectiveness score (0–10,000 basis points) combining
    /// CTR, helpful ratio and downstream engagement signals. Used by
    /// `list_recommendations_sorted_by_effectiveness` and by recommendation
    /// engines to "improve based on feedback".
    pub effectiveness_score_bps: u32,
}
// ── Community Collections (Issue #821) ──────────────────────────────────────
/// Who owns or stewards a community collection.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CommunityCollectionRole {
    /// Original creator of the collection. Receives creator-level revenue
    /// share (if any) and cannot be removed from the curator set.
    Creator,
    /// Ordinary curator: can add/remove projects, update metadata, but does
    /// not collect creator-level revenue.
    Curator,
}
/// A single up-or-down community vote to include a project in a curated
/// collection (AC2 — the curation mechanism). `approve = true` is a "yay" vote
/// to include (or keep), `approve = false` is a "nay" vote to exclude (or
/// drop). Append-only per voter per collection per project; repeat submissions
/// error with `CommunityColVoteAlreadyCast`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommunityCollectionVote {
    pub collection_id: u64,
    pub project_id: u64,
    pub voter: Address,
    pub approve: bool,
    pub created_at: u64,
}
/// Describes the inclusion state of a single project in a community collection
/// after aggregating all votes and curator actions. Used to produce a
/// definitive "is this project in the collection?" answer for UI display.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CommunityColInclusionStatus {
    /// Project is in the collection (either directly added by a curator or
    /// crossed the approval-vote threshold).
    Included,
    /// Project is not in the collection (either never added, removed by a
    /// curator, or crossed the disapproval-vote threshold).
    Excluded,
    /// Project was up for inclusion and a vote is running, but no threshold
    /// has been reached yet. Only used as a return value for projects that
    /// have at least one vote cast and are not yet explicitly Added/Removed.
    Pending,
}
/// The identity of a pre-defined collection template (AC4 — templates for
/// common collections). A template is a collection record with `is_template =
/// true`. Callers can clone a template into a new community collection via
/// `create_community_collection_from_template`, which copies the metadata
/// description/project-set skeleton from the template into a new collection
/// owned by the caller.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CommunityCollectionTemplateId {
    /// "Stellar DeFi Darlings" — well-known liquidity pools, DEXs, lending
    /// and borrowing products. Seeded project list is empty on deploy;
    /// populated by admins (avoids tying Soroban contract deploy to any
    /// particular set of IDs).
    Defi,
    /// "NFT / Marketplaces" — marketplaces, trading venues, minting tools.
    Nft,
    /// "DAO / Governance Tools" — DAO frameworks, voting, treasury,
    /// multisig.
    Dao,
    /// "Gaming / Metaverse" — on-chain game worlds, land, in-game assets.
    Gaming,
    /// "Infrastructure / Tooling" — oracles, RPC, bridges, block explorers,
    /// indexing, SDKs.
    Infra,
    /// "Stablecoins / Payments" — fiat-backed / algorithmic stablecoins and
    /// payment-focused contracts.
    Stablecoins,
    /// "Sustainability / Public Goods" — retroactive public-goods funding,
    /// carbon, R&D grants, open source stewards.
    PublicGoods,
    /// "Audited & Verified" — project set curated from the registry's
    /// verified set; a starting point for users who want to trust but verify.
    Verified,
}

impl CommunityCollectionTemplateId {
    /// Stable numeric code used where the enum cannot be stored directly
    /// (see `CommunityCollection::template_source`).
    pub fn code(&self) -> u32 {
        match self {
            Self::Defi => 0,
            Self::Nft => 1,
            Self::Dao => 2,
            Self::Gaming => 3,
            Self::Infra => 4,
            Self::Stablecoins => 5,
            Self::PublicGoods => 6,
            Self::Verified => 7,
        }
    }
}
/// Community collection (AC1-4). Unlike `Collection` (admin-only), this is
/// user-created, has curator voting, can be featured by admin, participates
/// in revenue sharing, and supports template cloning.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommunityCollection {
    pub id: u64,
    /// Creator / initial curator. Always authenticated when creating the
    /// collection. Receives the creator share of any revenue (AC3).
    pub creator: Address,
    /// Curator set (addresses who can add/remove projects directly). The
    /// creator is NOT implicitly duplicated here; both the creator and any
    /// address in this list can perform curator actions. Kept separate so
    /// the creator role can receive distinct revenue shares.
    pub curators: Vec<Address>,
    /// Required approval votes for a community-proposed project addition to
    /// become `Included` without a direct curator add. 0 disables voting
    /// gates entirely.
    pub approval_threshold: u32,
    /// Required disapproval votes for a community-proposed removal to become
    /// `Excluded` without a direct curator remove. 0 disables removal voting.
    pub disapproval_threshold: u32,
    pub name: String,
    pub description: String,
    /// Optional free-form tag string for indexers / UI facets (comma-
    /// separated, unstructured on-chain). E.g. "defi,nft,verified".
    pub tags: Option<String>,
    /// When true this collection is a template (AC4). Templates cannot hold
    /// votes or revenue; they exist to be cloned via
    /// `create_community_collection_from_template`.
    pub is_template: bool,
    /// Which pre-defined template id (if any) this collection was cloned
    /// from. `None` for collections created from scratch.
    ///
    /// Stored as the template's numeric code (see
    /// `CommunityCollectionTemplateId::code`) rather than as the enum itself:
    /// soroban-sdk 22 only generates `TryFrom<T> for ScVal` for unit enums,
    /// while `Option<T>` fields need the by-value `From`, so an
    /// `Option<unit-enum>` field breaks every `testutils` build. The same
    /// numeric representation is already used by
    /// `CommunityCollectionCreatedEvent::template_source`.
    pub template_source: Option<u32>,
    /// Admin-only flag (AC1). When true the collection is surfaced in the
    /// featured-community-collections list. Set by admin via
    /// `feature_community_collection`.
    pub is_featured: bool,
    /// Basis points of any attributable revenue distributed to the creator
    /// (AC3). The remaining share is distributed evenly across the curator
    /// set. Creator share + (curator share per curator) ≤ 10_000.
    pub creator_revenue_share_bps: u32,
    pub created_at: u64,
    pub updated_at: u64,
}
/// Snapshot of the accrued revenue attribution (AC3) for a single community
/// collection. Recorded as cumulative totals so off-chain indexers can
/// distribute payouts at any cadence without needing on-chain transfer logic.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommunityColRevenueSnapshot {
    pub collection_id: u64,
    /// Cumulative attributed tokens (1e7 scaled) to the creator address.
    pub creator_cumulative_attributed: u128,
    /// Cumulative attributed tokens (1e7 scaled) to the curator set, split
    /// evenly. Per-curator = `curators_cumulative_attributed / N_curators`.
    pub curators_cumulative_attributed: u128,
    /// Cumulative total attributed tokens (for reconciliation / sanity).
    pub total_cumulative_attributed: u128,
    /// Ledger timestamp when this snapshot was emitted.
    pub as_of_timestamp: u64,
}
// ── Social Analytics (Issue #822) ──────────────────────────────────────────
/// One day of social-signal snapshots for a project. Keyed on the calendar day
/// (Unix timestamp / 86400). Stored every time a caller invokes
/// `record_project_social_daily_checkpoint`; the latest value per day wins
/// (callers are expected to checkpoint roughly once every 24 hours).
///
/// Every counter is stored as a cumulative **snapshot count**, NOT a daily
/// delta. Deltas between two days are derived by subtracting the earlier
/// snapshot from the later snapshot — this makes any 2-window comparison
/// (`last_7_days`, `last_30_days`, arbitrary ranges) trivial to compute
/// without needing to iterate every day in between.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectSocialDailyCheckpoint {
    pub project_id: u64,
    /// Day index = ledger timestamp / 86_400 when this checkpoint was recorded.
    pub day_index: u32,
    /// Unix timestamp when this checkpoint was persisted (may be later than
    /// the day_start if the caller checkpoints early in the day).
    pub recorded_at: u64,
    pub follower_count: u32,
    pub endorsement_count: u32,
    pub bookmark_count: u32,
    pub review_count: u32,
    /// Average review rating scaled in basis points (0–50_000 for 0–5 stars).
    pub average_rating_bps: u32,
    /// Sum of follower + endorsement + bookmark + review counts on the day
    /// of the checkpoint. Pre-summed so downstream aggregation can avoid
    /// re-adding per-window.
    pub total_engagement_units: u64,
}
/// Engagement rate metric for a project over an arbitrary time window (AC2).
/// Engagement rate is computed as `(follower_gain + endorsement_gain +
/// bookmark_gain + review_gain) / (follower_count_start + 1)` scaled to
/// **parts per million** (ppm) so ratios remain integer-only for `no_std`
/// environments. The "+1" stabilises the denominator on brand-new projects
/// so we do not divide by zero.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectEngagementMetric {
    pub project_id: u64,
    /// Start day index of the window (inclusive).
    pub window_start_day: u32,
    /// End day index of the window (inclusive).
    pub window_end_day: u32,
    /// Net follower gain inside the window (snapshot end − snapshot start).
    pub follower_gain: i64,
    pub endorsement_gain: i64,
    pub bookmark_gain: i64,
    pub review_gain: i64,
    /// Sum of all four gains (absolute-value clamped to ≥0 so ppm ratio is
    /// never negative).
    pub net_engagement_gain: u64,
    /// Follower count at the beginning of the window (or 0 if no checkpoint
    /// existed pre-window; we use `max(start_follower_count, 1)` as
    /// denominator).
    pub start_follower_count: u32,
    /// Engagement rate expressed in parts-per-million (ppm)
    /// `= net_engagement_gain * 1_000_000 / max(start_follower_count, 1)`.
    pub engagement_rate_ppm: u64,
    /// Average rating change (bps) over the window (end_avg − start_avg).
    /// May be negative if average rating dropped.
    pub rating_delta_bps: i64,
}
/// A single peer-project row returned by the comparison endpoint (AC3).
/// Includes only the numbers needed for UI comparison widgets (percentile
/// ranking is derived client-side from the returned sorted list).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectSocialPeerRow {
    pub project_id: u64,
    /// Category-matched peer project name for convenience (saves UI one
    /// `get_project` round-trip per row).
    pub project_name: String,
    /// Engagement rate ppm over the same comparison window as the queried
    /// project.
    pub engagement_rate_ppm: u64,
    /// Net engagement gain in the comparison window (units of
    /// follower + endorse + bookmark + review).
    pub net_engagement_gain: u64,
    /// Snapshot follower count at the end of the comparison window (latest
    /// available checkpoint; falls back to live count if none).
    pub latest_follower_count: u32,
    /// Average rating in bps at end of window (or current live stat).
    pub average_rating_bps: u32,
}
/// AC4: the fully-loaded "export analytics report" payload. Includes every
/// metric a downstream report or indexer would need so consumers don't have
/// to re-assemble 6–7 endpoints.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectSocialAnalyticsExport {
    pub project_id: u64,
    /// Project-category string (for reproducibility of peer comparison).
    pub category: String,
    /// Number of daily checkpoints stored for this project.
    pub checkpoint_count: u32,
    /// Oldest / newest checkpoint day indices — lets the caller know the
    /// report's data horizon.
    pub oldest_checkpoint_day: Option<u32>,
    pub newest_checkpoint_day: Option<u32>,
    /// 7-day engagement rate (AC2) computed on the fly.
    pub last_7_days: ProjectEngagementMetric,
    /// 30-day engagement rate (AC2) computed on the fly.
    pub last_30_days: ProjectEngagementMetric,
    /// Growth numbers of pure follower + endorsement + review + bookmark
    /// counts in the last 30 days (AC1). Matches the `net_engagement_gain`
    /// of the `last_30_days` metric but is replicated here at top level so
    /// CSV exporters can extract it in a flat column.
    pub growth_30d_total_engagement: u64,
    pub growth_last_30_days_followers: i64,
    pub growth_30d_endorsements: i64,
    pub growth_last_30_days_bookmarks: i64,
    pub growth_last_30_days_reviews: i64,
    /// Peer comparison rows (AC3) over last-30-day window, sorted by
    /// `engagement_rate_ppm` descending (peer with highest rate at index 0,
    /// target project always included so percentile is caller-computable).
    pub peer_comparison: Vec<ProjectSocialPeerRow>,
    /// 0-based position of the target project inside `peer_comparison` after
    /// sorting (so the caller can compute percentile = pos / len).
    pub self_index_in_peer_ranking: u32,
    /// Unix ledger timestamp when this report was generated.
    pub generated_at: u64,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectDataExport {
    pub version: u32,
    pub project: crate::types::Project,
    pub reviews: Vec<crate::types::Review>,
    pub verification_records: Vec<crate::types::VerificationRecord>,
}

/// A project returned with its calculated trending score and trend velocity (#912).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TrendingProject {
    /// Project record.
    pub project: Project,
    /// Dynamically calculated trending score.
    pub trending_score: u64,
    /// Trend velocity (rate of engagement per window).
    pub trend_velocity: u32,
}

/// A candidate similar project returned with its computed similarity score (#913).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SimilarProject {
    /// Project ID of the similar project.
    pub project_id: u64,
    /// Name of the similar project.
    pub name: String,
    /// Overall similarity score in basis points (0..10_000, where 10_000 = 100%).
    pub similarity_score: u32,
}

/// Action applied by `moderate_reviews_batch`.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ModerateAction {
    /// Hide the review and drop it from project stats.
    Hide,
    /// Permanently delete the review (admin hard-delete).
    Delete,
    /// Mark the review for follow-up without hiding it.
    Flag,
    /// Un-hide the review and clear any flag.
    Restore,
}

/// A review that could not be moderated in a batch.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ModerateFailure {
    pub project_id: u64,
    pub reviewer: Address,
    /// `ContractError` discriminant explaining the failure.
    pub error_code: u32,
}

/// Outcome of `moderate_reviews_batch`. Every input review appears in
/// exactly one of `successful` or `failed`, in input order.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ModerateResult {
    pub action: ModerateAction,
    pub successful: Vec<(u64, Address)>,
    pub failed: Vec<ModerateFailure>,
}

/// Moderator flag stored against a review.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReviewFlag {
    pub flagged_by: Address,
    pub flagged_at: u64,
}

// ── Fee Extensions ────────────────────────────────────────────────────────────
// Types for fee waivers, auto-refunds, fee receipts, and fee escrow.

/// Classification of why a fee waiver was granted.
///
/// Used by `apply_for_fee_waiver` and the admin grant path.
/// `None` on a project means no waiver applies.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FeeWaiverType {
    /// No waiver — normal fee applies.
    None,
    /// Open-source project verified against GitHub/npm registries.
    OpenSource,
    /// Academic research project.
    Academic,
    /// Non-profit organisation.
    Nonprofit,
}

/// Current approval state of a fee-waiver application.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WaiverStatus {
    /// Application has been submitted and is awaiting admin review.
    Pending,
    /// Waiver was approved (either manually or auto-granted).
    Approved,
    /// Admin rejected the application.
    Rejected,
}

/// On-chain record of a fee-waiver application for a project.
///
/// Stored under `FeeExtensionKey::ProjectFeeWaiver(project_id)`.
/// Auto-granted when the submitted `proof_cid` matches a pre-approved
/// proof or registry response.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FeeWaiverRecord {
    /// Project the waiver applies to.
    pub project_id: u64,
    /// Type of waiver requested / granted.
    pub waiver_type: FeeWaiverType,
    /// IPFS CID of the supporting proof document (registry export, org docs, …).
    pub proof_cid: String,
    /// Address that submitted the application (must be the project owner).
    pub applicant: Address,
    /// Current status of the application.
    pub status: WaiverStatus,
    /// Unix timestamp when the application was submitted.
    pub applied_at: u64,
    /// Unix timestamp when an admin approved or rejected the application.
    /// Zero while still pending.
    pub decided_at: u64,
    /// Admin who decided (approved/rejected). `None` while pending.
    pub decided_by: Option<Address>,
}

// ── Auto-refund types ─────────────────────────────────────────────────────────

/// Lifecycle event that triggers an automatic refund.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RefundTrigger {
    /// Project was deleted / permanently archived.
    ProjectDeleted,
    /// Verification request was rejected by an admin.
    VerificationRejected,
    /// Manually initiated by an admin or partial-refund endpoint.
    Manual,
}

/// On-chain record of an auto-refund owed to a project owner.
///
/// Stored under `FeeExtensionKey::AutoRefundRecord(project_id)`.
/// Created automatically when a lifecycle event triggers a refund,
/// or by `request_partial_refund`. The payer settles the debt via
/// `claim_auto_refund`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AutoRefundRecord {
    /// Project the refund is associated with.
    pub project_id: u64,
    /// Event that triggered this refund.
    pub trigger: RefundTrigger,
    /// Free-form admin/system reason string.
    pub reason: String,
    /// Address owed the refund.
    pub payer: Address,
    /// Full refund amount (smallest token unit).
    pub total_amount: u128,
    /// Amount remaining to be paid out (supports partial payouts).
    pub remaining_amount: u128,
    /// Token the original fee was paid in. `None` when fees were free.
    pub token: Option<Address>,
    /// Unix timestamp when this record was created.
    pub created_at: u64,
    /// Unix timestamp when the refund was fully settled. `None` while outstanding.
    pub settled_at: Option<u64>,
}

// ── Fee receipt types ─────────────────────────────────────────────────────────

/// Verifiable proof of a fee payment, suitable for accounting / tax export.
///
/// Stored under `FeeExtensionKey::FeeReceipt(payment_id)`.
/// Also referenced by `FeeExtensionKey::ProjectFeeReceiptIds(project_id)`
/// and `FeeExtensionKey::AddressFeeReceiptIds(address)`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FeeReceipt {
    /// Unique monotonically-increasing receipt identifier.
    pub payment_id: u64,
    /// Project the payment was made for (0 for registration fees).
    pub project_id: u64,
    /// Payer address.
    pub payer: Address,
    /// Amount paid in the smallest token unit.
    pub amount: u128,
    /// Token used for payment. `None` when fees were free.
    pub token: Option<Address>,
    /// Operation this receipt covers.
    pub operation: crate::events::FeeOperation,
    /// Unix timestamp (seconds) of the payment.
    pub paid_at: u64,
    /// IPFS CID of the JSON receipt document (for audit trail).
    /// Set by an off-chain indexer or admin after pinning the receipt.
    pub receipt_cid: Option<String>,
    /// Cryptographic signature from the fee manager on the receipt CID.
    /// Populated by `sign_fee_receipt` (admin-only).
    pub manager_signature: Option<String>,
}

// ── Fee escrow types ──────────────────────────────────────────────────────────

/// Outcome of an admin resolving a fee dispute.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FeeDisputeResolution {
    /// Return the full escrowed amount to the payer.
    FullRefund,
    /// Transfer the full escrowed amount to treasury (fee stands).
    FeeMaintained,
    /// Partial refund: caller specifies an amount via the struct field.
    PartialRefund(u128),
}

/// On-chain record of a fee locked in escrow while a dispute is active.
///
/// Stored under `FeeExtensionKey::EscrowedFee(project_id)`.
/// Created by `dispute_fee` and resolved by `resolve_fee_dispute`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EscrowedFee {
    /// Project the disputed fee is associated with.
    pub project_id: u64,
    /// Amount locked in escrow (smallest token unit).
    pub amount: u128,
    /// Token the fee was paid in. `None` when fees were free.
    pub token: Option<Address>,
    /// Ledger timestamp after which an unresolved dispute may be auto-escalated.
    pub locked_until: u64,
    /// Free-form reason provided by the project owner when opening the dispute.
    pub dispute_reason: String,
    /// Address that opened the dispute (project owner).
    pub disputer: Address,
    /// Unix timestamp when the escrow was created.
    pub created_at: u64,
    /// Unix timestamp when the escrow was released (resolved or expired).
    /// `None` while still active.
    pub released_at: Option<u64>,
    /// Resolution applied when closing the escrow. `None` while pending.
    pub resolution: Option<FeeDisputeResolution>,
    /// Admin who resolved the dispute. `None` while pending.
    pub resolved_by: Option<Address>,
}
