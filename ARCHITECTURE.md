# Architecture

How gh-prs is put together and what it promises, for a first read of the code. README.md says what the tool does; CLAUDE.md says how it is worked on. This file is the functional spec: the conformance scenarios check it, and a change of behaviour updates it in the same pull request.

## Shape

A Cargo workspace: two tools, `crates/gh-prs` (this document) and
`crates/gh-issues` (its own `ARCHITECTURE.md`, next to its code), and what
they share, `crates/gh-common` and `crates/gh-conformance` (the conformance
harness, see Testing). `gh-common` is the plumbing both tools use as is, and
knows nothing about pull requests or issues:

- **`gh.rs`** — Running `gh`: the `Runner` trait (run `gh` with these
  arguments, return status, stdout, stderr), the real `GhCli` runner with
  its 60 s timeout, `GhError`, `graphql()` (the validated envelope),
  `gather()` (the bounded parallel fan-out), `search_ids()` (one page of a
  search, as node ids), `nodes_by_id()` (the batched lookup) and `flags()`.
- **`store.rs`** — JSON file I/O shared by the machine-managed stores:
  `store_path()` (per tool), `read_json()` (missing file → `None`, every
  other failure an error for the caller to wrap), `write_json()`
  (write-then-rename, sorted keys, 2-space indent), `format_timestamp()`.
  Shape validation stays with each store.
- **`duration.rs`** — Pure calendar arithmetic: the `Duration` value
  (`amount` + `Unit`, hours or days) that `parse_duration()` returns, its
  `until()` deadline, and `add_days()`, the working-day step. No I/O.
- **`table.rs`** — The borderless tables: `Cell`, `print_table()` with its
  `Layout` (which columns give way on a narrow screen), `truncate()`,
  `header()`.
- **`ui.rs`** — Terminal output: styles, width, spinner, hyperlinks, the
  standard messages, and `strip_control_characters()` for text from GitHub.

From here on this document is about `crates/gh-prs`, and the paths are
relative to it: a library crate plus a thin binary (`src/main.rs`: argv → `cli::run` → exit
code). A module moves to `gh-common` once a second tool uses it unchanged,
not before: the snooze, hide and mute stores stay here until then, and so do
the type model and the parsing rules below, which gh-issues follows but
does not share as code. The Python version (0.18.1 and earlier, on PyPI) was ported module by
module and removed once the Rust one had run in its place. The store files,
the `--json` fields and the commands stayed identical, so nothing migrates;
the few deliberate differences are an unrecognised review decision blocking
a merge, an unrecognised review state counting as submitted for
**new-commits**, the removed snooze flags failing without a hint, and
`--json` never styled.

- **`pr.rs`** — `PullRequest` and the type model the fail-safe rules rest on
  (see Type model below): `Reported<T>`, `Mergeable`, `MergeStateStatus`,
  `ReviewDecision`, `ReviewState`, `Checks`, `Oid`, `Labels`, `Role`,
  `Reason`.
- **`attention.rs`** — Pure attention policy: `attention_reasons()`, the
  **stale** and **stale-draft** nudges (`Staleness`, `DEFAULT_STALE_AFTER`).
  No `gh` calls.
- **`gh/`** — What gh-prs asks of GitHub, through `gh_common::gh` and the
  user's existing `gh auth` session, with no state of its own:
  `queries.rs` the GraphQL text (`PR_FRAGMENT`); `parse.rs` the raw serde
  types and `to_pull_request()`; `fetch.rs` `fetch_prs()`,
  `fetch_pr()`, `fetch_pr_head()`, `resolve_pr()`, `approve_pr()` and
  `merge_pr()`. `approve_pr()`/`merge_pr()` are the only functions in the
  codebase that write to GitHub.
- **`merge.rs`** — Pure merge policy for the `merge` subcommand:
  `merge_blockers()` (why a PR must not be merged now) and `should_approve()`
  (approve first?). No `gh` calls.
- **`mute.rs`** — Pure mute policy: `MuteRule` plus `is_muted()` /
  `split_muted()`, deciding which fetched PRs a config rule silences for good
  (a bot's bumps for a stack you don't own). No `gh` calls.
- **`adopt.rs`** — Pure adopt policy: `AdoptRule` (which cannot be built
  without repositories) plus `is_adopted()`, deciding which fetched PRs a
  config rule makes the viewer's own (a bot's bumps in a repository they
  maintain). No `gh` calls; `gh/fetch.rs` turns the rules into searches.
- **`store.rs`** — `store_path()` for gh-prs's own directory; the I/O is
  `gh_common::store`.
- **`snooze.rs`** — Local per-PR snooze store (`{PR url: {oid, until,
reasons}}` JSON at `$XDG_CONFIG_HOME/gh-prs/snooze.json`):
  `load_snoozes()`, `save_snoozes()`, `split_snoozed()`,
  `normalize_pr_url()`. No `gh` calls. Errors are `SnoozeError`.
- **`hide.rs`** — Local per-PR hide store (`{PR url: {since}}` JSON at
  `$XDG_CONFIG_HOME/gh-prs/hidden.json`): the user's standing decision that
  a PR is not theirs, lifted only by `unhide`. Same shape as `snooze.rs`;
  errors are `HideError`.
- **`config.rs`** — Human-authored settings (`{stale_after, skip_weekends,
mute, adopt}` JSON at `$XDG_CONFIG_HOME/gh-prs/config.json`), kept separate from
  the machine-managed snooze store so a hand-edit can't corrupt snooze state.
  Reuses `parse_duration()` and owns `week_days()`, the working-week rule;
  parses `mute` rules into `MuteRule` and `adopt` rules into `AdoptRule`;
  missing file → defaults; errors are `ConfigError`.
- **`cli/`** — Command-line interface: `args.rs` (clap definitions),
  `mod.rs` (dispatch, settings, ref resolution, `prune_closed()`), `view.rs`
  (the attention and list views; mute → hide → snooze), `render.rs` (tables
  and `--json`), `follow.rs` (`--follow`: the interval, the backoff and the
  alternate screen), and one file
  per subcommand family (`snooze.rs`, `hide.rs`, `merge.rs`).

## Type model

Every fail-safe rule below is about unknown values, so the rule is:

> An unknown is a value, not a default. It is collapsed into a known value
> while parsing only when every consumer agrees on which way to collapse it.
> Otherwise it is carried to the policy code, and the `match` there decides.

