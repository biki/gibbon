# Improvement plan

Status: **mostly done** (2026-12-15, branch `improvement-plan`). Written on
2026-12-15 from a review of version 0.5.0 (commit `f77a83d`). A heading
that ends in "done" names a finished item. Open: A4 needs the
screenshot run, and step 8 needs a new critique.

This file lists work on quality and on the interface. Ideas for new
features stay in `BACKLOG.md`.

## How the review was done

- Code: read with CodeGraph and `grep`. `cargo clippy --all-targets` was
  clean. Clippy `pedantic` and `nursery` were run once for a count.
- Interface: 25 captures of the release build on the demo repository of
  `scripts/screenshots/demo.py`, at 1200 × 760 and at 900 × 560 (the
  minimum window size). All views in dark. Changes, History, Agents and
  the cleanup dialog also in light. Changes and Agents also with
  "Interface text" 15. Not captured: Review in light, menus, tooltips,
  toasts, a conflict, a running fetch.
- The method is the design review of the Impeccable critique for a native
  app, with the 10 Nielsen heuristics. It is not the full critique: no
  persona walk, no cognitive load count, and no saved snapshot. The
  Impeccable detector reads web markup only, so it did not run.
- Each item says **checked** (seen in code or in a capture) or
  **inferred** (read from code, not reproduced).
- Nothing was measured for frame time. Gibbon has no profile switch
  (see A7).

## Part A: engineering

Order: smallest risk first.

### A1. CI for build, test, clippy and format (checked, small) — done

`.github/workflows/commits.yml` checks only commit subjects.
`release.yml` builds the bundle on a tag. No workflow runs `cargo`.

- Add a workflow on `pull_request` and on `push` to `main`, on a macOS
  runner: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
  `cargo test`.
- Cache `~/.cargo` and `target`.

### A2. Rules for agents in `CLAUDE.md` (checked, small) — done

`CLAUDE.md` has 28 lines. It does not describe the modules, and it has no
rules for check runs. Gibbon can reset, discard, delete branches, push
tags and remove worktrees.

- Add a "Layout" section: one line for each file of `src/` and `src/app/`.
- Add rules in the form "Never call … in tests or checks". Candidates:
  `git::discard`, `git::reset` with `Hard`, `git::delete_remote_branch`,
  `git::push*`, `github::*` calls that write, `clone::*` on a real remote.
  Tests use `temp_repo`.
- `GIBBON_DIALOG=clone` in a check run asks GitHub with your real
  account, also when `HOME` points to a test folder (`gh` reads its token
  from the Keychain). A capture of it shows your private repositories.
  Add a rule, or give the dialog demo data in check runs.
- Done: Add the interface rules that Part B makes (button roles, type
  steps, radius tokens).

### A3. Impeccable in the repository (checked, small) — done, with drafts

The dashboard has the skill and 5 agents under `.claude/` (its commit
`d9de27e`). Gibbon has no `.claude/` folder.

- Copy `.claude/skills/impeccable` and `.claude/agents/impeccable-*.md`.
  `biki/gibbon` is public: read the license of the skill before the
  commit, or keep `.claude/` out of Git.
- Run `/impeccable init` (writes `PRODUCT.md`) and `/impeccable document`
  (writes `DESIGN.md` from the code). Part B then has a written reference.

Result: the skill has `license: Apache 2.0` in its front matter but no
license file, so `.gitignore` keeps the copy out of Git.
`PRODUCT.md` and `DESIGN.md` are drafts from the code, written after
Part B, without the interview of the skill. They mark what needs a
confirmation.

### A4. Small corrections (checked, very small) — partly done

- Done: `src/app/mod.rs:2350`: the doc comment of `busy_spinner` is on
  `field`. Move it.
- `docs/screenshots` are from 2026-10-01. Version 0.4.0 changed the size
  of fields and buttons. Run `scripts/screenshots.sh` after Part B.

### A5. Window place on a second display (inferred, small) — done

`src/main.rs:213` keeps the saved window place only if a display
"intersects" it. In this GPUI version, `display.bounds()` has the origin
0, 0 for each display (`gpui-pre-macos-0.3.8/src/display.rs:108`). A saved
place with a negative x or y (a display to the left of or above the main
display) is rejected, and the window opens in the middle of the main
display. Seen once: a session with `x: -3300` opened on the main display.

- Port `session::Screen` and `session::restore` from the dashboard
  (`src/main.rs:175`, `src/session.rs`): store the display with the
  place, and open with `display_id`.
- Add `GIBBON_DISPLAY=<name>` for check runs, as `DASH_DISPLAY`
  (`wanted_display`, `display_named`). Document it in the table of UI
  checks in CONTRIBUTING.md.

