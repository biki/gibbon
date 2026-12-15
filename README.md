<div align="center">

<img src="assets/icon/gibbon.png" width="128" alt="Gibbon icon">

# Gibbon

**Swing between branches.**

A native Git client for macOS, written in Rust on
[GPUI](https://github.com/zed-industries/zed), the GPU-rendered UI framework
behind the Zed editor.

[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
![macOS 14+](https://img.shields.io/badge/macOS-14%2B-black)
![Rust](https://img.shields.io/badge/rust-2024_edition-orange)

</div>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/history-dark.png">
  <img src="docs/screenshots/history-light.png" alt="The commit graph of all branches, with the worktrees of the agents in the sidebar">
</picture>

## Why Gibbon

- **Native.** No Electron and no web view. The commit list and the diffs are
  virtualized: Gibbon loads up to 20,000 commits and draws only the rows on
  screen.
- **Cherry-pick the right way around.** Stay on your branch, browse another
  one, and pick the commits you need into yours.
- **Real Git underneath.** Every operation runs the `git` CLI. Your hooks,
  commit signing, credential helpers and SSH keys work as they do in the
  terminal.
- **Keyboard first.** The common actions have shortcuts and live in the
  command palette (<kbd>⌘</kbd><kbd>K</kbd>).
- **Free and open source.** MIT licensed, no account, no telemetry.

## Features

- **History**: a commit graph of one branch or of all branches, search, file
  history and blame.
- **Diffs**: syntax colors, word highlights, unified or split, images and
  rendered Markdown.
- **Staging**: stage, unstage or discard a file, a hunk or single lines.
- **Branches**: branches, tags, stashes, worktrees, interactive rebase and
  clone.
- **Cherry-pick**: browse a branch or a pull request and pick its commits
  into yours.
- **Review**: all changes of a branch as one diff, with its uncommitted
  work.
- **Agents**: a card for each worktree, with the coding agent that runs
  there.
- **Activity**: the moves of all branches, with **Restore** to undo one.
- **Branch cleanup**: delete merged branches and their worktrees in one step.
- **GitHub**: pull requests and their checks in the sidebar, through `gh`.
- **Your look**: five color themes, eight interface fonts and eight code
  fonts.

The [manual](docs/manual.md) explains each view, the
[keyboard shortcuts](docs/manual.md#keyboard-shortcuts) and the
[known limits](docs/manual.md#known-limits).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/review-dark.png">
  <img src="docs/screenshots/review-light.png" alt="The review of an agent branch against main, with the uncommitted changes of its worktree">
</picture>

## Install

> [!IMPORTANT]
> Gibbon targets macOS 14 or later. So far it is tested on macOS 27 on Apple
> Silicon only.

On a Mac with Apple Silicon, this command installs the latest release in
`/Applications`:

```sh
curl -fsSL https://raw.githubusercontent.com/biki/gibbon/main/scripts/install.sh | bash
```

The releases have no Apple notarization. The script downloads with `curl`,
so macOS does not block the app, and it checks the signature of the
download. Then Gibbon updates itself (see
[Install and updates](docs/manual.md#install-and-updates)).

### Build from source

You need [Rust](https://rustup.rs) (the repository pins the toolchain in
`rust-toolchain.toml`) and the Xcode Command Line Tools. The
[GitHub CLI](https://cli.github.com) (`brew install gh`) is optional, for pull
requests and for the list of your repositories in Clone.

```sh
git clone https://github.com/biki/gibbon.git && cd gibbon
cargo run --release -- /path/to/your/repo   # run from source
scripts/bundle.sh                           # → target/release/bundle/Gibbon.app
```

## Contributing

[CONTRIBUTING.md](CONTRIBUTING.md) has the development loop, the UI checks,
the commit rules and the release steps. [CHANGELOG.md](CHANGELOG.md) lists
the changes of each version.

## Built with

[GPUI](https://github.com/zed-industries/zed) and
[GPUI Kit](https://github.com/longbridge/gpui-kit) for the UI,
[tree-sitter](https://tree-sitter.github.io) for syntax colors,
[similar](https://github.com/mitsuhiko/similar) for word diffs and
[notify](https://github.com/notify-rs/notify) for file watching.

## License

[MIT](LICENSE) © 2026 Benjamin Kaspar.
All bundled fonts use the SIL Open Font License 1.1; each license is in
`assets/fonts/`. `scripts/fetch-fonts.sh` downloads them from Google Fonts.
SF Pro and SF Mono come from macOS and are not bundled.