- **Collapsed at parse time, because every consumer agrees:** `checks` (an
  unrecognised or missing rollup state, or a missing `commits` block, becomes
  `Pending`; no rollup at all on the head commit is `NoneConfigured`), `stacked` (an unknown
  count becomes `true`), `unresolved_feedback` (one consumer), `last_activity`
  (one consumer, the stale nudges: the timeline reduced to one date, `None`
  when anything in it is unknown).
- **Carried to the policy code:** `mergeable` (**ready** wants positive
  evidence, while **review** keeps `UNKNOWN` visible), `merge_state`
  (**ready** wants positive evidence, while the merge preflight blocks only
  on a state gh refuses), `review_decision`
  (see Merging), `labels` (only the mute rules can say what an incomplete
  list means), and the standing changes-requested reviews (only the stale
  nudge reads them, and it inverts the usual fail direction).

`Reported<T>` is a GitHub enum value as received: `Known(T)`,
`Unrecognised(String)` (kept verbatim for `--json`), or `Missing`. An
unrecognised value is also reported once per value through the fetch's
warning callback: the contract with GitHub changed, and the code should
catch up. `Oid` is never empty (an empty oid parses as `None`). `Role` and
`Reason` declare their variants in the alphabetical order of their names,
so a `BTreeSet`'s order is the sorted order the stores and `--json` use; a
test pins it. The section display order is a separate constant
(`render::SECTIONS`).

The snooze invariant ("an open-ended snooze carries reasons") is a type,
`Snooze::OpenEnded { oid, reasons }` versus `Snooze::Windowed { oid, until,
reasons: Option<_> }`, read from JSON by `Snooze::from_json`, where `until`
must be present (`null` or a string; a missing key is corruption) and an
open-ended entry without reasons fails to load. `until` stays raw text, because an unparseable
value means "expired, show the PR", not "corrupt store". Stored reasons stay
strings rather than `Reason`: a name this version doesn't know simply
doesn't match, so the snooze lapses and the PR shows.

Guardrails in the workspace `Cargo.toml`, which every crate inherits: `clippy::wildcard_enum_match_arm` is denied (a
`_ =>` arm on our own enums would quietly cancel the exhaustiveness the
model relies on; on other crates' enums, such as `serde_json::Value`, the
accessor methods are simpler than listing every variant), and so are
`unwrap_used`/`expect_used` outside tests: bad input must surface as an
error message, never a panic.

## Parsing GitHub responses

Two layers in `gh/parse.rs`. Serde reads a node into raw structs that
mirror the GraphQL shape: every nullable or omittable field is an `Option`
(absent reads as `None`), and every connection's nodes an
`Option<Vec<Option<_>>>`, so a null list and null nodes both survive as
unknowns. Then `to_pull_request()`, a pure function and the target of the
parse tests, applies the fail-safe rules. A field with the wrong JSON type
(say `totalCount: "3"`) is a serde error and fails the whole fetch with
`GhError`, deliberately: GitHub's schema is typed, so a type change means
the contract with `gh` changed, and we want to hear about it rather than
run on assumptions that no longer hold.

## Seams for tests

- **`gh`:** the `Runner` trait. Unit tests pass a closure returning canned
  output; the conformance suite puts a fake `gh` on `PATH`.
- **Clock and time zone:** functions take `now: Timestamp` and
  `tz: &TimeZone`; only the CLI reads the system clock and
  `TimeZone::system()`. Tests pass `TimeZone::get("Europe/Paris")` for DST
  cases, from jiff's bundled tz database (`tzdb-bundle-always`, a
  dev-dependency feature), so they don't depend on the machine.
- **Config home:** paths come from `XDG_CONFIG_HOME` and `HOME`, which the
  conformance suite points at a temporary directory.

## Testing

Unit tests live next to the code (`#[cfg(test)]`). The conformance suite
(`tests/conformance/`) is black-box, and its harness is shared:
`crates/gh-conformance` runs a tool's scenarios and is the fake `gh` (the
runner, the search answers, the injected failures), while each tool's
`tests/conformance/fake_gh.rs` holds what only it asks of GitHub. Each
scenario directory holds a
`scenario.json` (argv, environment, viewer login, search results per
qualifier, GraphQL nodes by id, PR lookups and `pr view` answers, injected
failures, initial stores) and an `expected/` (exit code, stdout, stderr,
the stores afterwards, and the log of write calls `gh` received). The fake
`gh` is the test binary itself, symlinked as `gh` into a temporary `PATH`;
it answers by meaning (a search for this qualifier, these ids, this URL),
not by argument bytes, so it doesn't depend on batching or ordering.

Comparison is exact for exit codes, the stores (as parsed JSON), `--json`
and the write-call log (which matters most for `merge`: the exact
`--match-head-commit` oid, and that nothing was called when the preflight
aborted). Stdout and stderr compare with whitespace collapsed, because
column spacing and wrapping are not part of the contract; read-only `gh`
calls are not compared. There is no clock injection in the binary:
scenarios date PRs in 2001 (always stale, window elapsed) or 2099 (fresh,
window open), and anything that depends on the exact current time is a unit
test with `now` passed in.

## Loading (id searches, then batched hydration)

`fetch_prs()` runs in two parallel phases. First, one
`gh api graphql` search per qualifier (`author`, `review-requested`,
`reviewed-by`, `assignee`, `involves`), and one per adopted author and
repository when the qualifiers include `author` (see Adopting), returns node
ids only, plus the viewer's login and `issueCount`. Then the union of ids — each PR once,
however many searches matched it — is hydrated by `hydrate()`
(`nodes(ids:)`) in batches of `HYDRATE_BATCH` (15): review decision,
mergeability, CI rollup state, `latestReviews`, `latestOpinionatedReviews`,
`reviewRequests`, `reviewThreads` (resolution state plus each thread's last
commenter), `timelineItems` (the last ten events the stale clock reads). The split exists because GitHub answers HTTP 502 to any request
running past ~10s, and a single hydrated 50-PR search reached it (seen on
`involves` and `reviewed-by`); batches of 15 take 2–5s. Both phases go
through `gather()`: `MAX_PARALLEL` (8) workers on `std::thread::scope`
pull the tasks, every error is collected, and any failure fails the whole
fetch with the errors sorted into one message. Results come back in
submission order, so the stable sort on `updated_at` breaks ties the same
way on every run. No async runtime: a run is a few dozen requests at most (24 for
the default view, about 40 for `-a`). `reviewThreads` is gated by an
`@include($withThreads)` directive and fetched only for PRs the `author`
search or an adopted search matched, because hydrating each thread's last comment is the one
measurably expensive fragment field (~+1s on `involves`, ~+3% on `author`;
`isResolved` alone costs nothing) and only the owner-only **unresolved**
reason reads it. `timelineItems` rides on the same gate, since only the
authored-only stale nudges read it; it measured within run-to-run noise
(hydrating 12 authored PRs: 3.0–3.9 s without it, 2.9–3.4 s with 10 or 20
events). A PR deleted between the two phases (a null node, which GitHub reports
with a `NOT_FOUND` error that `nodes_by_id()` forgives) or positively
closed/merged is dropped: the searches only match open PRs.
Each PR's reasons come from the pure `attention_reasons()`.