### A6. Time limit and stop for network commands (inferred, medium) — done

`git` and `gh` run with `.output()` and no time limit (`src/git.rs:54`,
`src/github.rs:149`). While a command runs, `run_op` refuses each other
command (`src/app/mod.rs:1397`). A fetch that hangs can block the tab.
Not reproduced.

- Run fetch, pull, push and the `gh` reads as a child process with a
  handle. `src/clone.rs:167` already stops a clone with `SIGTERM` to the
  process group. Use that pattern.
- Show **Stop** beside the spinner of the tab (see B5).

### A7. Profile switch, then decide on `v_flex` (not measured, small) — done

`src/` has 54 uses of `v_flex()`. In the dashboard, nested flex columns
were slow, and `stack()` replaced them. Gibbon has no measurement.

- Add `GIBBON_PROFILE=1` like `DASH_PROFILE` (`src/app/profile.rs` in the
  dashboard): frame times for each view on a release build.
- Change code only where a view is above 5 ms for each frame.

Result (2026-12-15, release build, Apple Silicon, `GIBBON_PROFILE=1`):

| View | Demo repository, median frame / render / switch | Clone of a repository with 4954 commits |
|---|---|---|
| Changes | 0.92 / 1.79 / 4.37 ms | 0.59 / 0.74 / 1.03 ms |
| History | 1.12 / 2.37 / 5.51 ms | 0.87 / 2.04 / 3.77 ms |
| Activity | 0.96 / 1.79 / 3.52 ms | 0.58 / 0.63 / 0.82 ms |
| Agents | 0.94 / 1.92 / 2.55 ms | 0.56 / 0.59 / 0.71 ms |

"frame" renders one pane, "render" renders all panes, "switch" is the
first frame after a change of view. No steady frame is above 5 ms. Only
the one switch frame to History is at 5.5 ms. So `v_flex` stays.

### A8. gpui-kit upgrade (checked versions, effort unknown) — done

Gibbon uses gpui-kit 0.7.1. The dashboard uses 0.12.0. crates.io has
1.0.0. The crate has no changelog.

- First step: a trial build in a worktree. Record each compile error.
- `Cargo.toml` pins the tree-sitter grammars to the versions of the kit.
  They must move together.
- Do this before B, if B needs kit features (for example an overlay
  scrim). Else do it after B.

Result (2026-12-15): the upgrade to 1.0.0 was small. The new GPUI macros
need Rust 1.100.1 (`trim_prefix_suffix`), and tree-sitter moves to 0.27.
The grammars keep their versions. Two code changes: `open_window`
returns a task, and `ScrollWheelEvent` / `on_scroll_wheel` are now
`ScrollEvent` / `on_scroll`. Captures of six views matched the old build
except for times and the hover of the palette. Not checked: menus,
tooltips, drags, text input, and other behavior that needs the pointer.

### A9. Clippy pedantic, the part that pays (checked count, small) — done

About 20 findings can be worth a fix: `redundant_clone` (9) and
`needless_pass_by_value` (10). Ignore the rest. The 76 hits of
`needless_pass_by_ref_mut` are `cx` and `window` parameters of GPUI (8 of
8 in a sample). The others are style (178 long literals, 131 `Self`).

### A10. Split the two largest files (checked, medium) — done for `git.rs`

`src/git.rs` has 3527 lines and `src/app/mod.rs` has 2521 lines. Split
`git.rs` by topic (status, log, diff, branches, stash, worktrees,
reflog). Move the tests with their code. No change of behavior.

Result: `src/git/` has `mod.rs` (130 lines: running git) and ten topic
files of 114 to 563 lines, each with its tests, and `test_util.rs`. The
test count stayed at 108. `src/app/mod.rs` is not split: it holds the
state of a tab, and a split needs a design of its own.

### A11. Dashboard code that makes backlog items cheap — skipped (backlog, not plan work)

These are backlog items, not new findings.

- Notifications and a Dock badge (backlog 1): `src/dock.rs` and
  `src/app/notices.rs` of the dashboard. `show_system_notification` exists
  in Gibbon's GPUI version.
- A terminal in a worktree (backlog "Open in editor"): the Ghostty path
  through `osascript` in `src/review.rs` of the dashboard.
- A review by Claude Code on a branch or a worktree: the runner in
  `src/review.rs` of the dashboard.

## Part B: interface polish

Mode: **Operate**. The goal is precision and consistency, not a new look.
Keep the identity: the warm dark grounds, the gold accent, the density.

### Heuristic scores (0 to 4)

