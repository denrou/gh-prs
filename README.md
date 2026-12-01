# gh-prs

A simple CLI that lists the GitHub pull requests you need to act on — and
merges the ones that are ready — powered by the `gh` CLI. No TUI — just
readable, colored, grouped output.

By default it shows only the PRs that need your attention:

- **Needs your review** — PRs where your review is requested and still needed:
  once the PR is approved (mergeable without you) it is hidden unless you are
  personally on the requested-reviewers list (not just through a team), and it
  is also hidden while changes are requested (the author is reworking it).
  Drafts are excluded (not ready for review), as are conflicting PRs (a review
  would be staled by the rebase). A PR also resurfaces here when your previous
  review was dismissed.
- **New commits since your review** — PRs you already reviewed (approved,
  requested changes, left a review comment, or had your review dismissed by a
  push) whose head commit is no longer the one you reviewed — new commits or
  a rebase the author forgot to re-request review for; the case that is
  otherwise easy to miss. Hidden while the PR is conflicting (more commits
  are coming anyway). A PR never appears both here and in **Needs your
  review**: whenever it qualifies there (e.g. a re-request after a
  comment-only review), that section wins; a re-request after your
  still-standing approval keeps it here.
- **Ready to ship** — PRs you created that are approved, with CI green (or no
  checks) and no conflicts. A stacked PR — one whose base branch is itself the
  head of another open PR — is held back: merging it now would fold it into
  the parent PR instead of shipping it. It appears here once the parent
  merges and GitHub retargets it to the default branch; in the meantime the
  explicit views (`-c`/`-a`) still list it. GitHub must also agree the merge
  would go through; when it doesn't, the PR is in the next section instead.
- **Approved but GitHub blocks the merge** — PRs you created that are
  approved, green and conflict-free, yet GitHub would refuse to merge now.
  The usual cause is a required status that was never set: GitHub lists only
  the checks that reported, so CI reads green while the branch rules wait for
  one more. Each row says why, as GitHub does: `blocked` (a required status,
  deployment or the like is missing), `behind` (the branch must be updated
  first), or `unknown` (GitHub is still working it out; it settles within a
  minute).
- **CI failed** — PRs you created where a check is failing.
- **Conflicts to resolve** — PRs you created that have merge conflicts,
  drafts included (the base moved underneath your draft; resolving early is
  cheaper than later).
- **Unresolved comments — reply or resolve** — PRs you created with an
  unresolved review thread where someone else has the last word: feedback
  waiting on your answer. Threads you replied to last don't count — the ball
  is back in the reviewer's court — so the PR drops out as soon as you've
  answered (or resolved) everything, and resurfaces if a reviewer follows up.
- **Waiting on review — time to nudge** — PRs you created that are still
  awaiting review and have gone quiet longer than the staleness threshold
  (3 days by default). There's nothing for _you_ to do — the code is fine, CI
  is green, no conflicts — but it has been sitting long enough that pinging the
  reviewers is warranted. Any new activity (a comment, a review, a commit)
  resets the clock, so it won't nag while there's discussion; merging the base
  branch into the PR doesn't, nor does editing its title or labels, so a PR
  that only keeps up with its base still comes up. A rebase does reset it,
  since nothing cheap tells it apart from new work. A PR GitHub still labels
  "changes requested" shows up here too, once you've pushed past every
  outstanding review and a reviewer is on the hook again — GitHub leaves that
  label in place until someone reviews afresh, so without this the PR would
  stay invisible no matter how long it waited. Change the threshold with
  `--stale-after 5d` or the `stale_after` config setting; set it to `null` in
  the config to turn the nudge off entirely, or set `skip_weekends` to count
  only working days.
- **Drafts gone quiet — finish or mark ready** — draft PRs you created that
  have gone quiet longer than the same staleness threshold, on the same
  clock. A fresh draft
  is deliberately parked work-in-progress and stays out of the way (failing
  CI included — red checks are expected while iterating), but one that has
  gone quiet is probably forgotten: finish it, mark it ready, or close it.
  Shares the **Waiting on review** threshold and off switch.

