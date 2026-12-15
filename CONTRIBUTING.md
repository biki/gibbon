# Contributing

## Setup

```sh
git config core.hooksPath .githooks   # once per clone: checks formatting and commit messages
cargo test
```

CI (`.github/workflows/rust.yml`) runs `cargo fmt --check`,
`cargo clippy --all-targets -- -D warnings` and `cargo test` on each pull
request and on each push to `main`.

## Formatting

The code follows the default rustfmt style, with no `rustfmt.toml`. Run
`cargo fmt` before you commit. A `pre-commit` hook rejects staged Rust files
that rustfmt would change.

`.git-blame-ignore-revs` lists the commits that only reformat the code.
GitHub skips them in its blame view. For `git blame`, run once per clone:
`git config blame.ignoreRevsFile .git-blame-ignore-revs`.

## Development loop

```sh
scripts/dev.sh ~/path/to/repo
```

The loop rebuilds Gibbon and restarts it on every save to `src/` or
`assets/` (about 2 seconds for a debug build). A failed build keeps the
running app. Gibbon reopens on the same screen and leaves the focus in your
editor. Quit Gibbon (<kbd>⌘</kbd><kbd>Q</kbd>) to end the loop. Gibbon runs
from `target/debug/Gibbon.app`, so the menu bar and the Dock show its name
and icon.

For visual tuning, <kbd>⌘</kbd><kbd>⌥</kbd><kbd>I</kbd> opens the GPUI
inspector in debug builds. Pick an element and edit its style live, then copy
the change into the code.

## UI checks

Environment variables for automated UI checks:

| Variable | Effect |
| --- | --- |
| `GIBBON_BACKGROUND=1` | Pop-up window that stays on top but never takes focus (GPUI stops painting hidden windows) |
| `GIBBON_BROWSE=<branch or ref>` | Start in browse mode |
| `GIBBON_VIEW=changes\|all\|activity\|agents` | Start in that view |
| `GIBBON_FILE=<path>` | Select that changed file |
| `GIBBON_DIFF=split` | Split diffs |
| `GIBBON_REBASE=<sha>` | Open the rebase planner from that commit |
| `GIBBON_STASH=<n>` | Open `stash@{n}` |
| `GIBBON_REVIEW=<branch or ref>` | Review that branch against the base branch |
| `GIBBON_DIALOG=new-branch\|stash\|palette\|settings\|restore\|cleanup\|clone` | Open that dialog (restore: for the newest move that dropped commits) |
| `GIBBON_SEARCH=<query>` | Search the history (see History and graph in [docs/manual.md](docs/manual.md)) |
| `GIBBON_BLAME=1` | Show the blame of the shown file in the place of its diff |
| `GIBBON_INSPECTOR=1` | Open the inspector (debug builds) |
| `GIBBON_PROFILE=1` | Measure the frames of each view of the shown tab, print the times and quit (`src/app/profile.rs`; use a release build) |
| `GIBBON_DISPLAY=<name>` | Open the window in the middle of the display with that name (or a part of it), for example `KG271U` |
| `GIBBON_NO_ACTIVATE=1` | Open the window without taking focus (the dev loop sets it) |
| `GIBBON_RELEASES=<url>` | Read the latest release from this URL, in the JSON of the GitHub API (a `file://` URL works). Update checks then run also with `GIBBON_BACKGROUND=1` |

`scripts/screenshots.sh` takes the screenshots of the README and
[docs/manual.md](docs/manual.md) again. It builds a demo repository with
agent branches from Gibbon's own history, opens Gibbon on it in each view, in
dark and in light, and writes `docs/screenshots/`. Gibbon windows pop up on
top for about two minutes.

## Commit messages

Gibbon uses [Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/).
A `commit-msg` hook checks every commit locally, and CI checks every push to
`main` and every pull request title.

```
<type>(<scope>): <description>

[optional body: what changed and why]

[optional footer: BREAKING CHANGE: …, Refs #12]
```

- Write the description in the imperative, in lower case, with no period at
  the end: `add a split view`, not `Added a split view.`
- Keep the subject line at 72 characters or less.
- The scope is optional. Use one when the change stays in one area.