| # | Heuristic | Score | Next point |
|---|---|---|---|
| 1 | Visibility of system status | 3 | B5 |
| 2 | Match with the real world | 3 | B12 |
| 3 | User control and freedom | 3 | B5 |
| 4 | Consistency and standards | 2 | B2, B3, B10, B11 |
| 5 | Error prevention | 3 | B3 |
| 6 | Recognition, not recall | 3 | B6 |
| 7 | Flexibility and efficiency | 2 | B1 |
| 8 | Aesthetic and minimal design | 3 | B4, B8, B9 |
| 9 | Recovery from errors | 3 | B12 |
| 10 | Help and documentation | 3 | B6 |
| | **Total** | **28/40** | lower edge of "Good" |

Heuristic 10: tooltips name the keys ("Stash all changes ⌥⌘S"), and the
menus list the actions. Menus and tooltips were read in code, not seen.

### What works (keep)

- The palette has a reason: the colors of gibbons (`src/theme.rs:136`).
  Each scheme keeps the luminance of the default. Muted text has a
  contrast of 6.8:1 on the dark ground and 6.0:1 on white (5.3:1 on the
  light sidebar). The light status colors are at 5.0:1 to 5.3:1. Accent
  text on a selected light row is at 3.9:1.
- Activity with **Restore** makes a risky action undoable, and says so.
- The density of History and of the sidebar is right for the task.
- Dialogs for deletes say what stays ("Its remote branch stays").

### B1. Keyboard selection in all lists — P1 (checked, medium) — done

Arrow keys work only in the commit list (`src/app/history.rs:143`,
`src/main.rs:148`). Changes, the sidebar, Stashes, Activity, the files of
a review and the cards of Agents need the pointer.

- Give each list a key context with `SelectPrev` and `SelectNext`.
- Add Tab stops between the panes, and a visible focus ring. The
  dashboard has the pattern in `src/app/focus.rs` (`link_row`).
- Add Space to stage or unstage the selected file, and Enter to open.

### B2. One role for each button style — P1 (checked, medium) — done

The same kind of action has three looks:

- Text with no border: "Stash", "Discard all", "Stage all", "Unstage
  all", "Discard", "Stage hunk", "Open Tab", "Browse Commits", "Drop…",
  "Cancel". These read as labels, not as buttons.
- Outline with an icon: "Review", "Open Tab", "Commits" on Agents cards,
  "Apply" on a stash.
- Filled: "Commit", "Pop", "Start Rebase", "Review" when ready.

"Open Tab" is text in the review header and an outline button on a card.

- Define three roles in `src/app/hover.rs`: `primary()` (filled, one for
  each view), `secondary()` (outline), `quiet()` (text with an icon, for
  row and header actions).
- Use the same role for the same action in each view.
- Give a `quiet()` button a resting cue: an icon, or the hover fill at
  low opacity.

### B3. Mark destructive actions where you start them — P1 (checked, small) — done

"Discard" is beside "Stage hunk" with the same look
(`src/app/diff.rs`). "Discard all" is between "Stash" and "Stage all"
(`src/app/changes.rs:370`). "Drop…" has no cue beside "Apply". The
backlog says that discard is the only action that loses work for good.
A confirm dialog exists, but the trigger gives no cue. In the other
direction, the dialog "Restore <branch>?" has a red confirm button, and
a restore is the safe, undoable action. The red comes from the shared
`confirm` helper (`src/app/mod.rs:1354`, 14 callers).

- Add a `danger()` variant of `quiet()`: red text on hover and on focus.
- Put a gap or a separator between "Discard" and "Stage hunk".
- Give `confirm` a parameter for the kind of the confirm button. Restore
  gets a primary button. Deletes, drops and discards keep red.

### B4. The minimum window size — P1 (checked, medium) — done

At 900 × 560 the diff header loses the file name. "Stage hunk" and
"Split" are cut at the right edge. The hunk line (`@@ …`) is gone. The
sidebar keeps its full width.

- Below a width of the diff pane, show Unified and Split as two icons.
- Move "Discard" and "Stage hunk" into the hunk line on hover, or into a
  menu.
- Let the file name shrink with an ellipsis in the middle, and keep it.
- Add a command to hide the sidebar (⌘\).
- History at this width: the subject column cuts "fix(git): mat…", and
  the Author column keeps its full width. Shrink Author to the avatar
  first.

### B5. Progress and stop for network commands — P2 (inferred, medium) — done

A fetch, pull or push shows only the spinner in the tab. It has no
label in sight, no elapsed time and no stop. Needs A6.

- Show the label of `busy` ("Fetching…") in the status bar, with **Stop**.

### B6. Shortcuts in the command palette — P2 (checked, small) — done

