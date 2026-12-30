# Gibbon

A native Git client for macOS in Rust on GPUI (gpui-kit). See README.md.

## Commits

- Follow Conventional Commits as CONTRIBUTING.md defines them: the types, the
  scopes, imperative lower-case descriptions, no period, subject ≤ 72 chars.
- `scripts/check-commit-subject.sh "<subject>"` checks a subject; the
  `.githooks/commit-msg` hook runs it when `core.hooksPath` is `.githooks`.
- One logical change per commit. Explain the why in the body when it is not
  obvious from the subject.
- A change that users see adds its entry under Unreleased in CHANGELOG.md,
  in the same commit: one line of 100 characters or less per feature or
  fix (see CONTRIBUTING.md).

## Build and test

- `cargo build`, `cargo test`, `cargo clippy` (keep clippy warning-free).
- `cargo fmt` before each commit (default rustfmt style). The
  `.githooks/pre-commit` hook rejects staged Rust files that are not
  formatted.
- `scripts/bundle.sh` builds `target/release/bundle/Gibbon.app`.
- `scripts/dev.sh [repo]` is the dev loop (`src/bin/dev.rs`): rebuild and
  restart on save. `cargo run` still starts the app (`default-run`).
- UI checks: run with `GIBBON_BACKGROUND=1` and the other `GIBBON_*`
  variables in CONTRIBUTING.md, then capture the window. Never send synthetic
  clicks: they land in whatever window is on top.

## Layout

- `src/main.rs`: start-up, the window, menus and key bindings.
- `src/git/`: the Git backend. Each call runs the `git` CLI and blocks.
  One file for each topic: `refs`, `log`, `rebase`, `diff`, `blame`,
  `status`, `stash`, `branches`, `worktrees`, `reflog`.
- `src/process.rs`: child processes with a time limit and a stop.
- `src/github.rs`: pull requests and their checks through the `gh` CLI.
- `src/clone.rs`: clone a repository with `gh repo clone` or `git clone`.
- `src/agents.rs`: coding agents that run on this Mac, and their folders.
- `src/graph.rs`: lanes of the commit graph, and the painter of a row.
- `src/highlight.rs`: syntax colors and changed words of a diff.
- `src/search.rs`: the query language of the history search.
- `src/fonts.rs`: the bundled fonts and the font choices.
- `src/theme.rs`: the palettes and the kit theme.
- `src/settings.rs`, `src/session.rs`, `src/recent.rs`: the JSON files in
  `~/Library/Application Support/gibbon/`.
- `src/update.rs`: update checks and installs from GitHub releases.
- `src/watch.rs`: the file watcher of a repository.
- `src/bin/dev.rs`: the dev loop of `scripts/dev.sh`.
- `src/app/mod.rs`: one repository tab, its state and its Git operations.
- `src/app/workspace.rs`: the window, the tab bar and the welcome screen.
- `src/app/pane.rs`: the cached views of a tab.
- `src/app/sidebar.rs`, `src/app/worktrees.rs`, `src/app/pulls.rs`: the
  sidebar, its worktree rows and the pull request status.
- `src/app/changes.rs`, `src/app/files.rs`: the Changes view and file lists.
- `src/app/diff.rs`, `src/app/image.rs`, `src/app/markdown.rs`,
  `src/app/blame.rs`: the diff view and its image, Markdown and blame modes.
- `src/app/history.rs`: the commit list, the graph and the commit detail.
- `src/app/review.rs`: the review of a branch against its base.
- `src/app/agents.rs`: the Agents view, a card for each worktree.
- `src/app/activity.rs`: the reflog moves of all branches, with Restore.
- `src/app/stash.rs`, `src/app/rebase.rs`, `src/app/branches.rs`,
  `src/app/cleanup.rs`, `src/app/clone.rs`: their views and dialogs.
- `src/app/palette.rs`, `src/app/settings_ui.rs`: the command palette and
  the settings dialog.
- `src/app/hover.rs`: hover fades and the pointer over controls.
- `src/app/loading.rs`: spinners for panes and rows whose content loads.
- `src/app/once.rs`: loads that run once at a time, for the watcher.

## Safety in tests and checks

Gibbon can discard changes, reset branches, delete branches and push. A
test or a check run must never change the user's repositories or remotes.

- Tests use `temp_repo` in `src/git/test_util.rs`. Never point a test
  at a real repository.
- Never call `git::discard`, `git::reset` with `ResetMode::Hard`,
  `git::delete_branch`, `git::delete_remote_branch`, `git::push`,
  `git::push_branch`, `git::push_tag` or `git::remove_worktree` on a real
  repository in a test or a check.
- Never call `github::checkout`, `github::create_in_browser` or
  `clone::start` with a real remote in a test or a check.
- Check runs use a scratch `HOME` (Gibbon writes `session.json` and
  `recent.json` on each run), and the demo repository of
  `scripts/screenshots/demo.py`.
- Never capture `GIBBON_DIALOG=clone`. `gh` reads its token from the
  Keychain also with a scratch `HOME`, so the dialog lists the user's
  private repositories.

## Interface rules

- Buttons in the views have three roles (`src/app/hover.rs`). Use the
  same role for the same action in each view. Older code still builds
  some kit buttons directly: the dialog footers (`dialog_footer`), the
  Commit button, the Restore button of Activity and the title bar. New
  buttons use a role.
  - `primary`: filled, one main action for each view or dialog.
  - `secondary`: outline, an action beside the main one.
  - `quiet`: text with an icon, for the actions of a row or a header.
  - `quiet_danger`: a `quiet` button for an action that loses work
    (discard, drop). Keep a gap or a separator between it and staging.
- A view that loads shows `loading_note` (`src/app/loading.rs`), never its
  empty state: "No local changes." must be true when it shows. The signs
  of that file wait 150 ms, so a fast load does not flicker.
- `confirm` takes the kind of its button: `ButtonVariant::Danger` for an
  action that loses work, `ButtonVariant::Primary` for a safe one.
- Interface text uses the steps of `text_steps` in `src/app/mod.rs`
  (`text::CAPTION`, `SMALL`, `BODY`, `TITLE`), in rems. Do not write
  `text_size(px(..))` for interface text. Code text follows `code_size`.
- Corners use `RADIUS_SM` (4), `RADIUS_MD` (6) or `RADIUS_LG` (8) from
  `src/theme.rs`, or `rounded_full` for pills and avatars.
- A list that the keyboard can use is a `key_area` (`src/app/keys.rs`),
  and its selected row adds `focus_ring` while `has_ring` is true.
