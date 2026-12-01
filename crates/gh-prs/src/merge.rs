//! Merge policy for `gh prs merge`: what may be merged, and whether to approve
//! first.
//!
//! Pure functions over an enriched [`PullRequest`]; no `gh` calls. This is
//! the one place the tool decides to *write* to GitHub, and a merge is
//! irreversible, so the house fail-safe direction applies at its strictest:
//! every unknown is a blocker, and only positive evidence lets a PR through.
//! One axis is the deliberate exception: GitHub's merge state, which only
//! GitHub enforces (see `merge_state_blocker`).

use crate::pr::{
    Checks, MergeStateStatus, Mergeable, PrState, PullRequest, Reported, ReviewDecision,
    ReviewState,
};

/// How the merge is asked for. The CLI makes `--admin` and `--auto`
/// mutually exclusive; this type makes the combination unrepresentable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeMode {
    /// Merge now; checks, the review decision and the merge state must
    /// allow it.
    Now,
    /// GitHub's administrator bypass: checks, the review decision and the
    /// merge state are not preflighted.
    Admin,
    /// Auto-merge: GitHub waits for checks, pending reviews and the branch
    /// rules (for good, if a required status never comes), but a standing
    /// changes-requested review still blocks (a human objected).
    Auto,
}

/// Whether to submit an approving review before merging.
///
/// Skipped when the viewer authored the PR (GitHub rejects self-approval,
/// so it would only fail the batch) or already has a standing approval. A
/// dismissed or superseded review is approved afresh.
#[must_use]
pub fn should_approve(pr: &PullRequest) -> bool {
    let approved = pr
        .my_review
        .as_ref()
        .is_some_and(|review| review.state == Reported::Known(ReviewState::Approved));
    !pr.is_authored() && !approved
}

/// Why `pr` must not be merged right now; empty when it may be.
///
/// Always blocking, whatever the mode: not known to be open, a draft,
/// conflicts or unknown mergeability, no known head commit, or stacked on
/// another open PR (GitHub reports it mergeable, but merging would fold it
/// into the parent instead of shipping it).
#[must_use]
pub fn merge_blockers(pr: &PullRequest, mode: MergeMode) -> Vec<String> {
    let mut blockers: Vec<String> = Vec::new();
    match &pr.state {
        Reported::Known(PrState::Open) => {}
        Reported::Known(PrState::Closed) => blockers.push("is closed".to_owned()),
        Reported::Known(PrState::Merged) => blockers.push("is merged".to_owned()),
        Reported::Unrecognised(state) => blockers.push(format!("is {}", state.to_lowercase())),
        Reported::Missing => blockers.push("has an unknown state".to_owned()),
    }
    if pr.is_draft {
        blockers.push("is a draft".to_owned());
    }
    match pr.mergeable {
        Reported::Known(Mergeable::Mergeable) => {}
        Reported::Known(Mergeable::Conflicting) => blockers.push("has merge conflicts".to_owned()),
        Reported::Known(Mergeable::Unknown) | Reported::Unrecognised(_) | Reported::Missing => {
            blockers.push(
                "has unknown mergeability (GitHub is still computing it; retry shortly)".to_owned(),
            );
        }
    }
    if pr.head.is_none() {
        blockers.push("has no known head commit".to_owned());
    }
    if pr.stacked {
        blockers.push("is stacked on another open PR (merge the parent first)".to_owned());
    }

    if mode == MergeMode::Admin {
        return blockers;
    }
    if mode == MergeMode::Now {
        match pr.checks {
            Checks::Success | Checks::NoneConfigured => {}
            Checks::Failure => blockers.push("has failing checks".to_owned()),
            Checks::Pending => {
                blockers.push("has checks still running (--auto merges once they pass)".to_owned());
            }
        }
    }
    match &pr.review_decision {
        // Missing: no review policy applies to the PR.
        Reported::Known(ReviewDecision::Approved) | Reported::Missing => {}
        Reported::Known(ReviewDecision::ChangesRequested) => {
            blockers.push("has changes requested".to_owned());
        }
        // The viewer's own approval, about to be submitted, may satisfy it.
        Reported::Known(ReviewDecision::ReviewRequired) => {
            if mode == MergeMode::Now && !should_approve(pr) {
                blockers.push("is still awaiting review".to_owned());
            }
        }
        // Deliberate: a decision GitHub adds later must not let a merge through.
        Reported::Unrecognised(decision) => {
            blockers.push(format!(
                "has a review decision this version doesn't know ({decision})"
            ));
        }
    }
    if mode == MergeMode::Now {
        merge_state_blocker(pr, &mut blockers);
    }
    blockers
}