The rows of the palette show no key (`src/app/palette.rs`). "Fetch" has
⇧⌘F, "Pull" has ⇧⌘P, "Push" has ⌘P (`src/main.rs:139`).

- Show the key of each action at the right of its row.

Code: the palette names the key contexts `Workspace` and `GitApp`, so the
kit finds the key of each action and shows it at the right of the row.
Seen in a capture: 13 of the 15 action rows show their key. Fetch (⇧⌘F)
and Commit (⌘↵) show none: the field of the palette has keys of its own
there.

### B7. A scrim behind dialogs and the palette — P2 (checked, small) — done

The palette and the dialogs lie on content at full contrast. The eye has
two layers of text to read. Check the overlay options of the kit first
(may need A8).

- Dim the content behind a dialog by about 40 %.

Done with the theme only: the kit draws its dialog overlay in the theme
color `overlay`. Gibbon sets it to black at 40 % (dark) and 30 % (light).
It needed no kit upgrade.

### B8. Settings dialog — P2 (checked, small) — done

At a window height of 760 the dialog starts above the tab bar and ends
below the window. The last section ("Diffs") is cut, with no cue that
the dialog scrolls. The preview line of the interface font ("Browsing
feature/login · you stay on main · 3 commits to pick") reads like a
status message.

- Limit the dialog to the height of the window minus a margin, and scroll
  the body under a fixed title.
- Label both previews ("Preview"), in muted text.

### B9. Agents cards — P2 (checked, small) — done

All cards have the height of the tallest. A card with no changes has an
empty band between its text and its counts. The tooltip of a disabled
"Review" is the same as of an enabled one (`src/app/agents.rs:717`), so
it gives no reason.

- Put the counts line directly under the files, and let the buttons
  close the card.
- Give the disabled button a tooltip with the reason ("Nothing to review:
  no commits ahead of main").

### B10. Type steps — P3 (checked, medium) — done

The code sets 96 fixed sizes in 8 steps: 10, 10.5, 11, 11.5, 12, 12.5,
13 and 22 px, beside `rems()` for fields and buttons. Seen with
"Interface text" 15: rows, fields and buttons grow. Section labels,
counts ("2 changed files", "STAGED · 1"), folder names and the status
bar keep their size. "Stash" and "Stage all" are then much larger than
the heading of their own section.

- Define 4 steps in rems in one place: caption, small, body, title.
- Replace each `text_size(px(…))` of interface text. Code text keeps
  `code_size`.

### B11. Radius tokens — P3 (checked, small) — done

The code has 8 radius values: 2, 4, 5, 6, 7, 8, 9 and 10 px. The theme
sets 6 and 8 (`src/theme.rs:539`).

- Define 3 tokens: small 4 (badges, rows), medium 6 (controls), large 8
  (cards, dialogs). `rounded_full` stays for pills and avatars.

### B12. Empty states and dialog copy — P3 (checked, small) — done

- "No commits match the search." has no action. Add **Clear search**.
  The pane below still says "Select a commit." Hide that pane, or leave
  it empty.
- "No local changes." can show the last commit and **Push** when the
  branch is ahead.
- The Restore dialog is one dense paragraph, and a line break splits
  `claude/badges`. Write two short sentences. Put the `git reset --keep`
  detail in a second, muted line. Keep ref names on one line.
- Dialog body text has the weight and color of the title. Use the muted
  color for the body.

### B13. Small items — P3 (checked) — done

- Initials in avatars: the text is a lighter form of its own background
  (`src/app/history.rs:986`). In light mode "BK" is hard to read. Use a
  dark form of the color in light mode.
- Code comments have a contrast of 4.0:1 (dark) and 4.15:1 (light), and
  less on the tinted lines of a diff. Raise both to 4.5:1 or more.
- The blame column is wide (about 330 pt, an estimate from a capture).
  In a narrow pane the code gets less room than the blame. Let it shrink
  to the avatar and the date.
- The icon buttons of the diff header (file history, blame, word wrap)
  look small (an estimate from a capture). Measure them, and give each a
  target of 28 pt or more.

## Suggested order

1. A1, A2, A3, A4: one short session. They make later work safer.
2. B2 and B3 together: one set of button helpers, then each view.
3. B1: keyboard, with the focus pattern of the dashboard.
4. B4, B8, B9, B12, B13: layout and copy.
5. A5, A6 with B5: window place, stop for network commands.
6. A7, then A8 in a worktree. B7 after A8 if it needs the kit.
7. B10, B11, A9, A10: tokens and cleanup, each as one refactor commit.
8. Run `scripts/screenshots.sh`, then `/impeccable critique` again.

Each visible change needs its line in `CHANGELOG.md`, and each commit
follows `CONTRIBUTING.md`.
