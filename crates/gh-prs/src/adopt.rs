//! Adopt rules: other people's PRs that are yours to ship, declared once.
//!
//! The motivating case is a dependency bot in a repository you maintain:
//! nobody else merges its PRs, so once you have reviewed one it must not
//! drop out of sight. A PR an adopt rule matches is treated as one you
//! created (`ARCHITECTURE.md`, Adopting): it is searched for alongside your
//! own, and the owner reasons fire on it, the stale nudges excepted, since
//! the only person they could nudge is you. Rules are authored in
//! `config.json` (parsed by `config`); this module decides whether a fetched
//! PR matches one, and `gh::fetch` turns each rule into searches.
//!
//! Adopting shows, so a rule must be bounded: it cannot be built without
//! repositories, and a misspelt one adopts nothing rather than everything.

use std::collections::BTreeSet;

use crate::pr::PullRequest;

/// One rule, normalised to lowercase once: GitHub treats logins and
/// repository names case-insensitively.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdoptRule {
    /// The author login as GitHub's GraphQL reports it: a GitHub App is its
    /// slug, without the `[bot]` suffix the REST API adds.
    author: String,
    /// `owner/name` repositories the rule is confined to, never empty.
    repos: BTreeSet<String>,
}

impl AdoptRule {
    /// `None` without repositories: an unbounded rule would adopt the
    /// author's PRs everywhere, and the search for them would be unbounded
    /// too.
    #[must_use]
    pub fn new<'a>(author: &str, repos: impl IntoIterator<Item = &'a str>) -> Option<Self> {
        let repos: BTreeSet<String> = repos.into_iter().map(str::to_lowercase).collect();
        (!repos.is_empty()).then(|| Self {
            author: author.to_lowercase(),
            repos,
        })
    }

    #[must_use]
    pub fn author(&self) -> &str {
        &self.author
    }

    /// The repositories, sorted.
    pub fn repos(&self) -> impl Iterator<Item = &str> {
        self.repos.iter().map(String::as_str)
    }

    fn matches(&self, author: &str, repo: &str) -> bool {
        self.author == author && self.repos.contains(repo)
    }
}

/// Whether some rule makes this PR the viewer's. A PR the viewer authored
/// is theirs already, so it is never adopted.
#[must_use]
pub fn is_adopted(pr: &PullRequest, rules: &[AdoptRule]) -> bool {
    let Some(author) = pr.author.as_deref().filter(|a| !a.is_empty()) else {
        return false;
    };
    if pr.is_authored() {
        return false;
    }
    let (author, repo) = (author.to_lowercase(), pr.repo.to_lowercase());
    rules.iter().any(|rule| rule.matches(&author, &repo))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pr::Role;
    use crate::pr::testing::{pr, roles};

    /// A Renovate bump in acme/widgets.
    fn bump() -> PullRequest {
        PullRequest {
            author: Some("renovate".to_owned()),
            ..pr()
        }
    }

    fn renovate_in_widgets() -> AdoptRule {
        AdoptRule::new("renovate", ["acme/widgets"]).unwrap()
    }

    #[test]
    fn a_rule_needs_repositories() {
        assert_eq!(AdoptRule::new("renovate", []), None);
    }

    #[test]
    fn normalizes_case_once() {
        let rule = AdoptRule::new("Centreon-Renovate", ["Centreon/Neo", "acme/widgets"]).unwrap();
        assert_eq!(rule.author(), "centreon-renovate");
        assert_eq!(
            rule.repos().collect::<Vec<_>>(),
            ["acme/widgets", "centreon/neo"]
        );
    }

    #[test]
    fn no_rules_adopt_nothing() {
        assert!(!is_adopted(&bump(), &[]));
    }

    #[test]
    fn author_and_repo_adopt() {
        assert!(is_adopted(&bump(), &[renovate_in_widgets()]));
    }

    #[test]
    fn matching_is_case_insensitive() {
        let pr = PullRequest {
            author: Some("Renovate".to_owned()),
            repo: "Acme/Widgets".to_owned(),
            ..bump()
        };
        assert!(is_adopted(&pr, &[renovate_in_widgets()]));
    }

    #[test]
    fn another_repository_is_not_adopted() {
        let pr = PullRequest {
            repo: "acme/gadgets".to_owned(),
            ..bump()
        };
        assert!(!is_adopted(&pr, &[renovate_in_widgets()]));
    }

    #[test]
    fn another_author_is_not_adopted() {
        let pr = PullRequest {
            author: Some("octocat".to_owned()),
            ..bump()
        };
        assert!(!is_adopted(&pr, &[renovate_in_widgets()]));
    }

    #[test]
    fn missing_author_never_matches() {
        // A deleted account comes back as a null author.
        for author in [None, Some(String::new())] {
            let pr = PullRequest { author, ..bump() };
            assert!(!is_adopted(&pr, &[renovate_in_widgets()]));
        }
    }

    #[test]
    fn an_authored_pr_is_not_adopted() {
        let pr = PullRequest {
            author: Some("me".to_owned()),
            roles: roles(&[Role::Author]),
            ..pr()
        };
        assert!(!is_adopted(
            &pr,
            &[AdoptRule::new("me", ["acme/widgets"]).unwrap()]
        ));
    }

    #[test]
    fn any_matching_rule_suffices() {
        let rules = [
            AdoptRule::new("dependabot", ["acme/widgets"]).unwrap(),
            AdoptRule::new("renovate", ["acme/gadgets", "acme/widgets"]).unwrap(),
        ];
        assert!(is_adopted(&bump(), &rules));
    }
}