Performance notes (measured once; exact figures drift, the ratios hold):

- GitHub executes aliased search blocks _sequentially_ within one GraphQL
  request — that's why each qualifier gets its own parallel request (cost =
  slowest search, not the sum).
- GitHub also throttles concurrent searches per token; `-a` is bounded by
  `involves:@me`, the slowest search by far.
- Node _hydration_ dominates search cost, not the search itself — a
  count-only `issueCount` query is roughly an order of magnitude faster than
  a hydrated one (0.6s versus 7–10s for 50 PRs; ~2.5s fixed plus ~0.1s per
  PR), which is why the searches return ids only. `--count` used it for
  `-c` and `-r` until the flag went (2026-12-01): the status bar polls the
  attention view, which hydrates anyway, and nothing else called it. About a third of the search hits overlap across
  qualifiers, which the one-lookup-per-PR union saves; `-a` went from 8–12s
  to ~5s.
- Each search is capped at `SEARCH_LIMIT` (100) nodes; searches are
  `sort:updated-desc`, so truncation keeps the most recently updated PRs, and
  when `issueCount` exceeds the cap `fetch_prs()` reports the truncation
  through its `on_warning` callback (the CLI prints it to stderr). A count
  taken from `--json` stops there too, deliberately: the exact `issueCount`
  went with `--count`, and past 100 PRs the exact figure changes nothing.

## Error handling

"Error" must never look like "nothing to do" (critical for `--json` in status
bars). All `gh` failures are a `GhError` — including per-qualifier search
and per-batch lookup failures (partial results would silently hide PRs),
subprocess timeouts (60 s, `wait-timeout` kills `gh`), any deviation from
the expected GraphQL response envelope (validated in `graphql()`,
`search()` and `hydrate()`), and a field of the wrong JSON type (see
Parsing). The same fail-safe direction applies
to per-PR fields: unknown CI states map to `Pending`, and "ready" requires a
positive `MERGEABLE` (GitHub reports `UNKNOWN` while recomputing
mergeability). The CLI prints errors to stderr and exits `1` (`2` for a
usage error, from clap or the CLI's own checks: a subcommand with view
flags, `snooze --for` without refs, `--prune` with refs). Ctrl-C is the default SIGINT, which the shell
reports as `130`; the stores are safe either way, since they are written
through a rename.

One error type per domain (`GhError`, `SnoozeError`, `HideError`,
`ConfigError`, `DurationError`, each a message, through `thiserror`), kept
apart on purpose: whether a failure degrades (the view warns and shows
more) or is fatal (a subcommand must not overwrite a store it couldn't
read) depends on which store failed and where, and separate types make
every call site spell that out. No `anyhow`, which would erase that.

## Attention logic (`attention.rs`)

A non-draft PR needs attention when any of these hold:

- **review** — your review is requested (or your prior review was dismissed)
  and you have no active approval / changes-requested. Hidden when: the PR is
  conflicting (a review would be staled by the rebase); the overall decision
  is `CHANGES_REQUESTED` (author is reworking it); or it's `APPROVED` —
  mergeable without you — unless you are personally on the
  requested-reviewers list (`review_requested_explicitly`, i.e. requested as
  a User, not through a Team).
- **new-commits** — you reviewed someone else's PR (`APPROVED`,
  `CHANGES_REQUESTED`, `COMMENTED`, or `DISMISSED` — the latter for repos
  that auto-dismiss stale reviews on push — or a state this version doesn't
  recognise, which counts as submitted) and the head oid no longer
  matches the oid your review was submitted against (`latestReviews.commit`
  vs `headRefOid`) — new commits or a rebase the author forgot to re-request
  review for. Commit identity is compared, not `committedDate`: committer
  timestamps are mutable metadata. A missing oid on either side counts as
  "moved" (unknown must never read as "nothing to do"); only both-missing
  stays quiet. Hidden when: the PR is conflicting (more commits are coming);
  the **review** reason already fired (no double listing); or you authored
  the PR (a comment review on your own PR must not self-flag). Surfaced by
  the `reviewed-by:@me` search in the default view — review requests
  disappear once fulfilled, so these PRs match no other attention qualifier.
  When the `latestReviews` 50-node cap hides your review on a `reviewed-by`
  PR, `fetch_prs` reports the contradiction through `on_warning` instead of
  silently skipping the PR. A missing review warns only when the page came
  back full or without nodes: the search also matches a PR where you only
  replied in someone else's review thread, a `COMMENTED` review that
  `latestReviews` leaves out, and that reply has no reviewed commit to
  compare against. A review of yours that came back without a state warns
  whatever the page, since **new-commits** cannot fire on it.
- **ready** — you authored it, it's `APPROVED`, CI is green (or none), it's
  not conflicting, and it's not **stacked**. A stacked PR is one whose base
  branch is itself the head of another open PR: GitHub reports it `MERGEABLE`
  (the merge into the base _branch_ is clean), but merging would fold it into
  the parent PR rather than ship it. Detection is
  `baseRef.associatedPullRequests(states: OPEN).totalCount` in the search
  fragment — that connection only matches PRs whose _head_ is the ref
  (verified live: a default branch with many open PRs targeting it returns
  0), so ordinary PRs targeting maintenance branches stay eligible. An
  unknown count reads as stacked (positive evidence required, like
  `MERGEABLE`). A suppressed stacked PR shows no reason at all — nothing is
  actionable on it and the parent PR carries its own reasons — and resurfaces
  as **ready** when the parent merges and GitHub retargets it to the default
  branch; explicit views (`-c`/`-a`/`--json`) still list it. Being stacked
  gates only **ready**: **conflict**, **ci-failed**, and reviewer-side
  reasons are per-PR concerns and still fire. Last, GitHub must say the merge
  would go through: `mergeStateStatus` `CLEAN`, `HAS_HOOKS` or `UNSTABLE`
  (mergeable, with a non-required status not passing). Anything else turns
  **ready** into **blocked**, below.
