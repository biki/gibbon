# Changelog

This file lists the notable changes of each Gibbon version, newest first.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).
The versions follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.7.1] - 2026-12-30

### Fixed

- History and Changes show a diff without a wait for the syntax colors of a large file
- Large Markdown files get their colors faster, and the end of a long file has colors too
- An underscore in Markdown no longer colors the text up to one in another paragraph
- Inline code in Markdown diffs has the color of strings, as code blocks do
- A quick step to another commit and back no longer shows the files of the other commit
- Changes, History, Activity and Agents show that they load, not that they are empty
- A spinner shows while a diff, commit, image, document, search, review or rebase plan loads
- The pull requests stay in the sidebar when GitHub does not answer
- A stash never shows the files of the stash before it, and it keeps its file when it reloads
- History keeps its place and its selected commits when it reloads, for example after a fetch
- A click on another file no longer shows its diff without syntax colors for a moment

### Changed

- A long history shows its first commits at once, while the rest loads
- A review of a worktree with many new files loads faster, and shows a moved file as renamed
- Stage, unstage and discard are faster: they reload the changed files, not the history too
- A fetch without news no longer reloads the history, and an edit reloads only its own worktree
- Many quick changes on disk no longer start a `git status` each: one runs, and one more at the end

## [0.7.0] - 2026-12-18

### Added

- Syntax colors for Godot files: GDScript (.gd), scenes and resources (.tscn, .tres), shaders
- Syntax colors for .patch, .ipynb, Gemfile, Podfile, Bazel, shell profile and .gdextension files
- Syntax colors for Objective-C, XML (.plist, .storyboard, .csproj, .svg), INI and Dockerfiles
- Syntax colors for GLSL and HLSL shaders, also the .cginc and .usf files of Unity and Unreal

## [0.6.0] - 2026-12-15

### Added

- Keys in all lists: ↑ ↓ select, ↵ opens, Space stages a file, ⇥ moves to the next list
- Hide the sidebar with ⌘\ or View › Sidebar
- An empty search result has a Clear Search button
- With no local changes, Changes shows the last commit, and Push while the branch is ahead
- The status bar shows the running operation and its time, with Stop for a fetch, pull or push
- The command palette shows the shortcut of each action

### Changed

- Buttons have three roles: filled for the main action, outline beside it, text with an icon in rows
- Discard, Discard all and Drop show a red icon, and the Restore dialog confirms with a gold button
- The font previews in Settings have a Preview label
- Agents cards put the counts under the files, and a disabled Review says why in its tooltip
- Confirm dialogs: muted body text, details in a smaller second paragraph, ref names on one line
- Code comments have a contrast of 4.5:1 or more, also on added and removed lines
- In a narrow diff pane the blame column shows only the avatar and the age
- The icon buttons above a diff are 28 pt, an easier target
- Dialogs and the palette dim the window behind them
- Section labels, counts, badges and the status bar grow with the interface text size

### Fixed

- A narrow diff pane keeps the file name and the hunk line, with icons in the place of words
- In a narrow commit list the Author column gives way before the Description column
- Settings keep the tab bar in sight, scroll under the title and fade where more is below
- The initials in avatars are readable in light mode
- Gibbon opens again on the display where you left it, also a display left of or above the main one
- Fetch, pull and push stop after 5 minutes, gh after 2, so a dead remote cannot block a tab

## [0.5.0] - 2026-10-21

### Added

- File history: the commits that changed a file, also before a rename of the file
- Blame (⌘B): the commit that last changed each line, and a click shows that commit at that line
- Revert Commit and Reset to Here in the menu of a commit of the checked-out branch
- Amend last commit: replace the last commit with a new message and the staged changes
- Tags: New Tag Here on a commit, and Push Tag and Delete Tag on a tag in the sidebar

## [0.4.0] - 2026-10-12

### Added

- History search (⌘F): filter the commit list by message, author, SHA or path

### Changed

- Text fields, the commit box and the buttons with text have the text size of the rows
- The counts beside Pull and Push show in a colored badge

### Fixed

- Wrapped diff lines no longer crash the app after a diff reloads

## [0.3.1] - 2026-10-08

### Fixed

- A diff hunk that starts inside a multi-line string or comment gets the right syntax colors

## [0.3.0] - 2026-10-07

### Added

- Agents (⌘5): a card per worktree with its state, agent, last commit, newest files and lines
- Worktree rows show a robot where a coding agent runs: green while it works, yellow when quiet
- A worktree's tab shows its branch, its changed files and its agent, next to its repository's tab
- An Open Tab button in the review of a branch that another worktree has checked out
- A review starts against the branch that its branch was made from, or its pull request's base

### Changed

- A worktree that stopped on a conflict has a red icon in the sidebar, not a yellow one
- A click on a worktree row reviews its work in this tab, and ⌘-click opens it in a new tab
- Worktree rows and Agents cards count against the base of the worktree's review

### Fixed

- A review keeps the base that you chose for its branch, also when you open it again
- A review that opens at start-up includes the uncommitted changes of its worktree

## [0.2.0] - 2026-10-03

### Added

- Word wrap for diffs: a button beside Unified / Split, a palette command and a setting ([#2])
- Expand all and Collapse all buttons for the folder tree of each file list ([#5])

### Changed

- Changed files flash in the Changes list only while the Gibbon window is active ([#1])

### Fixed

- Syntax colors for TSX, JSX, C++, Kotlin, Swift, C#, CMake, Proto and GraphQL files ([#4])
- The diff of another file starts at the top, not at the scroll position of the last file ([#3])

## [0.1.0] - 2026-10-01

The first release: a native Git client for macOS, built on GPUI.

### Added

- Tabs for repositories, and Clone Repository… with the repositories of your GitHub account
- Commit history with a graph of one branch or of all branches
- Diffs with syntax colors, changed words, unified and split views, images and rendered Markdown
- Staging and discard per file, per hunk and per line
- Cherry-pick into your branch from a browsed branch or pull request
- Review Changes: all changes of a branch as one diff, with Viewed marks
- Interactive rebase
- Worktrees in the sidebar, with their changed files and their commits
- Activity: the moves of all branches from Git's reflogs, with Restore
- Clean Up Branches…: delete merged branches with their worktrees, squash merges included
- Branches, remotes and stashes, and Continue, Skip and Abort when a conflict stops Git
- Pull requests through the GitHub CLI, with their checks, reviews and merge conflicts
- Command palette and keyboard shortcuts
- Light and dark themes, five color themes, and a choice of interface and code fonts
- Automatic updates from the GitHub releases

[Unreleased]: https://github.com/biki/gibbon/compare/v0.7.1...HEAD
[0.7.1]: https://github.com/biki/gibbon/compare/v0.7.0...v0.7.1
[0.7.0]: https://github.com/biki/gibbon/compare/v0.6.0...v0.7.0
[0.6.0]: https://github.com/biki/gibbon/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/biki/gibbon/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/biki/gibbon/compare/v0.3.1...v0.4.0
[0.3.1]: https://github.com/biki/gibbon/compare/v0.3.0...v0.3.1
[0.3.0]: https://github.com/biki/gibbon/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/biki/gibbon/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/biki/gibbon/releases/tag/v0.1.0
[#1]: https://github.com/biki/gibbon/issues/1
[#2]: https://github.com/biki/gibbon/issues/2
[#3]: https://github.com/biki/gibbon/issues/3
[#4]: https://github.com/biki/gibbon/issues/4
[#5]: https://github.com/biki/gibbon/issues/5
