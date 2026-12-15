# Product

<!-- impeccable:product-schema 1 -->

> Draft of 2026-12-15, written from the repository without an interview.
> Lines marked *(inferred)* need a confirmation from the maintainer.

## Platform

web

## Users

Developers on macOS who work in Git every day and want a client that
looks current. More and more of their Git work is done by coding agents
(Claude Code, Codex) in worktrees of their own, so the user watches,
reviews and repairs that work more than they type Git commands.
*(inferred from the README and the backlog)*

## Product Purpose

Gibbon is a free, native Git client for macOS. It shows the history,
the changes and the branches of a repository, and it makes the work of
agents visible: a card for each worktree, a review of a branch as one
diff, and the moves of all branches with a Restore.

Success: the user does not open GitHub Desktop or a terminal to see what
changed, to pick commits into their branch, or to undo a bad move.
*(inferred)*

## Positioning

- Native on GPUI, not Electron or a web view. The lists are virtualized:
  up to 20,000 commits, and only the rows on screen are drawn.
- Cherry-pick "the right way around": stay on your branch, browse
  another one, and pick its commits into yours.
- Real Git underneath: every operation runs the `git` CLI, so hooks,
  signing, credential helpers and SSH keys work as in the terminal.
- Built for agent work: worktree cards, branch review and Activity with
  Restore.

## Operating Context

- macOS 14 or later, often next to an editor and a terminal with agents
  running in worktrees.
- GitHub through the `gh` CLI for pull requests and their checks.
- Updates from GitHub releases, signed with a self-signed certificate.

## Capabilities and Constraints

- The platform value above is `web` because the schema has no value for
  macOS. Gibbon is a native macOS app in Rust on GPUI (`gpui-kit`). It
  has no HTML, no CSS and no browser. The web tools of Impeccable
  (`shot`, `detect`, `live`) do not apply. Check the interface with a
  check run (`GIBBON_BACKGROUND=1` and the other `GIBBON_*` variables in
  CONTRIBUTING.md) and a capture of the window.
- macOS only for now. Linux and Windows are out of scope.
- No synthetic clicks in checks: they land in the window on top.
- Terms: "pick" for cherry-pick into the current branch, "browse" for a
  look at another branch, "worktree", "review", "Activity", "Restore".
- CLAUDE.md has the rules for layout, buttons, text sizes and tests.

## Brand Commitments

- The name is "Gibbon", with the line "Swing between branches."
- The logo is a gold gibbon that hangs from a branch, with a cream face
  ring that is also a commit ring, on a black ground.
- The colors come from gibbons: the black fur of a siamang for the dark
  grounds, the cream face ring of a lar gibbon for text, the gold of a
  golden-cheeked gibbon for the accent (`src/theme.rs`).
- The text of the app is English, short and plain: active voice, one
  fact for each sentence, one word for one thing.

## Evidence on Hand

- README.md and `docs/manual.md` with screenshots in
  `docs/screenshots/`, made by `scripts/screenshots.sh` from the demo
  repository of `scripts/screenshots/demo.py`. Its agent branches and
  commits are made up for the screenshots.
- BACKLOG.md with the ranked ideas, CHANGELOG.md with the releases.
- No usage numbers, no testimonials and no users to quote. Do not invent
  them.

## Product Principles

1. Visual polish first: a Git client that looks current is the reason
   Gibbon exists. *(inferred from the maintainer's goals)*
2. Keep the pick-into-your-branch model.
3. Show the work of agents while it happens, and make every risky move
   undoable or confirmed.
4. Density for the task: History and the sidebar stay compact.

## Accessibility & Inclusion

- The keyboard moves through the lists (↑ ↓, ↵, Space, ⇥), and the
  selected row shows a ring.
- Text, muted text, code comments and the accent keep 4.5:1 or more on
  their grounds, and a test checks these pairs for each scheme. Accent
  text on a selected row in light mode is at 3.9:1.
- "Reduce motion" in macOS stops the spinners.
- No formal standard is set.
