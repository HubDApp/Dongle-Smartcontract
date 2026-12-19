//! Property-based tests for contract invariants (issue #981).
//!
//! Generates random *valid* operation sequences (project registration, review
//! submission, review deletion) and asserts that the core invariants hold
//! after every single operation and across the whole sequence.
//!
//! Proven properties (see `docs/PROPERTY_BASED_INVARIANTS.md`):
//! 1. `project_count` equals the number of registered projects and every
//!    project id in `1..=project_count` resolves to a project.
//! 2. `ProjectStats.review_count` equals the number of live reviews.
//! 3. `ProjectStats.rating_sum` equals the sum of live ratings scaled by 100.
//! 4. `ProjectStats.average_rating` equals `rating_sum / review_count`
//!    (integer division), and is 0 when there are no reviews.
//! 5. A deleted review is no longer retrievable and no longer counted.

use crate::tests::fixtures::{create_test_project, setup_contract};
use crate::DongleContractClient;
use proptest::prelude::*;
use soroban_sdk::{testutils::Address as _, Address, Env};

/// A single randomly generated valid operation.
#[derive(Clone, Debug)]
enum Op {
    /// Register a new project owned by a fresh address.
    RegisterProject,
    /// Add a review with a valid rating (1..=5) to an existing project.
    AddReview { project_idx: usize, rating: u32 },
    /// Delete an existing review from an existing project.
    DeleteReview { project_idx: usize, review_idx: usize },
}

fn op_strategy() -> impl Strategy<Value = Op> {
    prop_oneof![
        2 => Just(Op::RegisterProject),
        5 => (0usize..4, 1u32..=5).prop_map(|(project_idx, rating)| Op::AddReview {
            project_idx,
            rating,
        }),
        2 => (0usize..4, 0usize..4).prop_map(|(project_idx, review_idx)| Op::DeleteReview {
            project_idx,
            review_idx,
        }),
    ]
}

/// Assert every core invariant against the contract's observable state.
fn assert_invariants(
    client: &DongleContractClient<'_>,
    projects: &[u64],
    live_reviews: &[Vec<(Address, u32)>],
) -> Result<(), TestCaseError> {
    // Invariant 1: project count and id resolution.
    prop_assert_eq!(client.get_project_count(), projects.len() as u64);
    for &pid in projects {
        prop_assert!(client.get_project(&pid).is_some());
    }

    // Invariants 2-4: stats agree with the live review set.
    for (i, &pid) in projects.iter().enumerate() {
        let stats = client.get_project_stats(&pid);
        let reviews = &live_reviews[i];
        let expected_sum: u64 = reviews.iter().map(|(_, r)| (*r as u64) * 100).sum();
        prop_assert_eq!(stats.review_count, reviews.len() as u32);
        prop_assert_eq!(stats.rating_sum, expected_sum);
        let expected_avg = if reviews.is_empty() {
            0
        } else {
            (expected_sum / reviews.len() as u64) as u32
        };
        prop_assert_eq!(stats.average_rating, expected_avg);

        // Invariant 5: every live review is retrievable with its rating.
        for (reviewer, rating) in reviews {
            let stored = client.get_review(&pid, reviewer);
            prop_assert!(stored.is_some());
            prop_assert_eq!(stored.unwrap().rating, *rating);
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    /// Invariants hold after every operation of a random valid sequence.
    #[test]
    fn invariants_hold_after_each_operation(ops in prop::collection::vec(op_strategy(), 1..12)) {
        let env = Env::default();
        let (client, _admin) = setup_contract(&env);

        let mut projects: Vec<u64> = Vec::new();
        let mut live_reviews: Vec<Vec<(Address, u32)>> = Vec::new();

        for op in ops {
            match op {
                Op::RegisterProject => {
                    let owner = Address::generate(&env);
                    let name = format!("PropProject{}", projects.len());
                    let pid = create_test_project(&client, &owner, &name);
                    projects.push(pid);
                    live_reviews.push(Vec::new());
                }
                Op::AddReview { project_idx, rating } => {
                    if projects.is_empty() {
                        continue;
                    }
                    let idx = project_idx % projects.len();
                    let pid = projects[idx];
                    let reviewer = Address::generate(&env);
                    // A fresh reviewer address is always a valid new review.
                    client
                        .mock_all_auths()
                        .add_review(&pid, &reviewer, &rating, &None);
                    live_reviews[idx].push((reviewer, rating));
                }
                Op::DeleteReview { project_idx, review_idx } => {
                    if projects.is_empty() {
                        continue;
                    }
                    let idx = project_idx % projects.len();
                    if live_reviews[idx].is_empty() {
                        continue;
                    }
                    let ridx = review_idx % live_reviews[idx].len();
                    let pid = projects[idx];
                    let (reviewer, _) = live_reviews[idx].remove(ridx);
                    client.mock_all_auths().delete_review(&pid, &reviewer);
                    // Invariant 5: deleted review is gone.
                    prop_assert!(client.get_review(&pid, &reviewer).is_none());
                }
            }

            // Invariants must hold after *each* operation.
            assert_invariants(&client, &projects, &live_reviews)?;
        }
    }

    /// Invariants hold across a sequence of review-only operations on one project.
    #[test]
    fn invariants_hold_across_review_sequence(ratings in prop::collection::vec(1u32..=5, 1..16)) {
        let env = Env::default();
        let (client, _admin) = setup_contract(&env);
        let owner = Address::generate(&env);
        let pid = create_test_project(&client, &owner, "ReviewSequence");

        let mut live: Vec<(Address, u32)> = Vec::new();
        for rating in ratings {
            let reviewer = Address::generate(&env);
            client
                .mock_all_auths()
                .add_review(&pid, &reviewer, &rating, &None);
            live.push((reviewer, rating));

            let stats = client.get_project_stats(&pid);
            let expected_sum: u64 = live.iter().map(|(_, r)| (*r as u64) * 100).sum();
            prop_assert_eq!(stats.review_count, live.len() as u32);
            prop_assert_eq!(stats.rating_sum, expected_sum);
            prop_assert_eq!(
                stats.average_rating,
                (expected_sum / live.len() as u64) as u32
            );
        }
    }
}