PRs an [`adopt` rule](#configuration) hands you, say a bot's dependency
bumps in a repository you maintain, count as yours in **Ready to ship**,
**CI failed**, **Conflicts to resolve** and **Unresolved comments**, once no
review of yours is pending on them: while one is, they stay under **Needs
your review** or **New commits since your review**. They never get the two
nudges, since the only person to nudge would be you: one still waiting on a
review, with nothing else wrong, is under **Needs your review** whether or
not anyone requested you. In a repository without a review policy, your own
approval is what makes one ready to ship.

## Prerequisites

- [GitHub CLI](https://cli.github.com/) (`gh`) installed and authenticated (`gh auth login`)

## Install

With [Homebrew](https://brew.sh/):

```bash
brew tap denrou/tap
brew trust denrou/tap
brew install denrou/tap/gh-prs
```

The formula installs the binary of the latest
[release](https://github.com/denrou/gh-prs/releases): macOS on Apple Silicon
and Linux on x86_64, the two targets the release builds. Elsewhere, build it
from the repository with a Rust toolchain:

```bash
cargo install --locked --git https://github.com/denrou/gh-prs.git gh-prs
```

Coming from the Python version (0.18.1 and earlier, on PyPI), the config,
snooze and hide files carry over as they are:

- **Homebrew on Apple Silicon or x86_64 Linux:** `brew upgrade` moves to the
  binary, then `brew autoremove` drops the Python it no longer needs.
- **Homebrew elsewhere (an Intel Mac, arm64 Linux):** there is no binary for
  you, so `brew uninstall gh-prs`, then build it with `cargo install` as
  above.
- **uv:** `uv tool uninstall gh-prs`, then install it one of the ways above.

### As a `gh` alias

```bash
gh alias set --shell prs 'gh-prs "$@"'
```

The `"$@"` matters: a shell alias receives only the arguments its expansion
names, so without it `gh prs -c` would quietly run the default view. Then
simply run:

```bash
gh prs
```

## Usage

```bash
gh prs              # PRs that need your attention (default)
gh prs -c/--created # every open PR you created or adopted (alias: --me)
gh prs -r/--review  # every PR awaiting your review
gh prs -a/--all     # every PR you are involved with
gh prs --json       # the selected view as JSON (for scripting and status bars)
gh prs --no-color   # disable colored output
gh prs -f/--follow  # keep the view on screen, refreshed every minute (Ctrl-C to quit)
gh prs -r -f 30s    # …any view, at another interval (at least 10s)

gh prs snooze 123           # hide a PR (of the current repo) until it changes
gh prs snooze 123 -R o/r    # …of another repo (owner/repo)
gh prs snooze 12 34 --for 3d  # …several at once, for a fixed window (12h, 3d, 1w)
gh prs unsnooze 123         # remove a PR's snooze
gh prs snooze               # with no arguments: list snoozed PRs
gh prs snooze --prune       # forget snoozed PRs that are closed or merged

gh prs hide 123             # hide a PR for good (a teammate has the review covered)
gh prs unhide 123           # bring it back
gh prs hide                 # with no arguments: list hidden PRs
gh prs hide --prune         # forget hidden PRs that are closed or merged

gh prs merge 123            # approve (if it isn't yours) and squash-merge a PR
gh prs merge 12 34 -R o/r   # …several, in order, in another repo
gh prs merge 123 --auto     # …or enable auto-merge and let GitHub finish
gh prs merge 123 --admin    # …or bypass branch protection (as gh pr merge --admin)

gh prs --stale-after 5d  # flag your PRs (review-waiting or draft) quiet this long
```

`--json` lists the PRs the table would show: in the default view, the ones
that need you, after mute rules, hides and snoozes; with `-c`, `-r` or `-a`,
every PR of that view. A status bar counts them with `gh prs --json | jq
length` and can list them in a menu from the same call. It exits non-zero
when fetching fails, so a script can tell "no PRs" apart from "the lookup
broke". Each search stops at the 100 most recently updated PRs, with a
warning on stderr, so past that neither the list nor its count is complete.

`--follow` redraws the view in place, in the terminal's alternate screen, like
`watch`. The interval runs from the end of one refresh to the start of the
next. A failed refresh keeps the last table on screen under the error and
waits twice as long before the next try, up to 10 minutes. Snoozes and hides
made in another terminal show at the next refresh; a change to `config.json`
needs a restart. A refresh costs a few points of the 5,000 GraphQL points an
hour GitHub gives your account, shared with every other `gh` command, hence
the 10s floor.

### Snoozing

Sometimes a PR legitimately needs _someone's_ attention but not yours — say a
dependency bump routed to you through a team when a teammate is the natural
reviewer. `gh prs snooze <pr>...` hides one or more PRs from the default
attention view; `gh prs snooze` with no arguments lists what's currently
snoozed, and `gh prs unsnooze <pr>...` brings a PR back early. Reference a PR
the way `gh` does: a bare number, scoped by `-R/--repo owner/repo` (or the
repository of the current directory when omitted), or a full URL. Bare numbers
are resolved through `gh`, so Enterprise hosts work too.

A snooze is tied to the PR's state at snooze time: its head commit _and_ the
reasons it needs your attention. By default it lasts until that state
changes — new commits landing, or those reasons changing (say a review lands
and a PR that was waiting is now yours to merge) — and the PR then resurfaces
with a warning and the snooze is dropped. You acknowledge a specific state,
never future work; "wake me when something happens" needs no expiry. Bear in
mind what that means for a review request: nothing moves on such a PR until
you act, so an open-ended snooze keeps it out of sight until the author pushes
or pings you — the "N snoozed PR(s) hidden" line is your reminder.

`--for 12h`/`3d`/`1w` adds a deadline: the PR also comes back when the window
elapses, whichever comes first. Days and weeks are counted on the calendar and
end at local midnight: `--for 1d` at noon, or at 7 a.m., brings the PR back on
your first look tomorrow, and `--for 3d` on the morning three days from now.
Hours stay an exact span — `--for 4h` means four hours.

Because its reasons are the only thing besides the head that can lift an
open-ended snooze, the PR must be in your attention view when you snooze it
(and the view must be readable); otherwise the command tells you so and
suggests `--for`, which snoozes on head and window alone. The attention view
prints how many snoozed PRs it withheld on stderr — hiding is visible, never
silent. Explicit views (`-c`/`-r`/`-a`), and their `--json`, ignore snoozes
entirely.

Snoozes are stored locally in `~/.config/gh-prs/snooze.json` (honors
`$XDG_CONFIG_HOME`); they never touch the PR on GitHub. An open-ended snooze
has no expiry, so `gh prs snooze --prune` forgets the snoozed PRs that have
since been closed or merged — the same housekeeping as `hide --prune`.

### Hiding

A snooze acknowledges one state of a PR; sometimes the decision
is final — you were requested on a PR a teammate is already reviewing, and
every push would otherwise bring it back. `gh prs hide <pr>...` takes it
out of the attention view until you say otherwise: new commits, a rebase, a
review landing, nothing on the PR side lifts a hide. `gh prs unhide <pr>...`
brings it back, `gh prs hide` with no arguments lists what's hidden, and
`gh prs hide --prune` forgets the hidden PRs that have since been closed or
merged (they never show anyway, so this is housekeeping, not a chore).
PR references work exactly as for snoozing.

Hiding is the one place the tool takes your word over the PR's state, so
keep it for PRs you have decided are not yours to act on: a hidden PR stays
hidden even if someone re-requests your review. As with snoozes, the
attention view says how many hidden PRs it withheld, and explicit views and
their `--json` are unaffected. The store is
`~/.config/gh-prs/hidden.json`.

### Merging

`gh prs merge <pr>...` closes the loop the attention view opens: it
squash-merges each PR and deletes its branch, approving it first when you are
allowed to (you didn't author it) and haven't already. PRs are referenced the
same way as for snoozing — a bare number scoped by `-R/--repo` or the current
directory, or a full URL — and are handled in the order given.

Because a merge can't be undone, every PR is checked _before_ anything is
merged, and a single problem aborts the whole batch with nothing done: the PR
must be open, not a draft, free of conflicts (and GitHub must have finished
computing that — a PR pushed seconds ago is refused, retry shortly), have a
known head commit, and not be stacked on another open PR (merging would fold
it into the parent instead of shipping it). Checks must be green or absent,
and the review decision must not stand in the way: approved, not required, or
required on a PR your own approval is about to satisfy. Nor must GitHub's own
verdict: a PR it reports blocked by the branch rules (a required status never
set, say) or behind its base is refused, unless your approval may be what it
is waiting for. Once the batch is
under way, the first merge that fails stops it, and the PRs left untouched are
listed so you can rerun with just those. Each merge is pinned to the head
commit that was checked, so a push landing in between makes GitHub refuse it
rather than merging something you didn't look at.

Two flags relax the checks the way `gh pr merge` itself does. `--auto` enables
auto-merge instead of merging now, so running or failing checks, a pending
review requirement and the branch rules are left to GitHub to wait on (a
required status nobody ever sets keeps it waiting, and so does a branch behind
its base until someone updates it; the PR stays under
**Approved but GitHub blocks the merge** meanwhile); a standing "changes
requested" review still blocks. `--admin` uses administrator privileges to
bypass branch protection, so checks, the review decision and GitHub's verdict
are not preflighted at all. Neither lifts the unconditional checks above, and they
can't be combined.

This is the one subcommand that writes to GitHub — it runs `gh pr review
--approve` and `gh pr merge --squash --delete-branch` on your behalf, nothing
else.

### Configuration

Settings live in `~/.config/gh-prs/config.json` (honors `$XDG_CONFIG_HOME`),
separate from the snooze store. It's optional — every setting has a default.
Two keys tune the **Waiting on review** and **Drafts gone quiet** nudges, a
third silences review requests you never intend to answer, and a fourth
hands you PRs you didn't write:

```json
{
  "stale_after": "5d",
  "skip_weekends": true,
  "mute": [
    {
      "author": "centreon-renovate",
      "unless_labels": ["S-Python"],
      "repos": ["centreon/centreon-pulse"]
    }
  ],
  "adopt": [{ "author": "renovate", "repos": ["acme/widgets", "acme/gadgets"] }]
}
```

`stale_after` is the silence threshold. It accepts the same duration syntax as
`--for`/`--stale-after` (`12h`, `3d`, `1w`), or `null` to disable both nudges.
The `--stale-after` flag overrides the file for a single run. As with snoozes,
days are counted on the calendar: with `3d`, a PR last touched on Monday is
flagged from Thursday morning, whatever the hour on Monday, so the day's
nudges are all there when you start instead of trickling in through the
afternoon. A threshold in hours (`72h`) stays an exact span.

`skip_weekends` (default `false`) leaves Saturdays and Sundays out, in your
machine's timezone, so a PR pushed on Friday isn't flagged on Monday for a
weekend nobody spent reviewing. It applies to snoozes too: `--for 1d` on a
Friday brings the PR back on Monday morning. It also makes `1w` five days
rather than seven, which keeps it a same-weekday anniversary: a Thursday PR is
nudged the following Thursday, not the Monday after.

`mute` is a list of rules, each naming a PR `author` and, optionally, the
`unless_labels` that exempt a PR from it and the `repos` (`owner/name`) it
applies to. The example reads "in centreon-pulse, hide centreon-renovate's
PRs unless they carry S-Python" — the shape of a bot whose dependency bumps
land on your whole team while only one stack is yours. Leave `repos` out and
the rule applies everywhere; list repositories and the same bot stays visible
in the ones you maintain. `repos` scopes a rule _in_ rather than _out_ on
purpose: a misspelt repository makes the rule match nothing, so the PRs show
instead of a repository you meant to keep going quiet. Where a snooze
silences one state of one PR, a mute rule silences a kind of PR for good.
Muted PRs drop out of the default view and its `--json`; a dim line on stderr
says how many were withheld, and `gh prs -r` (like `-a`) still lists them, so
nothing disappears without a trace. Logins, labels and
repositories match case-insensitively. Use the author login as GitHub's API
reports it — a GitHub App is its slug without the `[bot]` suffix; `gh prs -r
--json` prints the `author`, `labels` and `repo` the tool sees. Your own PRs
are never muted, whatever the rules say.

`adopt` is the converse: a list of rules, each naming a PR `author` and the
`repos` (`owner/name`) where that author's PRs are yours to ship. The example
reads "Renovate's PRs in widgets and gadgets are mine": once you approve
one, your review is no longer requested, and without the rule it would drop
out of sight until someone else merged it. An adopted PR is treated as one
you created (see the sections above): it shows in `-c` (and `-a` and the
default view), where it is searched for alongside your own, and `--json`
marks it `"adopted": true` (its `roles` are empty when only that search
found it). `repos` is required: a rule without it would adopt the author's
PRs everywhere, so it is rejected, and a misspelt repository adopts nothing.
So does a renamed one, without a word (GitHub's search does not follow a
rename): after adding or changing a rule, `gh prs -c` shows what it adopts.
The author is matched as for `mute` (the API's login, a GitHub App without
`[bot]`, case-insensitively), and the search finds it whether it is a user
or an App. When a mute rule and an adopt rule match the same PR, adopt wins:
it shows. `gh prs merge` treats an adopted PR as anyone else's, approving it
first if you haven't.

An unreadable or invalid config only warns and falls back to the defaults
(3-day calendar threshold, no mute or adopt rules), so a typo never breaks
the tool — and a broken `mute` list hides nothing rather than guessing which
rules you meant. That holds for any bad rule: a broken `adopt` rule (say an
author copied with its `[bot]` suffix) drops the mute rules and the
staleness settings too, and the warning names the rule at fault.

## gh issues

The same idea for issues, from the same repository: one place for the open
issues that are yours to look at, powered by the `gh` CLI. It only reads
GitHub.

It finds the issues in repositories you own, and those you created, are
assigned or commented on, wherever they live. What needs you comes first,
then the whole backlog grouped by repository:

- **A decision for you** — an issue in a repository you own carries the
  `needs-decision` label, whoever opened it and whoever spoke last: the label
  says the move is yours, which the comments cannot when a script asks you
  questions under your own login. It stays here until the label is removed.
- **Waiting for your reply** — someone else spoke last on an issue you
  opened, commented on or are assigned.
- **New in your repositories** — someone opened an issue in a repository you
  own, you have not answered and nobody has taken it.
- **Assigned to you** — someone else's issue handed to you, when no reply is
  owed.

Your own quiet backlog (issues you opened, with nobody answering and no
decision asked) needs nothing, and is only listed.

It comes with `gh-prs`: the Homebrew formula installs both binaries (from
0.20.0 on), and so does the release archive. Elsewhere, build it from the
repository:

```bash
cargo install --locked --git https://github.com/denrou/gh-prs.git gh-issues
```

Then add the alias:

```bash
gh alias set --shell issues 'gh-issues "$@"'
```

```bash
gh issues                      # what needs you, then the backlog by repository
gh issues --attention          # only what needs you
gh issues --count              # how many need you (for status bars)
gh issues -c                   # only the issues you created
gh issues -o                   # only the issues in repositories you own
gh issues -R owner/repo        # only that repository (a bare name matches any owner; repeat for several)
gh issues -l deferred          # only the issues carrying that label (repeat to require several)
gh issues --json               # raw JSON, with each issue's roles and why it needs you
```

The filters combine, and narrow `--attention`, `--count` and `--json` too.
On a failure `--count` prints no number and exits 1, so an error never reads
as zero. There is no `-a` for `--attention`: in `gh prs` it widens to
everything.