- **blocked** — everything **ready** asks holds, but GitHub's merge state
  does not let the merge through. The case it exists for: a required status
  that was never set (one a tool posts, say), which `statusCheckRollup` does
  not list, so the rollup reads green while GitHub reports `BLOCKED` and
  `gh pr merge` refuses. `BEHIND` (the branch rules want the head up to date)
  lands here too, and so do `UNKNOWN` (still computing, usually for a moment)
  and a missing or unrecognised state: positive evidence for **ready**, but
  in sight rather than in no section. The row shows the state lowercased, as
  the next step differs (set the status, update the branch, wait). Only an
  approved PR gets here, so the other `BLOCKED` causes, a missing review
  above all, never do; what is left is a required status, deployment or
  conversation resolution, signed commits and the like.
- **ci-failed** — you authored it and a check is failing.
- **conflict** — you authored it and it has merge conflicts (independent of
  `ci-failed`; a PR can have both).
- **unresolved** — you authored it and some unresolved review thread's last
  comment is someone else's: feedback still owed an answer. A thread you
  replied to last is disregarded (the ball is back in the reviewer's court) —
  that carve-out demands positive evidence, so an unknown last commenter
  (deleted account, missing comments block) still counts as feedback, and a
  missing `isResolved` reads as unresolved; only a missing `reviewThreads`
  block stays quiet (no evidence any thread exists — flagging would fabricate
  the reason on every PR). Fires independently of **conflict**/**ci-failed**
  and alongside **ready** (merging over an open question is the author's
  call); as an actionable reason it suppresses **stale**. When the
  `reviewThreads` 50-node cap comes back full on an authored PR without the
  reason firing, a hidden thread could carry unanswered feedback —
  `fetch_prs` reports it through `on_warning` instead of guessing. Thread
  data rides only on the `author` search (see the loading section), which is
  also the only search that can grant the `author` role this reason requires.
- **stale** — a soft nudge: you authored it, it's still awaiting review
  (`awaiting_review`), nothing else actionable fired (no
  `ready`/`ci-failed`/`conflict`/`unresolved`), and it has gone quiet (its
  last activity, below) longer than the staleness threshold — time to ping the reviewers. The
  threshold is `DEFAULT_STALE_AFTER` (3 days), overridable via `config.json`'s
  `stale_after` or the `--stale-after` flag, counted in calendar days (or
  working days when `skip_weekends` is set; see Configuration). Disabled entirely without a
  `Staleness` clock (config `stale_after: null`, or a caller passing `None`:
  `attention_reasons(pr, None)` never returns it). The **stale** family is the one place that **inverts** the house
  fail-safe — `Staleness::is_stale` for the age, `changes_requested_addressed` for the
  carve-out below — because a nudge is additive and non-actionable:
  defaulting an unknown to "stale" would fabricate a reason on a PR that may
  be perfectly fresh, or genuinely the author's to rework.

  The clock is `last_activity`, not `updatedAt`: GitHub bumps `updatedAt` on
  every event, an "update branch" merge of the base included, so a PR that
  only followed its base never went stale, and GitHub has no "updated, merges
  excluded". `to_pull_request()` rebuilds it from the last ten timeline
  events of the kinds that count (commits, reviews, comments, force pushes,
  ready for review, review requests, reopening, conversion to draft; a thread
  reply arrives as a `COMMENTED` review, and a review still pending is dated
  by its `createdAt`) as the newest one that is not a
  commit with two parents or more, floored at `createdAt`, since the first
  commits usually predate the PR. A window of merges and nothing else says
  only that the activity is older than its oldest merge, so that bound stands
  in: stale once it is past the threshold, quiet before. A missing block, a
  null node or an undated event makes the clock unknown, which stays quiet; a
  commit of unknown parentage counts as activity. Known limits: a rebase
  still resets the clock (the rewritten commits carry fresh committer dates,
  and nothing cheap tells a rebase from an amend, so the quiet direction
  wins); a label or title edit no longer does, deliberately, as neither is
  reviewer activity; a commit counts from its committer date, not from its
  push; any merge commit is skipped, not only one of the base (a merge of
  another branch, a conflict resolved in GitHub's editor), since the parent
  count is all the timeline tells; and an event counts whoever made it, so a
  bot commenting or reviewing on every push still resets the clock, as it
  did `updatedAt`. The tables' date column stays `updatedAt`.

  "Awaiting review" means not yet `APPROVED` (that's waiting to merge, not a
  reviewer nudge) and not a `CHANGES_REQUESTED` you are still reworking — with
  one carve-out. GitHub keeps reporting `CHANGES_REQUESTED` long after the
  author has answered it: the decision clears only when a reviewer submits a
  new _opinionated_ review (a comment-review doesn't unseat it) or someone
  dismisses theirs, so a re-requested reviewer who never comes back leaves it
  stuck there indefinitely. The ball counts as back in the reviewers' court
  when both hold: every standing changes-requested review is against a
  superseded commit (`changes_requested_addressed` — each entry in
  `changes_requested.commits` is a known oid ≠ `headRefOid`) _and_ a review request
  is pending (`has_pending_review_request`, user or team). That second half is
  deliberately weak: `reviewRequests` carries no timestamp, so a request
  pending since the PR opened can't be told apart from a fresh re-request — it
  means somebody is on the hook, not that the author handed the PR back.

  `changes_requested` comes from `latestOpinionatedReviews`, **not**
  `latestReviews`: GitHub documents the latter as the reviews "that are not
  also pending review", so re-requesting a reviewer drops their review from it
  entirely — exactly the state this carve-out has to recognize.
  `latestOpinionatedReviews` keeps each reviewer's most recent opinionated
  review across the re-request; it's normally the set `reviewDecision` is
  derived from, though the two can disagree (`reviewDecision` also answers to
  branch protection, and the connection isn't limited to writers). Every
  uncertainty reads as _not_ answered and keeps the nudge silent: no standing
  review in hand (nobody objects, the data is missing, or the cap hid them
  all), no `headRefOid`, or any review whose commit is unknown. So does the
  `first: 50` cap — `all()` over a truncated set is _weaker_ than over the
  whole one, so a hidden review could otherwise fabricate the nudge;
  `to_pull_request()` sets `changes_requested.truncated` whenever the
  connection comes back full with a standing review in hand (`REVIEW_PAGE_LIMIT`). `--json` prints an
  unknown commit as `""` and the truncation as one more `""` in
  `changesRequestedCommits`.

An adopted PR (see Adopting) counts as authored for **ready**, **ci-failed**,
**conflict** and **unresolved**, the owner reasons, but only once no reviewer
reason fired: while **review** or **new-commits** holds, the PR is a review
the viewer owes before it is theirs to ship, and it stays in that section
alone. A conflict hides **review**, as on anyone's PR, so a conflicting
adopted PR shows under **conflict** even while its review is requested. The
stale nudges never fire on it: the reviewer they would nudge is the viewer.
Where **stale** would sit on an authored PR (nothing else fired and it
awaits review), an adopted one without an active review of the viewer's
gets **review** at once, requested or not: a bot that requests nobody must
not leave its PR in no section. Without a review policy (a missing
decision), the viewer's own approval of the head counts for **ready** on an
adopted PR, so approving a bot's PR in such a repository is what ships it;
an authored PR keeps needing `APPROVED`. **new-commits** keeps firing on an
adopted PR (unlike on an authored one), since a bot pushing after the
viewer approved is exactly what a reviewer must see before the PR reads as
ready.

Drafts are deliberately parked WIP: **review**, **new-commits**, **ci-failed**
(red CI is expected while iterating), and **ready** never fire on them. Two
owned-draft reasons do (the second for authored drafts only):

- **conflict** — same meaning as above: the base moved underneath the draft,
  and resolving early is cheaper than later.
- **stale-draft** — the draft counterpart of **stale**: the draft has gone
  quiet (the same `last_activity` clock) past the same staleness threshold — likely
  forgotten; time to finish it, mark it ready, or close it. Fires regardless
  of any review decision on the draft (the nudge is about the parked draft,
  not about waiting on reviewers), is suppressed while the draft is
  conflicting (**conflict** takes precedence), and shares **stale**'s
  inverted fail direction (`Staleness::is_stale`) and its gating.

## Configuration (`config.rs`, applied in `cli/`)

User settings live in `$XDG_CONFIG_HOME/gh-prs/config.json`, separate from the
machine-managed `snooze.json` (opposite fail-safe needs; a hand-edit must not
be able to corrupt snooze state). Four keys. The first two tune the **stale**
and **stale-draft** nudges; the other two (`mute` and `adopt`) are covered in
their own sections below:

- `stale_after` — a duration string (`"3d"`, `"1w"`) parsed by
  `parse_duration()`, or `null` to disable both nudges.
- `skip_weekends` — `true` leaves Saturdays and Sundays out of that
  threshold and out of snooze windows. Anything but a JSON boolean is an
  error — `1` in particular, which a truthiness check would accept.

Both are read together (`cli::settings()`): the threshold means one thing in
calendar days and another in working days, so reading one without the other
would misjudge every age. The view and `snooze` read them, and they degrade
to defaults with an on-stderr warning on any error (the tool never writes the
file, so there is nothing to clobber). Resolution order for the threshold:
`--stale-after` flag → `config.json` → `DEFAULT_STALE_AFTER`. A bad flag value
is a hard error (explicit user input); a bad config file only warns.

Durations are read the way a person means them (`duration.rs`). Days and
weeks count days on the machine's local calendar and end at the local
midnight opening the target day — `Duration::until()` — so "snooze for a day"
at noon means "tomorrow morning", and "stale after 3 days" for a PR touched
Monday afternoon means "from Thursday". Midnight rather than a configurable
start-of-work hour: whatever time the user starts, the PR is waiting on the
first look of the morning, and no setting is needed. Hours (`12h`) stay an
exact span. Under `skip_weekends` days are working days (`add_days()`, a
closed form, so a PR open for years costs the same as one open for hours):
the first working day after a Friday _or_ a weekend is Monday. Hours under
`skip_weekends` differ by caller: a snooze takes them literally, while the
staleness clock stops over the weekend (`working_elapsed`, wall-clock, so
72 working hours after Thursday 10:00 is Tuesday 10:00 even across a DST
change). `week_days()` makes a `w` five days under `skip_weekends` — `"1w"`
stays a same-weekday anniversary — which is why `parse_duration` takes
`week_days` rather than owning the policy. Both `--stale-after` and
`snooze --for` are parsed with the config's own weekend policy, so a flag
overrides a value, never how a `w` is read. `parse_duration` caps every
duration at a century (`MAX_DAYS`), so no deadline can overflow a date.

Counting days bends two fail-safe rules, deliberately. For **stale**, the
deadline is the midnight opening the day, so the nudge comes up to a day
earlier than a 72-hour span would — bounded, and how a person counts days;
skipping weekends only ever pushes it later. For snoozes, a day-based window
is _at most_ 24 hours per day (it ends at the next midnight, not at the same
time tomorrow), so the PR usually comes back sooner; only `skip_weekends`
lengthens a window, by carrying a Friday "tomorrow" over to Monday — which is
what "tomorrow" means at work.

## Muting (`mute.rs`, `config.rs`, applied in `cli/view.rs`)

A snooze silences one state of one PR; a mute rule silences a _kind_ of PR
for good — the motivating case is a Renovate app whose Helm bumps request
review from a whole team because branch protection demands a team review,
while only the Python bumps are the viewer's to look at. Rules live in
`config.json`:

```json
"mute": [
  {
    "author": "centreon-renovate",
    "unless_labels": ["S-Python"],
    "repos": ["centreon/centreon-pulse"]
  }
]
```

A rule matches when the PR's author login equals `author`, the PR's
repository (`nameWithOwner`) is in `repos` when the rule lists any, and none
of `unless_labels` is on the PR (all compared case-folded — GitHub treats
logins, repository names and label names as case-insensitive). `author` is
mandatory, `unless_labels` and `repos` optional; any other key is a
`ConfigError` (a misspelt `unless_label` would otherwise silently make an
exempting rule unconditional), a `repos` entry without a `/` is one too (it
can never equal a `nameWithOwner`, so the rule would silently match nothing),
and one bad rule disables the whole list — a partial rule set would hide a
different set of PRs than the one the user wrote down. The GraphQL login of
a GitHub App is its slug without the REST API's `[bot]` suffix (`gh prs -r
--json` prints `author`, `labels` and `repo` as the tool sees them).

`repos` scopes a rule _in_ rather than _out_ (no `unless_repos`) because a
mute hides: a misspelt repository in an allowlist makes the rule match
nothing and the PRs show, whereas a misspelt exemption would silently hide
the repository the user maintains. The intended shape for "hide the bot
everywhere except where I'm the maintainer" is therefore one rule per
repository (or per group of repositories) where it should be muted. Unlike
labels, the repository is an identity field and always known, so the check
needs no completeness evidence.

Muting hides, so it follows the snooze store's fail-safe direction: positive
evidence only. `to_pull_request()` reads `labels(first: 20)`
(`LABEL_PAGE_LIMIT`, pinned by a test like the review cap) into
`Labels::Complete` only when the block is present, its nodes are all
well-formed, and the count is below the cap; anything else is
`Labels::Partial`. An `unless_labels` exemption can be ruled out only on a
complete list — otherwise a hidden label might be the
exempting one and the PR shows; an unconditional rule (no `unless_labels`)
needs no label evidence and mutes on the author alone. A PR the viewer owns,
authored or adopted, is never muted, whatever the rules say: the owner
reasons are the actionable ones and mute rules are about other people's
review requests. So when an adopt rule and a mute rule match the same PR,
adopt wins: showing is the safe direction.

Application mirrors snoozing: only the attention view (table and `--json`)
consults the rules; `-c`/`-r`/`-a` stay exact. `split_muted`
runs _before_ `split_hidden` and `split_snoozed`, so a lingering snooze on a
now-muted PR does not inflate the "snoozed hidden" line, and the view prints a dim
"N PR(s) muted by config" on stderr counting only muted PRs that would have
needed attention. The rules ride on the same `settings()` read as the
staleness settings, so a broken config warns once and yields no rules —
hiding nothing.

## Adopting (`adopt.rs`, `config.rs`, applied in `gh/fetch.rs`)

An adopt rule is the converse of a mute: it makes a kind of PR the viewer
did not write their own. The motivating case is a dependency bot in a
repository the viewer maintains, whose PRs nobody else merges: once the
viewer has approved one, their review is no longer requested, and without
the rule the PR drops out of every section. Rules live in `config.json`:

```json
"adopt": [{ "author": "renovate", "repos": ["acme/widgets", "acme/gadgets"] }]
```

A rule matches when the PR's author login equals `author` and its
repository is in `repos`, both compared case-folded, and the viewer did not
author the PR (an authored PR is the viewer's already, so `adopted` stays
false on it). Both keys are mandatory; any other key is a `ConfigError`
(`unless_labels` included: a label exemption would hide, and adopting has
no use for one yet). `repos` is mandatory because the rule is a search: a
rule without it would search the author's PRs everywhere and adopt them
all, so `AdoptRule::new()` returns `None` without repositories and the
config rejects the rule. As with mute rules, one bad rule disables the
whole file, with the warning naming it, and a misspelt repository adopts
nothing. So does a renamed one, and here the silence costs: the search does
not follow a rename (verified live), so the bot's PRs drop out of sight
again until the rule is updated, with nothing said. Checking each
repository would cost a request on every run and every `--follow` refresh,
for a case the rule's author fixes once; `gh prs -c` lists what a rule
adopts. The names go into a search, so they are checked to be names GitHub
could have issued: a login of letters, digits, `-` and `_` (the REST API's
`[bot]` suffix would find the PRs and then match none of them), and
`owner/name` with nothing a search would read as another qualifier.

`fetch_prs()` takes the rules in every view, and marks `adopted` on every
PR one matches, so `adopted` does not depend on the view. The reasons can:
in `-r`, which runs no adopted search, an adopted PR is hydrated without
threads, so **unresolved** stays quiet there, as it does in any view on a
PR whose threads were not fetched.
The searches run only when the view's qualifiers include `author`: the
default view, `-c` and `-a`, the views listing the viewer's own PRs. There
is one search per author and repository,
`author:<login> author:app/<login> repo:<owner/name>`: GitHub's `author:`
matches a user's PRs and `author:app/` a GitHub App's, the GraphQL login a
rule names cannot tell which it is, and GitHub ORs repeated `author:`
qualifiers (verified live: the plain form finds nothing for an App, and
the form that does not apply finds nothing without an error). One search
per repository keeps each query far from GitHub's 256-character limit,
whatever a rule lists. Their PRs are hydrated with threads, like authored
ones, since **unresolved** reads them; a PR only they found and no rule
matches (GitHub answering with another author or repository than it was
asked, which nothing observed so far does) is left out with a warning,
since listing it would explain nothing. Such a PR has no search role, so its
`roles` are empty in `--json`, where `adopted` is the field that says it is
the viewer's.

The snooze capture fetches with the same rules, so a snoozed adopted PR's
reasons match the view's. `fetch_pr()`, the merge preflight's lookup, takes
no rules: `gh prs merge` approves and merges an adopted PR as anyone else's
(it is not authored, so it is approved first when the viewer has not).

## Snoozing (`snooze.rs`, applied in `cli/`)

`gh prs snooze <pr>...` records each PR's head oid, the PR's
`attention_reasons` at snooze time (a sorted list, captured by fetching the
attention view once), and — only with `--for 12h/3d/1w`, counted as
described under Configuration — an expiry timestamp; the default attention
view (table and `--json`) then hides the PR while _all_ hold: head
unchanged, reason set unchanged, and the window (if any) still open. Without
`--for` the snooze is open-ended: "wake me when something changes", lifted
only by a push or a change of status. The reason check is what lets a PR
snoozed while waiting for review resurface once it's reviewed and becomes
yours to merge, even though its head never moved — and it is the only thing
besides the head that can lift an open-ended snooze, which is why that form
_requires_ the reasons: the PR must be in the attention view (a PR that
isn't is a per-ref failure, with a hint to pass `--for`) and the capture
fetch must succeed (a failure aborts the command rather than degrading).
With `--for` the window is a fallback, so there the capture stays
best-effort — omitted with a warning when the PR isn't in the view or the
fetch fails. The invariant is structural: `Snooze::OpenEnded` cannot exist
without reasons, and `load_snoozes` refuses an entry whose `until` is
`null` without them, so no path can hide a PR on its head alone for good. The same fail-safe direction as
everywhere else applies: an unknown oid, an uncomparable timestamp, a moved
head, a changed reason set, an elapsed window, or an unreadable store all
_show_ the PR (a corrupt store only warns on the view path, but is fatal for
the `snooze`/`unsnooze` subcommands, which must not clobber the file —
including the bare listing, which must not render a half-parsed store). A
_missing_ `until` key is corruption (`load_snoozes` rejects it, and an
unparseable `until` reads as elapsed in `Snooze::is_expired`), never "forever": only an explicit `null` means
open-ended, so a half-written entry cannot hide a PR indefinitely. Entries
written before reason-tracking (no `reasons` key) keep working on
head-and-window alone. Dead entries are pruned — with an on-stderr "snooze
expired" warning when the PR actually resurfaced — and the view reports how
many attention-worthy PRs it withheld. Explicit views (`-c`/`-r`/`-a`), in
a table or in `--json`, never consult the store — their output stays exact.
Entries whose PR no longer appears in any search are kept while their window
is open (the PR may be closed _or_ merely beyond the 100-node cap; deleting
on absence would lose live snoozes) and pruned quietly once it elapses. An
open-ended entry has no window to elapse, so like a hide it would accumulate
for closed and merged PRs: `gh prs snooze --prune` is the explicit,
network-bound clean-up, sharing `hide --prune`'s implementation
(`prune_closed()`) and rules — drop only on positive evidence that the PR is
no longer `OPEN`, keep and report anything that can't be inspected, reject
PR arguments.

Snoozing is exposed as subcommands, matching `gh`'s verb style
(`gh pr close`): `gh prs snooze <pr>...` and `gh prs unsnooze <pr>...`, with
the bare `gh prs snooze` listing the store (like `git branch`; `--for`
without refs is rejected — it means a forgotten ref, not a listing request).
The pre-subcommand flags (`--snooze`/`--unsnooze`/`--snoozed`) are plain
usage errors (exit `2`), and combining a subcommand with the view flags
(`-c`/`-r`/`-a`, `--json`, `--stale-after`) is rejected rather
than silently ignored. Each subcommand takes one or more PR references,
following `gh`'s own conventions: a bare number (`123`) or a full URL. A
bare number is scoped by `-R/--repo owner/repo`, or — when that's omitted —
the repository of the current directory. Bare numbers are resolved through
`resolve_pr()` (a `gh pr view` call), so their canonical URL and host
come straight from `gh` and enterprise instances work without host-specific
URL construction; a full URL is canonicalized offline by
`normalize_pr_url()` (keeping `snooze.rs` free of `gh` calls), so
`gh prs unsnooze <url>` needs no network. The old `owner/repo/123` /
`owner/repo#123` shorthand was removed in favor of a number plus `--repo`;
both forms now hard-error. References resolve independently: a bad or
not-snoozed one is reported to stderr and skipped while the rest are
applied, the store is written once, and a partial batch exits non-zero —
never clobbering the file.

## Hiding (`hide.rs`, applied in `cli/`)

`gh prs hide <pr>...` records the PR's URL and a `since` timestamp — nothing
else — and the default attention view (table and `--json`) withholds the
PR until `gh prs unhide <pr>...`. It exists for the case neither snoozing
nor muting covers: a review requested from the viewer _personally_ (so the
**review** reason keeps firing even once the PR is approved) that a teammate
is already handling. A snooze is pinned to the head oid and the reason set,
so every push resurfaces it; a mute rule is about an author, not one PR.
Where every other hide in the tool demands positive evidence from the PR, a
hide is the user's word alone, which is why it must be explicit and per-PR:
no head, no reasons, no expiry, and no PR-side event lifts it — including a
re-request of the viewer's review, since `reviewRequests` carries no
timestamp that could tell a fresh request from the one the user already
dismissed. The limitation is documented rather than guessed around.

Application order in the view is mute → hide → snooze, so a lingering
snooze on a hidden PR neither inflates the "snoozed hidden" line nor gets
pruned (the view never writes the hide store). The view prints a dim
"N hidden PR(s) withheld" on stderr counting only PRs that would have needed
attention; explicit views (`-c`/`-r`/`-a`) never consult the store. A corrupt store warns and hides nothing on the view path
but is fatal for the subcommands (same reasoning as snoozes: never clobber
the file, never render a half-parsed store).

A hide has no expiry, so entries for closed or merged PRs would accumulate.
They are harmless — the searches only return open PRs — so cleanup is the
explicit, network-bound `gh prs hide --prune`, which looks each entry up
with `fetch_pr()` and drops it only on positive evidence that the PR is no
longer `OPEN`; a lookup failure or an unknown state keeps the entry and is
reported. The view path pays nothing for it. `--prune` with PR arguments is
rejected (like `snooze --for` without refs: a forgotten intent, not a
request). Subcommand conventions follow snoozing exactly: bare `gh prs hide`
lists the store, references are a bare number scoped by `-R`/the current
repository or a full URL canonicalized offline (so `hide <url>` and
`unhide <url>` need no network), references resolve independently with a
partial batch exiting non-zero, and hiding an already hidden PR is a no-op
that keeps the original `since` rather than an error.

## Merging (`merge.rs`, `gh/`, applied in `cli/merge.rs`)

`gh prs merge <pr>...` is the tool's only write path to GitHub: per PR it runs
`gh pr review --approve` (when `should_approve`: the viewer is not the author
— GitHub rejects self-approval — and has no standing approval) and then
`gh pr merge --squash --delete-branch --match-head-commit <oid>`, with
`--admin` or `--auto` passed through (mutually exclusive, enforced by
clap). Refs follow the snooze conventions (bare number + `-R`, or URL;
duplicates collapse to one), resolved to a URL by `ref_to_url()`, then
inspected with `fetch_pr(url)` — a GraphQL `resource(url:)` lookup that
reuses `PR_FRAGMENT` so every field carries the exact semantics of a search
node (normalized `checks`, `stacked`, `my_review`, …), plus the
`state` field the fragment now carries; the `author` role is set from the
viewer login, no other roles or attention reasons. Enterprise hosts get
`--hostname` from the URL.

Because a merge is irreversible, the fail-safe direction is at its strictest
here: **never merge on uncertain data**. `merge_blockers` requires positive
evidence on every axis and the CLI runs in two phases:

1. **Preflight everything, then decide.** Every ref is resolved and checked;
   one unresolvable or blocked ref aborts the batch _before any write_ (a
   typo in the last ref must not leave the first ones merged). All problems
   are reported at once. Unconditional blockers, whatever the flags: state
   not `OPEN` (unknown included), draft, `mergeable` anything but a positive
   `MERGEABLE` (`CONFLICTING` and `UNKNOWN` alike), no `headRefOid`, or
   **stacked** — the check GitHub itself doesn't make (it reports a stacked
   PR mergeable) and the reason the preflight exists at all. Without flags,
   checks must be `Success` or `NoneConfigured` and `review_decision` must
   not block: `CHANGES_REQUESTED` always does; `REVIEW_REQUIRED` does unless
   the viewer's own imminent approval may satisfy it (`should_approve`); a
   decision this version doesn't recognise does too (a value GitHub adds
   later must not let a merge through), while a missing one passes (no
   review policy applies). The merge state must not be one `gh pr merge`
   refuses without a flag: `BEHIND` blocks, and so does `BLOCKED` when
   nothing above explains it already (failing checks, a missing review)
   and the viewer's imminent approval cannot be what lifts it
   (`should_approve` on a `REVIEW_REQUIRED` or missing decision: a ruleset
   can require a review that `reviewDecision` leaves null, seen live on
   2026-12-01). When it can, the
   merge goes to GitHub, which decides with the approval in: if a required
   status is missing as well, the approval lands and the merge is refused,
   stopping the batch there, as before the check existed. This axis
   deliberately inverts the rule above: an unknown, missing or
   unrecognised merge state passes, because the branch rules are GitHub's
   to enforce, so a wrong guess here can only cost a refused merge, never
   a bad one, and the blocker exists only to keep a batch from stopping
   halfway. `--auto`
   hands checks, a pending review requirement and the merge state to
   GitHub's auto-merge (it waits for them: for good if a required status
   never comes, and until someone updates a branch behind its base, which
   auto-merge does not do; the PR stays under **blocked** meanwhile) but
   keeps blocking on `CHANGES_REQUESTED` — a human objected — and on an unrecognised
   decision. `--admin` mirrors GitHub's administrator bypass: checks, the
   review decision and the merge state are not preflighted; the
   unconditional blockers still are (GitHub refuses drafts and conflicts
   even to admins, and stacking is about _where_ the merge lands, not
   permissions).
2. **Act in order, stop at the first failure.** Unlike snoozing (skip-and-
   continue is harmless there), an approve or merge failure stops the batch;
   the PRs not attempted are named so the user can rerun with just those.
   `--match-head-commit` pins each merge to the oid the preflight inspected,
   so a push landing in between makes GitHub refuse the merge instead of
   merging a state nobody looked at. `merge_pr` takes an `Oid`, which cannot
   be empty, and `cli/merge.rs` refuses a PR without a head before calling
   it (a blocker already covers it; this is the belt to that brace).

The bare `gh prs merge` (no refs) is a usage error today; merging every
**ready** PR from the attention view is the natural follow-up, but it needs a
confirmation step before it can ship.

## Following (`cli/follow.rs`, driven from `cli/view.rs`)

`--follow [INTERVAL]` (default 1m, floor 10s) reruns the view until Ctrl-C:
the same fetch, the same mute → hide → snooze, the same table, drawn as a
frame in the terminal's alternate screen under a status line. It refuses
`--json` (scripts poll on their own) and a stdout that is not
a terminal (exit `2`). The interval counts from the end of one fetch, so a
slow fetch never queues the next. A failed fetch only rewrites the status
line, so the last table stays on screen under the error, and the wait
doubles with each failure in a row, up to 10 minutes or the interval when
longer, so an outage or a rate limit is not hammered. Fetch warnings are
gathered and printed inside the frame, since a clear would wipe them.

The stores and the clock are read at every refresh (a snooze made in
another terminal shows at the next one, and PRs age into **stale** as the
hours pass); `config.json` is read once at start. Ctrl-C, SIGTERM and
SIGHUP leave the alternate screen and exit `130`, holding the stdout and
stderr locks so the loop cannot write on the main screen afterwards. The
cursor is never hidden, so an exit no handler catches (Ctrl-Z, SIGKILL)
leaves at most the alternate screen behind. A frame taller than the screen
scrolls its top off; nothing truncates it yet. The loop itself has no
conformance scenario, since it never ends: the interval, backoff and
formatting rules are unit tests, the refusals are scenarios.

## Notes

- The CLI, exit codes (`0` success, `1` failure or partial batch, `2` usage
  error), the store files and `--json` (field names, order, `""` for a
  missing value, sorted `roles` and `attentionReasons`, `adopted` after
  `roles`, `mergeStateStatus` after `mergeable`) are a contract with
  scripts and with the stores the Python versions wrote: change them
  deliberately, with a conformance scenario.
- `--json` is a scripting interface: plain UTF-8 JSON, never coloured, of
  the PRs the view's table shows (in the attention view, those that need
  attention once mutes, hides and snoozes are applied). It replaced
  `--count` (2026-12-01): a status bar counts with `jq length` and lists the
  PRs from the same call, and an error exits non-zero as before.
- Every query carrying `PR_FRAGMENT` sends the merge-info preview `Accept`
  header (`MERGE_INFO_PREVIEW`): `mergeStateStatus` sat behind it for
  years, github.com no longer needs it, an older Enterprise Server may, and
  `gh api` sends only `Accept: */*` of its own, so without it such a server
  would fail every view and the merge lookup.
- Tables are drawn by hand (`gh_common::table`, with gh-prs's columns and
  layout in `cli/render.rs`), with no layout crate: a
  title line with a count, then rows with no column headers or borders,
  left-aligned. On a narrow screen the title
  shrinks first (down to 20 columns), then the repository (down to 8), then
  the title again, each with an ellipsis; the other columns never shrink. Width is `COLUMNS`, else the terminal's, else 80. PR numbers are OSC 8
  hyperlinks. `anstream` strips colour and links off a terminal and honours
  `NO_COLOR`; `--no-color` forces that.
- GraphQL `statusCheckRollup.state` is normalized in `parse::checks()`;
  unknown future states map to `Pending` so "unrecognized" never counts as
  passing.
- PR titles are attacker-controlled: they are stripped of control characters
  at ingestion (`to_pull_request()`), which protects the terminal. Output is
  built from styled segments, so a title can never be read as markup. Keep
  the stripping when touching that path.