### Types

| Type | Use for |
| --- | --- |
| `feat` | A new feature for users |
| `fix` | A bug fix for users |
| `perf` | Faster or lighter, same behavior |
| `refactor` | Code change with no change in behavior |
| `style` | Formatting only (`cargo fmt`) |
| `test` | Tests only |
| `docs` | README, CONTRIBUTING, code comments |
| `build` | Cargo, dependencies, `scripts/bundle.sh`, the icon |
| `ci` | GitHub Actions |
| `chore` | Anything else that users do not see |
| `revert` | Undo an earlier commit |

### Scopes

| Scope | Area |
| --- | --- |
| `history` | Commit list, commit detail |
| `graph` | Commit graph lanes and painting |
| `diff` | Diff view, syntax colors, word diff |
| `staging` | Changes view, stage / unstage / discard, commit box |
| `pick` | Cherry-pick and browse mode |
| `rebase` | Interactive rebase |
| `stash` | Stashes |
| `branches` | Create, rename, delete, switch |
| `github` | Pull requests through `gh` |
| `palette` | Command palette |
| `settings` | Settings and their dialog |
| `theme` | Colors and fonts |
| `watch` | File watcher |
| `git` | The Git backend in `src/git/` |
| `sidebar` | The sidebar |
| `deps` | Dependency updates (with `build`) |

### Breaking changes

Add `!` after the type or scope and explain it in a footer:

```
feat(settings)!: move settings to settings.toml

BREAKING CHANGE: settings.json is no longer read. Set your choices again.
```

### Examples

```
feat(diff): add a split view
fix(staging): keep the line selection when the diff reloads
perf(graph): reuse lane paths between frames
build(deps): update gpui-kit to 0.7
docs: add keyboard shortcuts to the README
```

Git's own messages (`Merge …`, `Revert "…"`, `fixup! …`, `squash! …`) pass
the check. In an emergency, `git commit --no-verify` skips the hook, but CI
still checks the subject.

## Changelog

`CHANGELOG.md` follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).
A change that users see gets an entry under **Unreleased**, in the same commit:

- Put the entry under **Added**, **Changed**, **Deprecated**, **Removed**,
  **Fixed** or **Security**.
- Write one entry for each feature or fix, on one line of 100 characters or
  less, with no period at the end.
- Link the issue at the end with a short reference, `([#12])`, and add
  `[#12]: https://github.com/biki/gibbon/issues/12` to the links at the end
  of the file.

## Releases

A tag `v<version>` publishes a release. The version must be the one in
`Cargo.toml`. `.github/workflows/release.yml` builds Gibbon.app on an Apple
Silicon runner, signs it, and attaches it to a GitHub release as
`Gibbon.zip`.

The releases have no Apple notarization. A self-signed certificate,
*Gibbon Release*, signs them, so each release has the same code identity:

- macOS keeps the folder permissions of Gibbon after an update.
- An installed Gibbon accepts an update only when it has the same
  certificate. A changed or foreign download fails this check.

Once, before the first release:

1. Run `scripts/make-signing-cert.sh`. It writes the certificate to
   `~/.gibbon-signing/` and imports it into your login keychain, so
   `scripts/bundle.sh` signs your own builds with it too.
2. Store the certificate as GitHub secrets with the two commands that the
   script prints.
3. Keep a copy of `~/.gibbon-signing/` outside this Mac. With a new
   certificate, installed apps reject all later updates, and users must
   install Gibbon again.

For each release:

1. In `CHANGELOG.md`, rename **Unreleased** to the version and the date,
   `## [0.2.0] - 2026-10-03`, and add an empty **Unreleased** section above
   it. Update the version links at the end of the file.
2. Set the new `version` in `Cargo.toml`, run `cargo build` to update
   `Cargo.lock`, and commit the three files: `chore: release 0.2.0`.
3. Tag the commit and push the tag:
   `git tag v0.2.0 && git push origin v0.2.0`.

The release notes are the section of the version in `CHANGELOG.md`
(`scripts/changelog-notes.sh`). Without that section, the release stops
before the build.