/// GitHub's own verdict, for a merge now.
///
/// Deliberate: unlike every other axis, an unknown state passes. The branch
/// rules are GitHub's to enforce, so a wrong guess can only cost a refused
/// merge, never a bad one; this blocker exists to keep a batch from
/// stopping halfway on a PR `gh pr merge` would refuse. `BLOCKED` is named
/// only when nothing above explains it already (failing checks, a missing
/// review), and not when the viewer's approval, about to be submitted, may
/// be what lifts it: then the merge goes to GitHub, which decides with the
/// approval in, and refuses it if a status is missing too. A missing
/// decision counts here: a ruleset can require a review that GitHub's
/// `reviewDecision` does not report.
fn merge_state_blocker(pr: &PullRequest, blockers: &mut Vec<String>) {
    let approval_may_unblock = should_approve(pr)
        && matches!(
            pr.review_decision,
            Reported::Known(ReviewDecision::ReviewRequired) | Reported::Missing
        );
    match pr.merge_state {
        Reported::Known(MergeStateStatus::Behind) => blockers.push(
            "is behind its base branch, which the branch rules require it to be up to date with \
             (gh pr update-branch brings it up)"
                .to_owned(),
        ),
        Reported::Known(MergeStateStatus::Blocked)
            if blockers.is_empty() && !approval_may_unblock =>
        {
            blockers.push(
                "is blocked by the branch rules (a required status or review may be missing)"
                    .to_owned(),
            );
        }
        Reported::Known(
            MergeStateStatus::Blocked
            | MergeStateStatus::Clean
            | MergeStateStatus::Dirty
            | MergeStateStatus::Draft
            | MergeStateStatus::HasHooks
            | MergeStateStatus::Unknown
            | MergeStateStatus::Unstable,
        )
        | Reported::Unrecognised(_)
        | Reported::Missing => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pr::Role;
    use crate::pr::testing::{my_review, oid, pr, roles};

    /// A PR that passes preflight outright unless a test says otherwise.
    fn clean() -> PullRequest {
        PullRequest {
            state: Reported::Known(PrState::Open),
            review_decision: Reported::Known(ReviewDecision::Approved),
            mergeable: Reported::Known(Mergeable::Mergeable),
            merge_state: Reported::Known(MergeStateStatus::Clean),
            checks: Checks::Success,
            head: oid("cafe"),
            ..pr()
        }
    }

    fn in_state(state: MergeStateStatus, pr: PullRequest) -> PullRequest {
        PullRequest {
            merge_state: Reported::Known(state),
            ..pr
        }
    }

    const BLOCKED: &str =
        "is blocked by the branch rules (a required status or review may be missing)";
    const BEHIND: &str = "is behind its base branch, which the branch rules require it to be up to date with (gh pr update-branch brings it up)";

    #[test]
    fn blocked_by_the_branch_rules_blocks_a_merge_now() {
        // Approved and green, but GitHub still blocks it: my approval,
        // were it given, would change nothing.
        for pr in [clean(), authored(clean())] {
            let pr = in_state(MergeStateStatus::Blocked, pr);
            assert_eq!(merge_blockers(&pr, MergeMode::Now), [BLOCKED]);
            // --auto waits for the requirement, --admin bypasses it.
            assert!(merge_blockers(&pr, MergeMode::Auto).is_empty());
            assert!(merge_blockers(&pr, MergeMode::Admin).is_empty());
        }
    }

    #[test]
    fn blocked_goes_through_when_my_approval_may_lift_it() {
        let pr = in_state(
            MergeStateStatus::Blocked,
            decision(ReviewDecision::ReviewRequired),
        );
        assert!(should_approve(&pr));
        assert!(merge_blockers(&pr, MergeMode::Now).is_empty());
        // Already approved by me: still awaiting review, which explains
        // the block, so the merge state adds nothing.
        let approved = PullRequest {
            my_review: my_review(ReviewState::Approved, "cafe"),
            ..pr
        };
        assert_eq!(
            merge_blockers(&approved, MergeMode::Now),
            ["is still awaiting review"]
        );
    }

    #[test]
    fn blocked_goes_through_on_no_decision_when_my_approval_may_lift_it() {
        // A ruleset can require a review while GitHub reports no decision
        // at all (seen live on 2026-12-01).
        let pr = PullRequest {
            review_decision: Reported::Missing,
            ..in_state(MergeStateStatus::Blocked, clean())
        };
        assert!(should_approve(&pr));
        assert!(merge_blockers(&pr, MergeMode::Now).is_empty());
        // Already approved by me: my approval is not what it waits for.
        let approved = PullRequest {
            my_review: my_review(ReviewState::Approved, "cafe"),
            ..pr
        };
        assert_eq!(merge_blockers(&approved, MergeMode::Now), [BLOCKED]);
    }

    #[test]
    fn blocked_is_named_only_when_nothing_else_explains_it() {
        let failing = PullRequest {
            checks: Checks::Failure,
            ..in_state(MergeStateStatus::Blocked, clean())
        };
        assert_eq!(
            merge_blockers(&failing, MergeMode::Now),
            ["has failing checks"]
        );
        let behind_and_failing = PullRequest {
            checks: Checks::Failure,
            ..in_state(MergeStateStatus::Behind, clean())
        };
        assert_eq!(
            merge_blockers(&behind_and_failing, MergeMode::Now),
            ["has failing checks", BEHIND]
        );
    }

    #[test]
    fn behind_blocks_a_merge_now() {
        let pr = in_state(MergeStateStatus::Behind, clean());
        assert_eq!(merge_blockers(&pr, MergeMode::Now), [BEHIND]);
        assert!(merge_blockers(&pr, MergeMode::Auto).is_empty());
        assert!(merge_blockers(&pr, MergeMode::Admin).is_empty());
        // My approval cannot bring the branch up to date.
        let awaiting_me = in_state(
            MergeStateStatus::Behind,
            decision(ReviewDecision::ReviewRequired),
        );
        assert!(should_approve(&awaiting_me));
        assert_eq!(merge_blockers(&awaiting_me, MergeMode::Now), [BEHIND]);
    }

    #[test]
    fn an_unknown_merge_state_is_left_to_github() {
        for state in [
            Reported::Known(MergeStateStatus::Unknown),
            Reported::Unrecognised("QUEUED".to_owned()),
            Reported::Missing,
        ] {
            let pr = PullRequest {
                merge_state: state.clone(),
                ..clean()
            };
            assert!(merge_blockers(&pr, MergeMode::Now).is_empty(), "{state:?}");
        }
    }

    fn decision(decision: ReviewDecision) -> PullRequest {
        PullRequest {
            review_decision: Reported::Known(decision),
            ..clean()
        }
    }

    fn authored(pr: PullRequest) -> PullRequest {
        PullRequest {
            roles: roles(&[Role::Author]),
            ..pr
        }
    }

    const MODES: [MergeMode; 3] = [MergeMode::Now, MergeMode::Admin, MergeMode::Auto];

    #[test]
    fn approves_someone_elses_unreviewed_pr() {
        assert!(should_approve(&clean()));
    }

    #[test]
    fn own_pr_is_never_approved() {
        assert!(!should_approve(&authored(clean())));
    }

    #[test]
    fn standing_approval_is_not_repeated() {
        let pr = PullRequest {
            my_review: my_review(ReviewState::Approved, ""),
            ..clean()
        };
        assert!(!should_approve(&pr));
    }

    #[test]
    fn non_approving_review_is_superseded() {
        for state in [
            ReviewState::Dismissed,
            ReviewState::Commented,
            ReviewState::ChangesRequested,
        ] {
            let pr = PullRequest {
                my_review: my_review(state, ""),
                ..clean()
            };
            assert!(should_approve(&pr), "{state:?}");
        }
    }

    #[test]
    fn clean_pr_has_no_blockers() {
        assert!(merge_blockers(&clean(), MergeMode::Now).is_empty());
    }

    #[test]
    fn no_checks_configured_is_fine() {
        let pr = PullRequest {
            checks: Checks::NoneConfigured,
            ..clean()
        };
        assert!(merge_blockers(&pr, MergeMode::Now).is_empty());
    }

    #[test]
    fn no_review_requirement_is_fine() {
        let pr = PullRequest {
            review_decision: Reported::Missing,
            ..clean()
        };
        assert!(merge_blockers(&pr, MergeMode::Now).is_empty());
    }

    #[test]
    fn always_blocking() {
        let cases: Vec<(PullRequest, &str)> = vec![
            (
                PullRequest {
                    state: Reported::Known(PrState::Merged),
                    ..clean()
                },
                "is merged",
            ),
            (
                PullRequest {
                    state: Reported::Known(PrState::Closed),
                    ..clean()
                },
                "is closed",
            ),
            (
                PullRequest {
                    state: Reported::Missing,
                    ..clean()
                },
                "unknown state",
            ),
            (
                PullRequest {
                    state: Reported::Unrecognised("LOCKED".to_owned()),
                    ..clean()
                },
                "is locked",
            ),
            (
                PullRequest {
                    is_draft: true,
                    ..clean()
                },
                "is a draft",
            ),
            (
                PullRequest {
                    mergeable: Reported::Known(Mergeable::Conflicting),
                    ..clean()
                },
                "merge conflicts",
            ),
            (
                PullRequest {
                    mergeable: Reported::Known(Mergeable::Unknown),
                    ..clean()
                },
                "unknown mergeability",
            ),
            (
                PullRequest {
                    mergeable: Reported::Missing,
                    ..clean()
                },
                "unknown mergeability",
            ),
            (
                PullRequest {
                    head: None,
                    ..clean()
                },
                "no known head commit",
            ),
            (
                PullRequest {
                    stacked: true,
                    ..clean()
                },
                "stacked on another open PR",
            ),
        ];
        for mode in MODES {
            for (pr, phrase) in &cases {
                let blockers = merge_blockers(pr, mode);
                assert!(
                    blockers.iter().any(|b| b.contains(phrase)),
                    "{mode:?} {phrase}: {blockers:?}"
                );
            }
        }
    }

    #[test]
    fn blockers_accumulate() {
        let pr = PullRequest {
            is_draft: true,
            mergeable: Reported::Known(Mergeable::Conflicting),
            ..clean()
        };
        assert_eq!(merge_blockers(&pr, MergeMode::Now).len(), 2);
    }

    #[test]
    fn failing_checks_block() {
        let pr = PullRequest {
            checks: Checks::Failure,
            ..clean()
        };
        assert_eq!(merge_blockers(&pr, MergeMode::Now), ["has failing checks"]);
    }

    #[test]
    fn pending_checks_block_and_point_at_auto() {
        let pr = PullRequest {
            checks: Checks::Pending,
            ..clean()
        };
        let blockers = merge_blockers(&pr, MergeMode::Now);
        assert_eq!(blockers.len(), 1);
        assert!(blockers[0].contains("still running") && blockers[0].contains("--auto"));
    }

    #[test]
    fn auto_and_admin_leave_checks_to_github() {
        for checks in [Checks::Failure, Checks::Pending] {
            let pr = PullRequest { checks, ..clean() };
            assert!(
                merge_blockers(&pr, MergeMode::Auto).is_empty(),
                "{checks:?}"
            );
            assert!(
                merge_blockers(&pr, MergeMode::Admin).is_empty(),
                "{checks:?}"
            );
        }
    }

    #[test]
    fn changes_requested_blocks_even_with_auto() {
        // A human objected; auto-merge must not be armed over their head.
        let pr = decision(ReviewDecision::ChangesRequested);
        assert_eq!(
            merge_blockers(&pr, MergeMode::Now),
            ["has changes requested"]
        );
        assert_eq!(
            merge_blockers(&pr, MergeMode::Auto),
            ["has changes requested"]
        );
    }

    #[test]
    fn admin_bypasses_changes_requested() {
        assert!(
            merge_blockers(
                &decision(ReviewDecision::ChangesRequested),
                MergeMode::Admin
            )
            .is_empty()
        );
    }

    #[test]
    fn review_required_passes_when_the_viewer_will_approve() {
        assert!(
            merge_blockers(&decision(ReviewDecision::ReviewRequired), MergeMode::Now).is_empty()
        );
    }

    #[test]
    fn review_required_blocks_own_pr() {
        let pr = authored(decision(ReviewDecision::ReviewRequired));
        assert_eq!(
            merge_blockers(&pr, MergeMode::Now),
            ["is still awaiting review"]
        );
    }

    #[test]
    fn review_required_blocks_when_already_approved_by_viewer() {
        // The viewer's approval is already counted and it wasn't enough.
        let pr = PullRequest {
            my_review: my_review(ReviewState::Approved, ""),
            ..decision(ReviewDecision::ReviewRequired)
        };
        assert_eq!(
            merge_blockers(&pr, MergeMode::Now),
            ["is still awaiting review"]
        );
    }

    #[test]
    fn auto_and_admin_wait_for_or_bypass_review() {
        let pr = authored(decision(ReviewDecision::ReviewRequired));
        assert!(merge_blockers(&pr, MergeMode::Auto).is_empty());
        assert!(merge_blockers(&pr, MergeMode::Admin).is_empty());
    }

    #[test]
    fn unrecognised_review_decision_blocks_unless_admin() {
        // Never merge on uncertain data.
        let pr = PullRequest {
            review_decision: Reported::Unrecognised("QUEUED".to_owned()),
            ..clean()
        };
        assert_eq!(
            merge_blockers(&pr, MergeMode::Now),
            ["has a review decision this version doesn't know (QUEUED)"]
        );
        assert_eq!(merge_blockers(&pr, MergeMode::Auto).len(), 1);
        assert!(merge_blockers(&pr, MergeMode::Admin).is_empty());
    }
}
