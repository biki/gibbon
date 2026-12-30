//! One repository tab: sidebar, the Changes / History views, status bar.
//! The window around the tabs is in `workspace`. Git work runs on the
//! background executor; results land back here.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Instant, SystemTime};

use futures::future::Either;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{ButtonVariant, ButtonVariants as _};
use gpui_kit::component::highlighter::HighlightTheme;
use gpui_kit::component::input::{Input, InputEvent, InputState, TextareaState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::theme::ActiveTheme as _;
use gpui_kit::component::{
    Icon, ResizablePanel, ResizablePanelGroup, Sizable as _, TitleBar, h_flex, h_resizable,
    resizable_panel, v_flex, v_resizable,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::git::{
    self, Branch, Commit, CommitDetail, FileDiff, HeadInfo, LogTarget, PatchOp, PickState, RefKind,
    Repo, StatusEntry,
};
use crate::graph::{self, Graph};
use crate::highlight::{self, DiffStyles};
use crate::theme::{RADIUS_LG, RADIUS_MD, RADIUS_SM};
use crate::{
    CleanUpBranches, CloneRepo, CommitChanges, Fetch, NewBranch, OpenRepo, OpenSettings, Pull,
    Push, Refresh, SearchHistory, SelectNext, SelectPrev, ShowActivity, ShowAgents,
    ShowAllBranches, ShowChanges, ShowHistory, StashChanges, ToggleBlame, TogglePalette,
    ToggleWordWrap,
};
use files::FileRow;
use hover::{
    Off as _, button, checkbox, hover_fill, icon_label, primary, quiet, quiet_danger, secondary,
};
use keys::KeyList;
use loading::{loading_dot, loading_note};
use once::Once;
use pane::{Memo, Part, keep};
use text_steps as text;

type IconName = gpui_kit::assets::IconName;

/// A diff waits this long for its syntax colors, so most diffs show with
/// their colors at once. After that the diff shows, and the colors follow.
/// While a diff waits, the one before it stays.
const COLORS_WAIT: std::time::Duration = std::time::Duration::from_millis(200);

/// A log that takes longer than this shows its first commits before the
/// rest is there.
const LOG_WAIT: std::time::Duration = std::time::Duration::from_millis(100);

/// While you pass over commits, each one waits this long before it loads.
/// Colors that a task computes cannot stop: those of the passed commits
/// would keep all cores busy.
const PASSING_DELAY: std::time::Duration = std::time::Duration::from_millis(100);

/// The syntax colors of a file, or the task that still computes them after
/// `COLORS_WAIT`.
type Colors = Result<DiffStyles, Task<DiffStyles>>;

/// Syntax and word styles of the files of one commit or stash. A file gets
/// its styles when it is first shown: a commit can have thousands of files.
#[derive(Default)]
struct FileStyles {
    /// The commit or stash that the styles are for.
    sha: String,
    by_file: HashMap<usize, Rc<DiffStyles>>,
    /// The file whose diff shows: the selected one, or the one before it
    /// while the selected one waits for its colors.
    visible: usize,
    /// The file that a task highlights now, always the selected one.
    /// Dropping the task stops the work if it has not started yet.
    task: Option<(usize, Task<()>)>,
}

impl FileStyles {
    fn new(sha: String, visible: usize) -> Self {
        FileStyles {
            sha,
            visible,
            ..Self::default()
        }
    }

    /// File `ix` of `sha` is the selected one now. Its diff shows at once
    /// when it has its colors or does not `wait` for them. Returns whether
    /// a task must compute them.
    fn select(&mut self, sha: &str, ix: usize, wait: bool) -> bool {
        if self.sha != sha {
            *self = FileStyles::new(sha.to_string(), ix);
        }
        let colored = self.by_file.contains_key(&ix);
        if colored || !wait {
            self.visible = ix;
        }
        // The task of another file would show that file at its end.
        self.task.take_if(|(i, _)| *i != ix);
        !colored && self.task.is_none()
    }

    /// The colors of file `ix`, the selected one, are there: show it.
    fn add(&mut self, ix: usize, styles: DiffStyles) {
        self.by_file.insert(ix, Rc::new(styles));
        self.visible = ix;
    }

    /// The file of `sha` whose diff shows while `selected` is selected.
    fn visible(&self, sha: &str, selected: usize) -> usize {
        if self.sha == sha {
            self.visible
        } else {
            selected
        }
    }

    fn get(&self, sha: &str, ix: usize) -> Option<Rc<DiffStyles>> {
        if self.sha == sha {
            self.by_file.get(&ix).cloned()
        } else {
            None
        }
    }
}

/// The detail that a `FileStyles` belongs to.
#[derive(Clone, Copy)]
enum Shown {
    Commit,
    Stash,
    Review,
}

/// What changed on disk since the last look.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct DiskChange {
    refs: bool,
    files: bool,
    index: bool,
    /// The other worktrees that changed, by their folders.
    worktrees: HashSet<PathBuf>,
}

impl DiskChange {
    fn add(&mut self, change: crate::watch::Change) {
        use crate::watch::Change;
        match change {
            Change::Refs => self.refs = true,
            Change::Files => self.files = true,
            Change::Index => self.index = true,
            Change::Worktree(root) => {
                self.worktrees.insert(root);
            }
        }
    }

    fn merge(&mut self, other: DiskChange) {
        self.refs |= other.refs;
        self.files |= other.files;
        self.index |= other.index;
        self.worktrees.extend(other.worktrees);
    }
}

/// See `GitApp::detail_task`.
type DetailLoad = ((String, Option<String>), Task<()>);

/// One state of an index file. Git writes a new file each time.
type IndexStamp = (u64, SystemTime, u64);

fn index_stamp(git_dir: &std::path::Path) -> Option<IndexStamp> {
    use std::os::unix::fs::MetadataExt as _;
    let m = std::fs::metadata(git_dir.join("index")).ok()?;
    Some((m.ino(), m.modified().ok()?, m.len()))
}

/// The status, and the index that it is from.
struct StatusLoad {
    index: Option<IndexStamp>,
    entries: anyhow::Result<Vec<StatusEntry>>,
    paused: Option<git::Paused>,
}

impl StatusLoad {
    fn run(repo: &Repo, git_dir: Option<&std::path::Path>) -> StatusLoad {
        StatusLoad {
            // Before the status: a change during it counts as not seen.
            index: git_dir.and_then(index_stamp),
            entries: git::status(repo),
            paused: git::paused(repo),
        }
    }
}

/// What a full reload reads.
struct RefsLoad {
    state: Option<u64>,
    head: HeadInfo,
    branches: anyhow::Result<Vec<Branch>>,
    status: StatusLoad,
    stashes: anyhow::Result<Vec<git::Stash>>,
    /// The worktrees, which one is this tab's, and the base branch.
    worktrees: anyhow::Result<(Vec<git::Worktree>, Option<usize>, Option<String>)>,
    merged: HashSet<String>,
    /// This worktree's `.git` folder and the one with the refs.
    dirs: anyhow::Result<(PathBuf, PathBuf)>,
    spawned: HashMap<String, String>,
}

impl RefsLoad {
    /// Most of the time goes into the start of the git processes, so those
    /// that do not need each other run at the same time.
    fn run(r: &Repo, git_dir: Option<&std::path::Path>) -> RefsLoad {
        // First: a move during the load counts as not seen.
        let state = git::refs_state(r).ok();
        std::thread::scope(|s| {
            let branches = s.spawn(|| git::branches(r));
            let head = s.spawn(|| git::head(r));
            let status = s.spawn(|| StatusLoad::run(r, git_dir));
            let stashes = s.spawn(|| git::stashes(r));
            let dirs = s.spawn(|| {
                git::git_dir(r).map(|git_dir| {
                    let common = git::common_dir(r).unwrap_or_else(|_| git_dir.clone());
                    (git_dir, common)
                })
            });
            let base = s.spawn(|| git::base_branch(r));
            let worktrees = git::worktrees(r);
            let base = joined(base);
            let branches = joined(branches);
            // These two need the branches and the base branch.
            let merged_into = base.clone();
            let merged = s.spawn(move || {
                merged_into
                    .and_then(|b| git::merged_branches(r, &b).ok())
                    .unwrap_or_default()
            });
            let refs: HashSet<String> = branches
                .iter()
                .flatten()
                .map(|b| b.refname.clone())
                .collect();
            let spawned = git::spawn_bases(r, &refs, base.as_deref());
            let merged = joined(merged);
            let worktrees = worktrees.map(|list| {
                let own = r.root.canonicalize().unwrap_or_else(|_| r.root.clone());
                let current = list.iter().position(|w| w.path == own);
                (list, current, base.clone())
            });
            RefsLoad {
                state,
                head: joined(head),
                branches,
                status: joined(status),
                stashes: joined(stashes),
                worktrees,
                merged,
                dirs: joined(dirs),
                spawned,
            }
        })
    }
}

/// The result of a scoped thread. Its panic goes on in this one.
fn joined<T>(thread: std::thread::ScopedJoinHandle<T>) -> T {
    thread
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

/// How often the worktree rows refresh without a change on disk, so their
/// times stay right.
const WORKTREE_TICK: std::time::Duration = std::time::Duration::from_secs(30);
/// The shortest time between two looks for agent processes. Agents edit
/// files often, and each edit reloads the worktree rows.
const AGENT_SCAN_GAP: std::time::Duration = std::time::Duration::from_secs(10);
/// How often the status of the pull requests reloads while checks run, and
/// while none run. GitHub takes seconds for it, and counts the calls.
const PR_TICK_RUNNING: std::time::Duration = std::time::Duration::from_secs(60);
const PR_TICK_IDLE: std::time::Duration = std::time::Duration::from_secs(300);
/// A tab that shows again fetches when its last fetch is older than this.
const SHOWN_FETCH_GAP: std::time::Duration = std::time::Duration::from_secs(60);
/// The time from the last key in the history search to the search.
const SEARCH_DELAY: std::time::Duration = std::time::Duration::from_millis(200);

mod activity;
mod agents;
mod blame;
mod branches;
mod changes;
mod cleanup;
mod clone;
mod diff;
mod files;
mod history;
mod hover;
mod image;
mod keys;
mod loading;
mod markdown;
mod once;
mod palette;
mod pane;
mod profile;
mod pulls;
mod rebase;
mod review;
mod settings_ui;
mod sidebar;
mod stash;
mod workspace;
mod worktrees;

pub use workspace::Workspace;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Changes,
    History,
    /// A stash, by its stash index.
    Stash(usize),
    /// The interactive rebase planner.
    Rebase,
    /// A branch's changes since it left its base (see `review`).
    Review,
    /// The moves of all branches (see `activity`).
    Activity,
    /// A card per worktree with what its agent does (see `agents`).
    Agents,
}

pub struct GitApp {
    focus: FocusHandle,
    list_focus: FocusHandle,
    /// The focus of each list that the keyboard can use (see `keys`).
    keys: keys::KeyFocus,
    /// The list whose selected row shows a ring in this frame.
    ring: Option<keys::KeyList>,
    /// The sidebar row that Enter opens, by its place in the rows.
    side_cursor: Option<usize>,
    /// The Activity move that Enter restores, by its index in `moves`.
    move_cursor: Option<usize>,
    /// The Agents card that Enter opens, by its index in `worktrees`.
    agent_cursor: Option<usize>,
    changes_scroll: UniformListScrollHandle,
    /// The file list of the shown commit, stash or review: one shows at a
    /// time.
    files_scroll: UniformListScrollHandle,
    moves_scroll: UniformListScrollHandle,
    /// The diff pane is narrow: its header and its hunk lines show icons in
    /// the place of words. The header measures it in each frame.
    diff_narrow: Rc<std::cell::Cell<bool>>,
    repo: Option<Repo>,
    head: HeadInfo,
    /// Refs and status of the open repository have loaded once.
    refs_loaded: bool,
    refs_load: Once,
    /// The refs that the last full reload is from (`git::refs_state`).
    refs_state: Option<u64>,
    /// A comparison of the refs with `refs_state` runs.
    refs_checking: bool,
    status_load: Once,
    /// Counts the loads of the status, and the one that `status` is from.
    status_epoch: u64,
    status_shown: u64,
    /// The index that `status` is from.
    index_seen: Option<IndexStamp>,
    /// The `.git` folder of this worktree, after the first load.
    git_dir: Option<PathBuf>,
    branches: Vec<Branch>,
    status: Vec<StatusEntry>,
    /// When this tab saw each deleted file of `status` go: a deleted file has
    /// no time on disk. The files that were gone at the first load are not in
    /// it.
    deleted_at: HashMap<String, SystemTime>,
    /// When a status load saw each file change on disk: its rows flash for
    /// `changes::FLASH`.
    edited: HashMap<String, Instant>,
    /// The window has the focus of macOS. Only then do changed files flash:
    /// in the background, a flash is over before you look.
    window_active: bool,
    stashes: Vec<git::Stash>,
    prs: Vec<crate::github::PullRequest>,
    /// The pull requests load.
    prs_loading: bool,
    /// The last load found open pull requests, also one of an earlier run.
    prs_expected: bool,
    /// Checks, review and merge state of the pull requests, by number.
    pr_status: HashMap<u64, crate::github::PrStatus>,
    /// When `pr_status` last loaded.
    pr_status_at: Option<std::time::Instant>,
    pr_epoch: u64,
    /// When the last fetch of this tab started.
    fetched_at: Option<Instant>,
    /// An automatic fetch runs. With `true` it shows its result: the user
    /// clicked Fetch while it ran.
    auto_fetching: Option<bool>,
    /// The last automatic fetch failed: the next failures show no toast.
    auto_fetch_failed: bool,
    /// The worktrees of the repository, the main one first.
    worktrees: Vec<git::Worktree>,
    /// The worktree of this tab, an index into `worktrees`.
    current_worktree: Option<usize>,
    /// What each worktree holds, by its folder, with the load it came from.
    worktree_info: HashMap<PathBuf, git::WorktreeInfo>,
    worktree_loads: HashMap<PathBuf, Once>,
    /// The coding agents that run in each worktree, by its folder, and the
    /// load they came from.
    agents: HashMap<PathBuf, Vec<crate::agents::Agent>>,
    /// When a load last looked for agent processes.
    agents_scanned: Option<Instant>,
    agents_scroll: ScrollHandle,
    /// The labels of the tabs that the window got last.
    sent_labels: Vec<(PathBuf, agents::TabLabel)>,
    /// The branch that others start from, a full ref name.
    base: Option<String>,
    /// The local branches that `base` contains, full ref names.
    merged: HashSet<String>,
    /// The rows of the open cleanup dialog (see `cleanup`).
    cleanup: Vec<cleanup::CleanupRow>,
    cleanup_epoch: u64,
    stash_detail: Option<Rc<CommitDetail>>,
    /// The load of `stash_detail`, while it runs.
    stash_task: Option<Task<()>>,
    stash_styles: FileStyles,
    stash_file: usize,
    rebase: Option<rebase::RebaseUi>,
    /// The plan of the rebase, while it loads.
    rebase_task: Option<Task<()>>,
    review: Option<review::ReviewUi>,
    review_styles: FileStyles,
    review_epoch: u64,
    /// Files marked as viewed, by the ref under review (see `review`).
    viewed: HashMap<String, HashSet<String>>,
    /// The base that you chose for the review of each branch, by full ref
    /// name (see `review`).
    review_bases: HashMap<String, String>,
    /// The branch that each local branch was made from (see
    /// `git::spawn_bases`).
    spawned: HashMap<String, String>,
    /// A branch to review once the refs load (UI checks).
    check_review: Option<String>,
    /// The moves of the branches, newest first (see `activity`).
    moves: Rc<Vec<git::RefMove>>,
    /// `moves` has loaded once.
    moves_loaded: bool,
    /// The commits that moves added and dropped, by (old, new): git counts
    /// each move once.
    move_counts: HashMap<(String, String), Option<(u32, u32)>>,
    moves_load: Once,
    /// Moves after this time are new. None until the moves first load.
    activity_seen: Option<i64>,
    /// While the timeline is shown, moves after this time have a dot.
    activity_mark: i64,
    /// A cherry-pick, rebase or merge stopped on conflicts.
    paused: Option<git::Paused>,
    view: View,
    target: LogTarget,
    commits: Rc<Vec<Commit>>,
    graph: Rc<Graph>,
    /// For a browsed branch: its commits that HEAD does not contain.
    picks: Rc<HashMap<String, PickState>>,
    log_loading: bool,
    /// `commits` has only the first commits of the log that loads.
    log_partial: bool,
    /// What `commits` shows. None until a log loads.
    log_of: Option<history::LogKey>,
    /// The search field of the commit list.
    search: Entity<InputState>,
    /// The search that `commits` shows (see `crate::search`).
    query: crate::search::Query,
    /// Waits for the typing in `search` to stop.
    search_task: Option<Task<()>>,
    selected: HashSet<usize>,
    anchor: Option<usize>,
    cursor: Option<usize>,
    detail: Option<Rc<CommitDetail>>,
    /// Syntax and word styles of the files of `detail` that were shown.
    detail_styles: FileStyles,
    detail_file: usize,
    /// Selected working-tree file: (path, staged side).
    change_sel: Option<(String, bool)>,
    change_diff: Option<Rc<FileDiff>>,
    /// The working-tree file that `change_diff` is for, once it loaded.
    change_of: Option<(String, bool)>,
    change_styles: Option<Rc<DiffStyles>>,
    /// Selected Add / Del lines of `change_diff`.
    line_sel: HashSet<usize>,
    line_anchor: Option<usize>,
    /// The pictures of the shown image file, in any view.
    image: image::ImagePreview,
    /// The rendered documents of the shown Markdown file, in any view.
    markdown: markdown::MarkdownPreview,
    /// The diff pane shows who last changed each line of the file, in place
    /// of its diff (see `blame`).
    blame_on: bool,
    blame: Option<blame::BlameUi>,
    blame_epoch: u64,
    /// A commit to select once the log loads, from a blamed line: a toast
    /// tells when the log does not have it.
    jump: Option<String>,
    /// The file that the next commit shows first.
    pending_path: Option<String>,
    /// A line to scroll to once its commit shows: (commit, path, line).
    pending_line: Option<(String, String, u32)>,
    /// A line of a diff that flashes: (`diff::file_key`, line, start).
    flash_line: Option<(usize, usize, Instant)>,
    message: Entity<TextareaState>,
    /// Amend is on: the next commit replaces the last one. Holds the
    /// message of the last commit once it loads.
    amend: Option<String>,
    filter: Entity<InputState>,
    /// Enter-to-submit for the open text dialog.
    prompt_sub: Option<Subscription>,
    /// A dialog to open on the first frame (UI checks).
    check_dialog: Option<String>,
    collapsed: HashSet<&'static str>,
    /// Branch sections that show all their branches, not the short list.
    expanded: HashSet<&'static str>,
    /// Closed folders of the file trees: (list, folder path).
    collapsed_dirs: HashSet<(&'static str, String)>,
    busy: Option<SharedString>,
    /// When the operation of `busy` started, for the time in the status bar.
    busy_since: Option<Instant>,
    /// The operation of `busy` talks to a remote: the status bar offers Stop.
    busy_net: bool,
    /// Renders the status bar each second while an operation runs.
    _busy_tick: Option<Task<()>>,
    log_scroll: UniformListScrollHandle,
    side_scroll: UniformListScrollHandle,
    /// The scroll state of each diff view, by its list id.
    diff_scroll: HashMap<&'static str, diff::DiffScroll>,
    /// A restored selection, applied when the log or the commit loads.
    pending_commit: Option<String>,
    pending_file: Option<usize>,
    /// Open the inspector on the first frame (UI checks, debug builds).
    check_inspector: bool,
    _watcher: Option<crate::watch::RepoWatcher>,
    _watch_task: Option<Task<()>>,
    /// The other worktrees that the watcher was started for.
    watched: Option<Vec<PathBuf>>,
    _tick: Option<Task<()>>,
    /// The session had a state for this repository.
    restored: bool,
    /// The tab is not shown: changes on disk wait in `hidden_change`.
    hidden: bool,
    /// What changed on disk while the tab was hidden.
    hidden_change: DiskChange,
    /// Changes on disk during an operation or a full reload.
    missed: DiskChange,
    log_epoch: u64,
    /// The load of the selected commit, while it runs: its SHA, the file
    /// that a search asks for, and the task. A new selection drops it.
    detail_task: Option<DetailLoad>,
    /// The load of the selected working-tree file and of its colors.
    change_task: Option<Task<()>>,
    /// The parts of the tab in their own views (see `pane`).
    panes: HashMap<Part, Entity<pane::Pane>>,
    _subs: Vec<Subscription>,
}

impl GitApp {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let message = cx.new(|cx| {
            TextareaState::new(window, cx).placeholder("Summary\n\nDescription (optional)")
        });
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter branches"));
        let search = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Search commits   author:name   path:src/")
                .clean_on_escape()
        });
        let subs = vec![
            cx.subscribe(&filter, |_, _, _: &InputEvent, cx| cx.notify()),
            cx.subscribe_in(
                &search,
                window,
                |this, _, e: &InputEvent, window, cx| match e {
                    InputEvent::Change => this.search_changed(cx),
                    // Search now, and go to the results.
                    InputEvent::PressEnter { .. } => {
                        this.search_now(cx);
                        this.list_focus.focus(window, cx);
                    }
                    _ => {}
                },
            ),
            cx.observe_window_activation(window, |this, window, _| {
                this.window_active = window.is_window_active();
            }),
            // Light / dark switch: syntax colors come from the theme.
            cx.observe_global::<gpui_kit::component::theme::Theme>(|this, cx| {
                this.detail_styles = FileStyles::default();
                this.stash_styles = FileStyles::default();
                this.review_styles = FileStyles::default();
                this.blame = None;
                this.highlight_shown(cx);
                this.load_change_diff(cx);
            }),
            // A closed tab frees the textures of its pictures.
            cx.on_release(|this, cx| this.image.clear(cx)),
        ];
        let mut app = GitApp {
            focus: cx.focus_handle(),
            list_focus: cx.focus_handle().tab_stop(true),
            keys: keys::KeyFocus::new(cx),
            ring: None,
            side_cursor: None,
            move_cursor: None,
            agent_cursor: None,
            changes_scroll: UniformListScrollHandle::new(),
            files_scroll: UniformListScrollHandle::new(),
            moves_scroll: UniformListScrollHandle::new(),
            diff_narrow: Rc::default(),
            repo: None,
            head: HeadInfo::default(),
            refs_loaded: false,
            refs_load: Once::default(),
            refs_state: None,
            refs_checking: false,
            status_load: Once::default(),
            status_epoch: 0,
            status_shown: 0,
            index_seen: None,
            git_dir: None,
            branches: vec![],
            status: vec![],
            deleted_at: HashMap::new(),
            edited: HashMap::new(),
            stashes: vec![],
            prs: vec![],
            prs_loading: false,
            prs_expected: false,
            pr_status: HashMap::new(),
            pr_status_at: None,
            pr_epoch: 0,
            fetched_at: None,
            auto_fetching: None,
            auto_fetch_failed: false,
            worktrees: vec![],
            current_worktree: None,
            worktree_info: HashMap::new(),
            worktree_loads: HashMap::new(),
            agents: HashMap::new(),
            agents_scanned: None,
            agents_scroll: ScrollHandle::new(),
            sent_labels: vec![],
            base: None,
            merged: HashSet::new(),
            cleanup: vec![],
            cleanup_epoch: 0,
            stash_detail: None,
            stash_task: None,
            stash_styles: FileStyles::default(),
            stash_file: 0,
            rebase: None,
            rebase_task: None,
            review: None,
            review_styles: FileStyles::default(),
            review_epoch: 0,
            viewed: HashMap::new(),
            review_bases: HashMap::new(),
            spawned: HashMap::new(),
            check_review: None,
            moves: Rc::new(vec![]),
            moves_loaded: false,
            move_counts: HashMap::new(),
            moves_load: Once::default(),
            activity_seen: None,
            activity_mark: 0,
            paused: None,
            view: View::History,
            target: LogTarget::Head,
            commits: Rc::new(vec![]),
            graph: Rc::new(Graph {
                rows: vec![],
                width: 1,
            }),
            picks: Rc::new(HashMap::new()),
            log_loading: false,
            log_partial: false,
            log_of: None,
            search,
            query: crate::search::Query::default(),
            search_task: None,
            selected: HashSet::new(),
            anchor: None,
            cursor: None,
            detail: None,
            detail_styles: FileStyles::default(),
            detail_file: 0,
            change_sel: None,
            change_diff: None,
            change_of: None,
            change_styles: None,
            line_sel: HashSet::new(),
            line_anchor: None,
            image: image::ImagePreview::default(),
            markdown: markdown::MarkdownPreview::default(),
            blame_on: false,
            blame: None,
            blame_epoch: 0,
            jump: None,
            pending_path: None,
            pending_line: None,
            flash_line: None,
            message,
            amend: None,
            filter,
            prompt_sub: None,
            check_dialog: None,
            collapsed: HashSet::from(["tags"]),
            expanded: HashSet::new(),
            collapsed_dirs: HashSet::new(),
            busy: None,
            busy_since: None,
            busy_net: false,
            _busy_tick: None,
            log_scroll: UniformListScrollHandle::new(),
            side_scroll: UniformListScrollHandle::new(),
            diff_scroll: HashMap::new(),
            pending_commit: None,
            pending_file: None,
            check_inspector: false,
            _watcher: None,
            _watch_task: None,
            watched: None,
            _tick: None,
            restored: false,
            hidden: false,
            hidden_change: DiskChange::default(),
            missed: DiskChange::default(),
            window_active: window.is_window_active(),
            log_epoch: 0,
            detail_task: None,
            change_task: None,
            panes: HashMap::new(),
            _subs: subs,
        };
        app.watch_key_focus(window, cx);
        app
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    /// Ask the window to show a toast.
    fn toast(&mut self, ok: Option<bool>, msg: impl Into<String>, cx: &mut Context<Self>) {
        cx.emit(AppEvent::Toast(ok, msg.into()));
    }

    /// Set what runs. The tab strip shows a spinner while it runs.
    fn set_busy(&mut self, busy: Option<SharedString>, cx: &mut Context<Self>) {
        if self.busy.is_some() != busy.is_some() {
            cx.emit(AppEvent::Busy(busy.is_some()));
        }
        if busy.is_some() {
            self.busy_since = Some(Instant::now());
            self._busy_tick = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(std::time::Duration::from_secs(1))
                        .await;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            }));
        } else {
            self.busy_since = None;
            self.busy_net = false;
            self._busy_tick = None;
        }
        self.busy = busy;
    }

    /// Run a fetch, pull or push: like `run_op`, with Stop in the status
    /// bar.
    fn run_net_op(
        &mut self,
        label: &str,
        ok_msg: Option<String>,
        op: impl FnOnce(&Repo) -> anyhow::Result<String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some() {
            return;
        }
        self.run_op(label, ok_msg, op, cx);
        self.busy_net = self.busy.is_some();
    }

    /// Stop the fetch, pull or push of this tab, and the automatic fetch.
    fn stop_network(&mut self, cx: &mut Context<Self>) {
        if let Some(repo) = &self.repo {
            git::stop_network(repo);
        }
        cx.notify();
    }

    // -----------------------------------------------------------------------
    // Loading

    /// Show `repo`, where it was left. Each tab calls this once.
    pub(super) fn open_repo(&mut self, repo: Repo, cx: &mut Context<Self>) {
        self.repo = Some(repo);
        self.restore_session();
        // The first reload starts the watcher: it needs the worktrees.
        self.reload(cx);
        if !self.auto_fetch(SHOWN_FETCH_GAP, cx) {
            self.load_prs(cx);
        }
        self._tick = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(WORKTREE_TICK).await;
                let shown = this.update(cx, |this, cx| {
                    if !this.hidden && this.busy.is_none() {
                        this.load_worktree_info(false, cx);
                        if this.pr_status_due() {
                            this.load_pr_status(cx);
                        }
                        let minutes = crate::settings::get(cx).auto_fetch;
                        let every = std::time::Duration::from_secs(60 * u64::from(minutes));
                        this.auto_fetch(every, cx);
                    }
                });
                if shown.is_err() {
                    break;
                }
            }
        }));
        cx.notify();
    }

    /// Reload refs and status, then the log.
    fn reload(&mut self, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        if !self.refs_load.request() {
            return;
        }
        self.status_epoch += 1;
        let epoch = self.status_epoch;
        // This load covers them.
        self.missed = DiskChange::default();
        let git_dir = self.git_dir.clone();
        cx.spawn(async move |this, cx| {
            let RefsLoad {
                state,
                head,
                branches,
                status,
                stashes,
                worktrees,
                merged,
                dirs,
                spawned,
            } = cx
                .background_executor()
                .spawn(async move { RefsLoad::run(&repo, git_dir.as_deref()) })
                .await;
            let _ = this.update(cx, |this, cx| {
                let again = this.refs_load.finish();
                this.refs_state = state;
                this.head = head;
                match branches {
                    Ok(b) => this.branches = b,
                    Err(e) => this.toast(Some(false), e.to_string(), cx),
                }
                if let Err(e) = this.take_status(epoch, status) {
                    this.toast(Some(false), e.to_string(), cx);
                }
                this.refs_loaded = true;
                this.stashes = stashes.unwrap_or_default();
                if let Ok((list, current, base)) = worktrees {
                    this.worktree_info
                        .retain(|path, _| list.iter().any(|w| &w.path == path));
                    this.worktrees = list;
                    this.current_worktree = current;
                    this.base = base;
                }
                this.merged = merged;
                this.spawned = spawned;
                let others: Vec<PathBuf> = this
                    .worktrees
                    .iter()
                    .enumerate()
                    .filter(|&(i, _)| Some(i) != this.current_worktree)
                    .map(|(_, w)| w.path.clone())
                    .collect();
                if let Ok((git_dir, _)) = &dirs {
                    this.git_dir = Some(git_dir.clone());
                }
                if this.watched.as_ref() != Some(&others) {
                    this.start_watcher(dirs.map_err(|e| e.to_string()), others, cx);
                }
                this.load_worktree_info(false, cx);
                this.send_tab_labels(cx);
                if let Some(target) = this.check_review.take() {
                    this.start_review(target, cx);
                } else if this.view == View::Review {
                    this.load_review(cx);
                }
                this.load_activity(cx);
                if let View::Stash(i) = this.view {
                    if this.stashes.iter().any(|s| s.index == i) {
                        this.load_stash_detail(cx);
                    } else {
                        this.view = View::Changes;
                    }
                }
                // The browsed branch may be gone (deleted, pruned).
                // Pull request heads are not branches: keep them.
                if let LogTarget::Ref(r) = &this.target
                    && crate::github::number_of(r).is_none()
                    && !this.branches.iter().any(|b| &b.refname == r)
                {
                    this.target = LogTarget::Head;
                }
                this.ensure_change_selection(cx);
                this.load_change_diff(cx);
                this.load_log(cx);
                if again {
                    this.reload(cx);
                } else {
                    this.reload_missed(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Reload on changes outside the app: status for file edits, everything
    /// for ref moves, the row of the worktree for changes in `others`. Bursts
    /// (saves, checkouts, builds) settle for 300 ms. `dirs` is this
    /// worktree's `.git` folder and the one with the refs.
    fn start_watcher(
        &mut self,
        dirs: Result<(PathBuf, PathBuf), String>,
        others: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        use futures::StreamExt as _;
        self._watcher = None;
        self._watch_task = None;
        let Some(repo) = self.repo.clone() else {
            return;
        };
        self.watched = Some(others.clone());
        let started = dirs.and_then(|(git_dir, common_dir)| {
            crate::watch::watch(&crate::watch::Dirs {
                root: repo.root.clone(),
                git_dir,
                common_dir,
                others,
            })
            .map_err(|e| e.to_string())
        });
        let (watcher, mut rx) = match started {
            Ok(w) => w,
            Err(e) => {
                self.toast(None, format!("Automatic refresh is off: {e}"), cx);
                return;
            }
        };
        self._watcher = Some(watcher);
        self._watch_task = Some(cx.spawn(async move |this, cx| {
            while let Some(first) = rx.next().await {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(300))
                    .await;
                let mut change = DiskChange::default();
                change.add(first);
                while let Ok(more) = rx.try_recv() {
                    change.add(more);
                }
                if this
                    .update(cx, |this, cx| this.disk_changed(change, cx))
                    .is_err()
                {
                    break;
                }
            }
        }));
    }

    /// Reload what `change` touched. A hidden tab reloads when it is shown.
    fn disk_changed(&mut self, change: DiskChange, cx: &mut Context<Self>) {
        // An operation reloads when it ends. What it and the running loads
        // do not cover comes after them, in `reload_missed`.
        if self.busy.is_some() || self.refs_load.running() || self.refs_checking {
            self.missed.merge(change);
            return;
        }
        if self.hidden {
            self.hidden_change.merge(change);
            return;
        }
        if change.refs {
            self.check_refs(change, cx);
        } else {
            self.reload_files(&change, cx);
        }
    }

    /// Handle the changes on disk that came during an operation or a load.
    fn reload_missed(&mut self, cx: &mut Context<Self>) {
        let change = std::mem::take(&mut self.missed);
        if change != DiskChange::default() {
            self.disk_changed(change, cx);
        }
    }

    /// Git wrote refs. Reload all when they moved, else only the files of
    /// `change`: most writes move nothing new for this tab, such as those
    /// of its own operation, which has reloaded already.
    fn check_refs(&mut self, change: DiskChange, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        self.refs_checking = true;
        cx.spawn(async move |this, cx| {
            let state = cx
                .background_executor()
                .spawn(async move { git::refs_state(&repo).ok() })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.refs_checking = false;
                if this.refs_load.running() {
                    // Compare again when that load is done.
                    this.missed.merge(change);
                } else if state.is_none() || state != this.refs_state {
                    this.reload(cx);
                } else {
                    this.reload_files(&change, cx);
                    this.reload_missed(cx);
                }
            });
        })
        .detach();
    }

    /// Reload what the files, the index and the worktrees of `change` show.
    fn reload_files(&mut self, change: &DiskChange, cx: &mut Context<Self>) {
        // The status can be from this index already: from after a stage in
        // this tab.
        let index = change.index
            && (self.index_seen.is_none()
                || self.index_seen != self.git_dir.as_deref().and_then(index_stamp));
        let own = change.files || index;
        if own {
            self.reload_status(cx);
        }
        for path in &change.worktrees {
            self.load_worktree(path.clone(), cx);
        }
        if !change.worktrees.is_empty() {
            self.scan_agents(cx);
        }
        // A review with uncommitted changes shows files on disk.
        let current = self.current_worktree.and_then(|i| self.worktrees.get(i));
        let review = self.review.as_ref().and_then(|r| r.worktree.as_ref());
        if self.view == View::Review
            && review.is_some_and(|path| {
                change.worktrees.contains(path) || own && current.is_some_and(|w| &w.path == path)
            })
        {
            self.load_review(cx);
        }
    }

    /// Hide or show this tab. Showing it reloads what changed while hidden,
    /// and fetches.
    pub(super) fn set_hidden(&mut self, hidden: bool, cx: &mut Context<Self>) {
        let shown = self.hidden && !hidden;
        self.hidden = hidden;
        if shown {
            let change = std::mem::take(&mut self.hidden_change);
            if change != DiskChange::default() {
                self.disk_changed(change, cx);
            }
            self.auto_fetch(SHOWN_FETCH_GAP, cx);
        }
    }

    /// Load what the worktrees hold, or with `own_only` what this tab's
    /// worktree holds. A load of all of them also looks for the agents that
    /// run in them. A repository with one worktree shows no rows.
    fn load_worktree_info(&mut self, own_only: bool, cx: &mut Context<Self>) {
        if self.worktrees.len() < 2 {
            return;
        }
        let paths: Vec<PathBuf> = self
            .worktrees
            .iter()
            .enumerate()
            .filter(|&(i, w)| !w.prunable && (!own_only || Some(i) == self.current_worktree))
            .map(|(_, w)| w.path.clone())
            .collect();
        for path in paths {
            self.load_worktree(path, cx);
        }
        if !own_only {
            self.scan_agents(cx);
        }
    }

    /// Load what the worktree at `path` holds. Each worktree loads on its
    /// own, so a slow one does not hold up the rows of the others.
    fn load_worktree(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(ix) = self.worktrees.iter().position(|w| w.path == path) else {
            return;
        };
        if !self
            .worktree_loads
            .entry(path.clone())
            .or_default()
            .request()
        {
            return;
        }
        let wt = self.worktrees[ix].clone();
        // It counts against the base of its review.
        let base = self.worktree_base(&wt);
        // Only the cards show the lines: counting them reads the new files.
        let lines = self.view == View::Agents;
        // The watcher keeps the status of this tab's worktree right.
        let status = (Some(ix) == self.current_worktree && self._watcher.is_some())
            .then(|| self.status.clone());
        cx.spawn(async move |this, cx| {
            let info = cx
                .background_executor()
                .spawn(async move { git::worktree_info(&wt, base.as_deref(), lines, status) })
                .await;
            let _ = this.update(cx, |this, cx| {
                let again = this.worktree_loads.get_mut(&path).is_some_and(Once::finish);
                if let Ok(mut info) = info {
                    let last = this.worktree_info.entry(path.clone()).or_default();
                    // A load without the lines keeps the last count.
                    if !lines {
                        info.lines = last.lines;
                    }
                    *last = info;
                }
                if again {
                    this.load_worktree(path, cx);
                }
                this.send_tab_labels(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Look for the agents that run in the worktrees, when the last look is
    /// older than `AGENT_SCAN_GAP`.
    fn scan_agents(&mut self, cx: &mut Context<Self>) {
        if self
            .agents_scanned
            .is_some_and(|at| at.elapsed() < AGENT_SCAN_GAP)
        {
            return;
        }
        self.agents_scanned = Some(Instant::now());
        let paths = self.worktree_paths();
        cx.spawn(async move |this, cx| {
            let agents = cx
                .background_executor()
                .spawn(async move {
                    let folders: Vec<&std::path::Path> =
                        paths.iter().map(PathBuf::as_path).collect();
                    crate::agents::by_worktree(&crate::agents::running(), &folders)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.agents = agents;
                this.send_tab_labels(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Reload only the working-tree status and the shown file diff.
    fn reload_status(&mut self, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        if !self.status_load.request() {
            return;
        }
        self.status_epoch += 1;
        let epoch = self.status_epoch;
        let git_dir = self.git_dir.clone();
        cx.spawn(async move |this, cx| {
            let status = cx
                .background_executor()
                .spawn(async move { StatusLoad::run(&repo, git_dir.as_deref()) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.status_load.finish() {
                    this.reload_status(cx);
                }
                let _ = this.take_status(epoch, status);
                this.ensure_change_selection(cx);
                this.load_change_diff(cx);
                // This worktree's row in the sidebar.
                this.load_worktree_info(true, cx);
                this.send_tab_labels(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Take the status of the load `epoch`, unless a load that started later
    /// is done already.
    fn take_status(&mut self, epoch: u64, load: StatusLoad) -> anyhow::Result<()> {
        if epoch < self.status_shown {
            return Ok(());
        }
        self.set_status(load.entries?);
        self.status_shown = epoch;
        self.index_seen = load.index;
        self.paused = load.paused;
        Ok(())
    }

    /// Take a new working-tree status. A file that is new in the list, or
    /// whose time on disk moved, flashes in the Changes list while the
    /// window is active. A file that is newly deleted gets the time of now.
    /// Before the first load (`refs_loaded`), no file is new.
    fn set_status(&mut self, status: Vec<StatusEntry>) {
        let (now, flash) = (SystemTime::now(), Instant::now());
        let before: HashMap<&str, Option<SystemTime>> = self
            .status
            .iter()
            .map(|e| (e.path.as_str(), e.modified))
            .collect();
        self.edited.retain(|_, at| at.elapsed() < changes::FLASH);
        let mut deleted_at = HashMap::new();
        for e in &status {
            let old = before.get(e.path.as_str());
            if self.refs_loaded && self.window_active && old != Some(&e.modified) {
                self.edited.insert(e.path.clone(), flash);
            }
            if e.modified.is_some() {
                continue;
            }
            let time = match old {
                Some(None) => self.deleted_at.get(&e.path).copied(),
                _ => self.refs_loaded.then_some(now),
            };
            if let Some(t) = time {
                deleted_at.insert(e.path.clone(), t);
            }
        }
        self.deleted_at = deleted_at;
        self.status = status;
    }

    fn load_log(&mut self, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        self.log_epoch += 1;
        let epoch = self.log_epoch;
        self.log_loading = true;
        let key = self.log_key();
        let target = self.target.clone();
        let query = self.query.clone();
        let foreign = self.foreign_target().map(str::to_string);
        let mut wanted = self.pending_commit.take();
        // A search needs the whole log, and a list that shows already stays.
        let start = (self.query.is_empty() && self.log_of.as_ref() != Some(&key))
            .then(|| (repo.clone(), self.target.clone()));
        cx.spawn(async move |this, cx| {
            let executor = cx.background_executor().clone();
            let load = executor.spawn(async move {
                // The history of one file goes on before its renames.
                let follow = query
                    .single_path()
                    .is_some_and(|p| git::is_file(&repo, &target, p));
                let filter = git::PathFilter {
                    paths: &query.paths,
                    follow,
                };
                let mut commits = git::log(&repo, &target, filter)?;
                if query.needs_messages() {
                    let messages = git::messages(&repo, &target, filter)?;
                    commits.retain(|c| query.matches(c, messages.get(&c.sha)));
                }
                // A commit links only to the parents that are in the list.
                let mut graph = graph::layout(&commits);
                if query.needs_messages() {
                    graph.one_color();
                }
                let picks = match &foreign {
                    Some(r) => git::pick_states(&repo, r)?,
                    None => HashMap::new(),
                };
                anyhow::Ok((commits, graph, picks))
            });
            let result = match start {
                None => load.await,
                Some((repo, target)) => match within(load, executor.timer(LOG_WAIT)).await {
                    Ok(result) => result,
                    Err(load) => {
                        // A long log: its first commits show meanwhile.
                        let start = executor.spawn(async move {
                            let commits = git::log_start(&repo, &target)?;
                            let graph = graph::layout_start(&commits);
                            anyhow::Ok((commits, graph))
                        });
                        match futures::future::select(load, start).await {
                            Either::Left((result, _)) => result,
                            Either::Right((start, load)) => {
                                if let Ok((commits, graph)) = start {
                                    let _ = this.update(cx, |this, cx| {
                                        if epoch == this.log_epoch {
                                            this.show_log_start(
                                                &key,
                                                commits,
                                                graph,
                                                &mut wanted,
                                                cx,
                                            );
                                        }
                                    });
                                }
                                load.await
                            }
                        }
                    }
                },
            };
            let _ = this.update(cx, |this, cx| {
                if epoch != this.log_epoch {
                    return;
                }
                this.log_loading = false;
                this.log_partial = false;
                match result {
                    Ok((commits, graph, picks)) => {
                        if let Some(sha) = this.jump.take()
                            && !commits.iter().any(|c| c.sha == sha)
                        {
                            this.missed_jump(&sha, cx);
                        }
                        this.show_log(key, commits, wanted);
                        this.graph = Rc::new(graph);
                        this.picks = Rc::new(picks);
                        this.load_detail(cx);
                    }
                    Err(e) => this.toast(Some(false), e.to_string(), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The text of the search field changed: search when the typing stops.
    fn search_changed(&mut self, cx: &mut Context<Self>) {
        self.search_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SEARCH_DELAY).await;
            let _ = this.update(cx, |this, cx| this.search_now(cx));
        }));
    }

    fn search_now(&mut self, cx: &mut Context<Self>) {
        self.search_task = None;
        let query = crate::search::Query::parse(&self.search.read(cx).value());
        if query != self.query {
            self.query = query;
            self.load_log(cx);
            cx.notify();
        }
    }

    /// ⌘F: the search field of the History view.
    fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.repo.is_none() {
            return;
        }
        if self.view != View::History {
            self.view = View::History;
            cx.notify();
        }
        self.search.update(cx, |s, cx| s.focus(window, cx));
    }

    /// The history of the file or folder `path`: a search for it in the
    /// history of the shown branch. In History, a second call for the same
    /// path clears the search.
    fn show_file_history(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        let target = match (self.view, &self.review) {
            (View::History, _) => self.target.clone(),
            (View::Review, Some(ui)) => LogTarget::Ref(ui.target.clone()),
            _ => LogTarget::Head,
        };
        let text = if self.shows_history_of(path) {
            String::new()
        } else if path.contains(char::is_whitespace) {
            format!("path:\"{path}\"")
        } else {
            format!("path:{path}")
        };
        self.search
            .update(cx, |s, cx| s.set_value(text, window, cx));
        // The commit that stays selected shows the file at once.
        if let Some(ix) = self.detail.as_ref().and_then(|d| file_at(&d.files, path)) {
            self.detail_file = ix;
            self.highlight_shown(cx);
        }
        self.show_target(target, cx);
        self.search_now(cx);
    }

    /// History shows the history of the file `path`: a search for it, or
    /// for the name that it has after a rename.
    fn shows_history_of(&self, path: &str) -> bool {
        let followed = self
            .cursor
            .and_then(|i| self.commits.get(i))
            .and_then(|c| c.path.as_deref());
        self.view == View::History
            && (self.query.single_path() == Some(path) || followed == Some(path))
    }

    fn load_detail(&mut self, cx: &mut Context<Self>) {
        let running = self.detail_task.take();
        let (Some(repo), Some(commit)) = (
            self.repo.clone(),
            self.cursor.and_then(|i| self.commits.get(i)),
        ) else {
            self.detail = None;
            return;
        };
        // A search for a file shows that file, by its path in the commit.
        let searched = commit
            .path
            .clone()
            .or_else(|| self.query.single_path().map(str::to_string));
        let of = (commit.sha.clone(), searched.clone());
        // A load that still runs: you pass over commits, with a held arrow key
        // for example.
        let passing = running.is_some();
        // Or the list loaded again, and its commit still loads.
        if self.pending_path.is_none()
            && let Some(same) = running.filter(|(o, _)| *o == of)
        {
            self.detail_task = Some(same);
            return;
        }
        if let Some(d) = self.detail.clone().filter(|d| d.sha == commit.sha) {
            if let Some(ix) = self.pending_path.take().and_then(|p| file_at(&d.files, &p)) {
                self.detail_file = ix;
            }
            // The load of another commit may have stopped its colors.
            self.highlight_shown(cx);
            return;
        }
        let wanted = self.pending_path.take();
        let sha = commit.sha.clone();
        // The colors of the commit shown before are not needed any more.
        self.detail_styles.task = None;
        let pending = self.pending_file;
        let shown = self.shown_file_rule("commit", cx);
        let theme = cx.theme().highlight_theme.clone();
        let executor = cx.background_executor().clone();
        let task = cx.spawn(async move |this, cx| {
            if passing {
                cx.background_executor().timer(PASSING_DELAY).await;
            }
            let result = cx
                .background_executor()
                .spawn(async move {
                    let d = git::commit_detail(&repo, &sha)?;
                    let ix = wanted
                        .as_deref()
                        .and_then(|p| file_at(&d.files, p))
                        .or_else(|| pending.filter(|&i| i < d.files.len()))
                        .or_else(|| file_at(&d.files, searched.as_deref()?))
                        .or_else(|| shown(&d.files))
                        .unwrap_or(0);
                    let colors = first_colors(&executor, repo, None, &d, ix, theme).await;
                    anyhow::Ok((d, ix, colors))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.detail_task = None;
                match result {
                    Ok((d, ix, colors)) => {
                        this.pending_file = None;
                        this.detail_file = ix;
                        this.show_first_colors(Shown::Commit, d.sha.clone(), ix, colors, cx);
                        this.detail = Some(Rc::new(d));
                        this.highlight_shown(cx);
                    }
                    Err(e) => this.toast(Some(false), e.to_string(), cx),
                }
                cx.notify();
            });
        });
        self.detail_task = Some((of, task));
    }

    /// Which file a new commit or stash shows first: the first file of the
    /// list `scope`, in the order and view of the settings. For a
    /// background task.
    fn shown_file_rule(
        &self,
        scope: &'static str,
        cx: &App,
    ) -> impl FnOnce(&[FileDiff]) -> Option<usize> + Send + 'static {
        let s = crate::settings::get(cx);
        let (tree, desc) = (s.file_tree, s.file_sort_desc);
        let closed: HashSet<String> = self
            .collapsed_dirs
            .iter()
            .filter(|(list, _)| *list == scope)
            .map(|(_, dir)| dir.clone())
            .collect();
        move |files| {
            files::first(&files::paths(files), tree, desc, &|dir| {
                closed.contains(dir)
            })
        }
    }

    /// Keep a working-tree file selected while there are changes.
    fn ensure_change_selection(&mut self, cx: &App) {
        let valid = self.change_sel.as_ref().is_some_and(|(path, staged)| {
            self.status.iter().any(|e| {
                &e.path == path
                    && if *staged {
                        e.staged.is_some()
                    } else {
                        e.unstaged.is_some()
                    }
            })
        });
        if !valid {
            // The first file shown, or any file when all folders are closed.
            self.change_sel = self.first_change(cx).or_else(|| {
                self.status
                    .first()
                    .map(|e| (e.path.clone(), e.staged.is_some()))
            });
        }
    }

    /// The diff of the selected working-tree file is not there yet. A diff
    /// that loads again, after a save, does not count.
    fn change_loading(&self) -> bool {
        self.change_task.is_some() && self.change_of != self.change_sel
    }

    fn load_change_diff(&mut self, cx: &mut Context<Self>) {
        self.change_task = None;
        let (Some(repo), Some((path, staged))) = (self.repo.clone(), self.change_sel.clone())
        else {
            self.change_diff = None;
            return;
        };
        let Some(entry) = self.status.iter().find(|e| e.path == path).cloned() else {
            self.change_diff = None;
            return;
        };
        // The file that shows already, after a save for example, waits for its
        // colors: without them for a moment, it would flicker.
        let shown = self.change_diff.as_ref().is_some_and(|d| d.path == path);
        let of = (path, staged);
        let theme = cx.theme().highlight_theme.clone();
        let executor = cx.background_executor().clone();
        self.change_task =
            Some(cx.spawn(async move |this, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        let Some(diff) = git::file_diff(&repo, &entry, staged)? else {
                            return anyhow::Ok((None, None));
                        };
                        let worktree = (!staged).then(|| repo.root.clone());
                        let task = file_colors(&executor, repo, worktree, diff.clone(), theme);
                        let colors = if shown {
                            Ok(task.await)
                        } else {
                            within(task, executor.timer(COLORS_WAIT)).await
                        };
                        anyhow::Ok((Some(diff), Some(colors)))
                    })
                    .await;
                let later =
                    this.update(cx, |this, cx| {
                        let mut later = None;
                        this.change_of = Some(of);
                        match result {
                            Ok((d, colors)) => {
                                // Line numbers change with the diff: drop the selection.
                                let same = this.change_diff.as_ref().zip(d.as_ref()).is_some_and(
                                    |(a, b)| a.path == b.path && a.lines.len() == b.lines.len(),
                                );
                                if !same {
                                    this.line_sel.clear();
                                    this.line_anchor = None;
                                }
                                this.change_diff = d.map(Rc::new);
                                this.change_styles = None;
                                match colors {
                                    Some(Ok(styles)) => this.change_styles = Some(Rc::new(styles)),
                                    Some(Err(task)) => later = Some(task),
                                    None => {}
                                }
                            }
                            Err(e) => this.toast(Some(false), e.to_string(), cx),
                        }
                        cx.notify();
                        later
                    });
                if let Ok(Some(colors)) = later {
                    let styles = colors.await;
                    let _ = this.update(cx, |this, cx| {
                        this.change_styles = Some(Rc::new(styles));
                        cx.notify();
                    });
                }
            }));
    }

    /// Start the syntax colors of the shown file of the commit and of the
    /// stash, where that file has none yet.
    fn highlight_shown(&mut self, cx: &mut Context<Self>) {
        if let Some(d) = self.detail.clone() {
            self.highlight_file(Shown::Commit, &d, self.detail_file, cx);
        }
        if let Some(d) = self.stash_detail.clone() {
            self.highlight_file(Shown::Stash, &d, self.stash_file, cx);
        }
        if let Some((d, ix)) = self
            .review
            .as_ref()
            .and_then(|r| Some((r.diff.clone()?, r.file)))
        {
            self.highlight_file(Shown::Review, &d, ix, cx);
        }
    }

    fn file_styles(&mut self, of: Shown) -> &mut FileStyles {
        match of {
            Shown::Commit => &mut self.detail_styles,
            Shown::Stash => &mut self.stash_styles,
            Shown::Review => &mut self.review_styles,
        }
    }

    fn highlight_file(
        &mut self,
        of: Shown,
        detail: &CommitDetail,
        ix: usize,
        cx: &mut Context<Self>,
    ) {
        let (Some(file), Some(repo)) = (detail.files.get(ix), self.repo.clone()) else {
            return;
        };
        let worktree = match of {
            Shown::Review => self.review.as_ref().and_then(|r| r.worktree.clone()),
            Shown::Commit | Shown::Stash => None,
        };
        let theme = cx.theme().highlight_theme.clone();
        // Pictures, rendered documents and blames do not use these colors.
        let wait = image::picture(file, cx).is_none()
            && !markdown::rendered(file, cx)
            && !(self.blame_on && blame::blameable(file));
        if !self.file_styles(of).select(&detail.sha, ix, wait) {
            return;
        }
        let executor = cx.background_executor();
        let colors = file_colors(executor, repo, worktree, file.clone(), theme);
        self.colors_follow(of, ix, colors, cx);
    }

    /// Start the styles of the new detail `sha` with the colors of its
    /// first file `ix`.
    fn show_first_colors(
        &mut self,
        of: Shown,
        sha: String,
        ix: usize,
        colors: Option<Colors>,
        cx: &mut Context<Self>,
    ) {
        let styles = self.file_styles(of);
        *styles = FileStyles::new(sha, ix);
        match colors {
            Some(Ok(s)) => styles.add(ix, s),
            Some(Err(task)) => self.colors_follow(of, ix, task, cx),
            None => {}
        }
    }

    /// Show file `ix` when `colors` has its colors. After `COLORS_WAIT` it
    /// shows without them, and they follow.
    fn colors_follow(
        &mut self,
        of: Shown,
        ix: usize,
        colors: Task<DiffStyles>,
        cx: &mut Context<Self>,
    ) {
        let sha = self.file_styles(of).sha.clone();
        let task = cx.spawn(async move |this, cx| {
            let limit = cx.background_executor().timer(COLORS_WAIT);
            let computed = match within(colors, limit).await {
                Ok(computed) => computed,
                Err(colors) => {
                    let _ = this.update(cx, |this, cx| {
                        let styles = this.file_styles(of);
                        if styles.sha == sha && styles.visible != ix {
                            styles.visible = ix;
                            cx.notify();
                        }
                    });
                    colors.await
                }
            };
            let _ = this.update(cx, |this, cx| {
                let styles = this.file_styles(of);
                if styles.sha == sha {
                    styles.add(ix, computed);
                    cx.notify();
                }
            });
        });
        // A task for another file stops, if it has not started yet.
        self.file_styles(of).task = Some((ix, task));
    }

    /// Stage, unstage or discard some lines of the shown working-tree diff.
    fn apply_lines(&mut self, chosen: &HashSet<usize>, op: PatchOp, cx: &mut Context<Self>) {
        let Some(file) = self.change_diff.clone() else {
            return;
        };
        let Some(patch) = git::partial_patch(&file, chosen, op) else {
            return;
        };
        self.line_sel.clear();
        self.line_anchor = None;
        let label = match op {
            PatchOp::Stage => "Staging…",
            PatchOp::Unstage => "Unstaging…",
            PatchOp::Discard => "Discarding…",
        };
        self.run_file_op(label, move |repo| git::apply_patch(repo, &patch, op), cx);
    }

    fn confirm_discard_lines(
        &mut self,
        chosen: HashSet<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let n = chosen.len();
        self.confirm(
            "Discard changes?",
            format!(
                "This removes {n} changed line{} from the file on disk. You cannot undo it.",
                history::plural(n)
            ),
            "Discard",
            ButtonVariant::Danger,
            move |this, cx| this.apply_lines(&chosen, PatchOp::Discard, cx),
            window,
            cx,
        );
    }

    fn confirm_discard_files(
        &mut self,
        entries: Vec<StatusEntry>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let body = match entries.as_slice() {
            [one] if one.unstaged == Some(git::Change::Untracked) => format!(
                "This deletes the new file {} from disk. You cannot undo it.",
                one.path
            ),
            [one] => format!(
                "This throws away the unstaged changes of {}. You cannot undo it.",
                one.path
            ),
            many => format!(
                "This throws away the unstaged changes of {} files and deletes the \
                 new ones. You cannot undo it.",
                many.len()
            ),
        };
        self.confirm(
            "Discard changes?",
            body,
            "Discard",
            ButtonVariant::Danger,
            move |this, cx| {
                let entries = entries.clone();
                this.run_file_op("Discarding…", move |repo| git::discard(repo, &entries), cx)
            },
            window,
            cx,
        );
    }

    /// A dialog with Cancel and a confirm button of the kind `ok_variant`:
    /// `Danger` (red) for an action that loses work, `Primary` for a safe
    /// one, such as a restore that Activity can undo.
    #[allow(clippy::too_many_arguments)]
    fn confirm(
        &self,
        title: &str,
        body: String,
        ok: &str,
        ok_variant: ButtonVariant,
        on_ok: impl Fn(&mut GitApp, &mut Context<GitApp>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.entity();
        let on_ok = Rc::new(on_ok);
        let (title, ok): (SharedString, SharedString) =
            (title.to_string().into(), ok.to_string().into());
        window.open_dialog(cx, move |dialog, _, cx| {
            let (this, on_ok) = (this.clone(), on_ok.clone());
            dialog
                .title(title.clone())
                .w(px(420.))
                .child(dialog_body(&body, cx))
                .footer(dialog_footer(ok.clone(), ok_variant, move |_, cx| {
                    this.update(cx, |app, cx| on_ok(app, cx));
                }))
        });
    }

    // -----------------------------------------------------------------------
    // Operations

    /// Run a git operation in the background, show the result, then reload.
    fn run_op(
        &mut self,
        label: &str,
        ok_msg: Option<String>,
        op: impl FnOnce(&Repo) -> anyhow::Result<String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.run_op_then(label, ok_msg, op, Self::reload, cx);
    }

    /// Run an operation that changes only files and the index of this
    /// worktree, such as a stage or a discard: no ref moves, so the
    /// branches and the history stay as they are.
    fn run_file_op(
        &mut self,
        label: &str,
        op: impl FnOnce(&Repo) -> anyhow::Result<()> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.run_op_then(
            label,
            None,
            move |repo| op(repo).map(|_| String::new()),
            |this, cx| {
                // With the changes on disk that came during the operation.
                let mut change = std::mem::take(&mut this.missed);
                let refs = std::mem::take(&mut change.refs);
                change.files = true;
                this.reload_files(&change, cx);
                if refs {
                    let change = DiskChange {
                        refs,
                        ..Default::default()
                    };
                    this.disk_changed(change, cx);
                }
            },
            cx,
        );
    }

    /// Run `op`, then `reload` what it changed, also after an error.
    fn run_op_then(
        &mut self,
        label: &str,
        ok_msg: Option<String>,
        op: impl FnOnce(&Repo) -> anyhow::Result<String> + Send + 'static,
        reload: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        if self.busy.is_some() {
            return;
        }
        self.set_busy(Some(label.to_string().into()), cx);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let result = op(&repo);
                    (result, git::paused(&repo))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.set_busy(None, cx);
                match result {
                    (Ok(_), _) => {
                        if let Some(msg) = ok_msg {
                            this.toast(Some(true), msg, cx);
                        }
                    }
                    (Err(_), Some(p)) => {
                        this.view = View::Changes;
                        this.toast(
                            Some(false),
                            format!(
                                "The {} stopped on a conflict. Resolve the files, \
                                 stage them, then click Continue.",
                                p.name().to_lowercase()
                            ),
                            cx,
                        );
                    }
                    (Err(e), None) => this.toast(Some(false), e.to_string(), cx),
                }
                reload(this, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn head_name(&self) -> String {
        if !self.refs_loaded {
            return "…".into();
        }
        self.head
            .branch
            .clone()
            .unwrap_or_else(|| "detached HEAD".into())
    }

    /// The browsed ref, when it is not the checked-out branch.
    fn foreign_target(&self) -> Option<&str> {
        match &self.target {
            LogTarget::Ref(r) => {
                let head_ref = self.head.branch.as_ref().map(|b| format!("refs/heads/{b}"));
                (head_ref.as_deref() != Some(r.as_str())).then_some(r.as_str())
            }
            _ => None,
        }
    }

    fn show_target(&mut self, target: LogTarget, cx: &mut Context<Self>) {
        let target = match target {
            LogTarget::Ref(r)
                if self.head.branch.as_ref().map(|b| format!("refs/heads/{b}"))
                    == Some(r.clone()) =>
            {
                LogTarget::Head
            }
            t => t,
        };
        self.view = View::History;
        if self.target != target {
            self.target = target;
            self.cursor = None;
            self.selected.clear();
            self.commits = Rc::new(vec![]);
            self.log_of = None;
            self.load_log(cx);
        }
        cx.notify();
    }

    /// What to reopen for the current repository.
    fn repo_state(&self) -> Option<crate::session::RepoState> {
        self.repo.as_ref()?;
        let view = match self.view {
            View::Changes => "changes".to_string(),
            View::Stash(n) => format!("stash:{n}"),
            View::Review if self.review.is_some() => "review".to_string(),
            View::Activity => "activity".to_string(),
            View::Agents => "agents".to_string(),
            View::History | View::Rebase | View::Review => "history".to_string(),
        };
        let target = match &self.target {
            LogTarget::Head => None,
            LogTarget::All => Some("all".to_string()),
            LogTarget::Ref(r) => Some(r.clone()),
        };
        // Until the log and the commit load, keep what was restored.
        let commit = self.pending_commit.clone().or_else(|| {
            self.cursor
                .and_then(|i| self.commits.get(i))
                .map(|c| c.sha.clone())
        });
        Some(crate::session::RepoState {
            view,
            target,
            commit,
            file: self.pending_file.unwrap_or(self.detail_file),
            change: self.change_sel.clone(),
            review: self.review.as_ref().map(|r| crate::session::ReviewState {
                target: r.target.clone(),
                base: r.base.clone(),
                worktree: r.worktree.clone(),
            }),
            viewed: self.viewed_to_save(),
            review_bases: self.review_bases.clone(),
            activity_seen: self.activity_seen,
            pulls: self.prs_expected,
        })
    }

    /// Reopen where this repository was left.
    fn restore_session(&mut self) {
        let Some(root) = self.repo.as_ref().map(|r| r.root.clone()) else {
            return;
        };
        let Some(s) = crate::session::load().repos.remove(&root) else {
            return;
        };
        self.restored = true;
        self.review_bases = s.review_bases;
        self.viewed = s
            .viewed
            .into_iter()
            .map(|(target, keys)| (target, keys.into_iter().collect()))
            .collect();
        // The review loads with the refs.
        self.review = s
            .review
            .map(|r| review::ReviewUi::new(r.target, r.base, r.worktree));
        self.view = match s.view.as_str() {
            "changes" => View::Changes,
            "review" if self.review.is_some() => View::Review,
            "activity" => View::Activity,
            "agents" => View::Agents,
            v => match v.strip_prefix("stash:").and_then(|n| n.parse().ok()) {
                Some(n) => View::Stash(n),
                None => View::History,
            },
        };
        self.target = match s.target.as_deref() {
            None => LogTarget::Head,
            Some("all") => LogTarget::All,
            Some(r) => LogTarget::Ref(r.to_string()),
        };
        self.pending_commit = s.commit;
        self.pending_file = Some(s.file);
        self.change_sel = s.change;
        self.activity_seen = s.activity_seen;
        self.prs_expected = s.pulls;
        self.activity_mark = s.activity_seen.unwrap_or(0);
    }

    /// Start state for automated UI checks:
    /// `GIBBON_BROWSE=<branch>`, `GIBBON_VIEW=changes|all|activity|agents`,
    /// `GIBBON_FILE=<path>` (a changed file), `GIBBON_DIFF=split`,
    /// `GIBBON_REBASE=<sha>`, `GIBBON_STASH=<n>`, `GIBBON_REVIEW=<branch>`,
    /// `GIBBON_DIALOG=new-branch|stash|palette|settings|restore|cleanup`,
    /// `GIBBON_SEARCH=<query>`, `GIBBON_BLAME=1`, `GIBBON_INSPECTOR=1`.
    pub fn apply_check_env(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let var = |k: &str| std::env::var(k).ok();
        if let Some(b) = var("GIBBON_BROWSE") {
            self.browse(&b, cx);
        }
        match var("GIBBON_VIEW").as_deref() {
            Some("changes") => self.view = View::Changes,
            Some("all") => self.show_target(LogTarget::All, cx),
            Some("activity") => self.show_activity(cx),
            Some("agents") => self.view = View::Agents,
            _ => {}
        }
        if let Some(f) = var("GIBBON_FILE") {
            self.change_sel = Some((f, false));
        }
        if var("GIBBON_DIFF").as_deref() == Some("split") {
            // For this run only: not saved.
            cx.global_mut::<crate::settings::Settings>().split_diff = true;
        }
        if let Some(sha) = var("GIBBON_REBASE") {
            self.start_rebase(sha, cx);
        }
        if let Some(b) = var("GIBBON_REVIEW") {
            self.check_review = Some(if b.starts_with("refs/") {
                b
            } else {
                format!("refs/heads/{b}")
            });
        }
        if let Some(n) = var("GIBBON_STASH").and_then(|n| n.parse().ok()) {
            self.view = View::Stash(n);
        }
        if let Some(q) = var("GIBBON_SEARCH") {
            self.search.update(cx, |s, cx| s.set_value(q, window, cx));
            self.search_now(cx);
        }
        self.blame_on = var("GIBBON_BLAME").is_some();
        self.check_dialog = var("GIBBON_DIALOG");
        self.check_inspector = var("GIBBON_INSPECTOR").is_some();
    }

    /// Browse a branch by short name, before the refs have loaded.
    pub fn browse(&mut self, name: &str, cx: &mut Context<Self>) {
        let refname = if name.starts_with("refs/") {
            name.to_string()
        } else {
            format!("refs/heads/{name}")
        };
        self.show_target(LogTarget::Ref(refname), cx);
    }

    fn switch_branch(&mut self, branch: Branch, cx: &mut Context<Self>) {
        let name = branch.name.clone();
        self.target = LogTarget::Head;
        self.run_op(
            "Switching…",
            Some(format!("Switched to {name}")),
            move |repo| git::switch(repo, &branch).map(|_| String::new()),
            cx,
        );
    }

    /// Selected commits that can be picked into HEAD, oldest first.
    fn pickable_selection(&self) -> Vec<String> {
        let mut ixs: Vec<usize> = self.selected.iter().copied().collect();
        ixs.sort_unstable_by(|a, b| b.cmp(a));
        ixs.into_iter()
            .filter_map(|i| self.commits.get(i))
            .filter(|c| self.picks.get(&c.sha) == Some(&PickState::Pickable))
            .map(|c| c.sha.clone())
            .collect()
    }

    fn pick_selected(&mut self, cx: &mut Context<Self>) {
        let shas = self.pickable_selection();
        let merges = shas
            .iter()
            .any(|sha| self.commits.iter().any(|c| &c.sha == sha && c.is_merge()));
        if shas.is_empty() {
            let head = self.head_name();
            self.toast(
                None,
                format!("Select commits that {head} does not have yet."),
                cx,
            );
            return;
        }
        let n = shas.len();
        let msg = format!(
            "Picked {n} commit{} into {}",
            if n == 1 { "" } else { "s" },
            self.head_name()
        );
        self.run_op(
            "Picking…",
            Some(msg),
            move |repo| git::cherry_pick(repo, &shas, merges),
            cx,
        );
    }

    fn fetch(&mut self, cx: &mut Context<Self>) {
        if let Some(show) = &mut self.auto_fetching {
            // The automatic fetch that runs shows its result.
            *show = true;
            return;
        }
        if self.repo.is_some() && self.busy.is_none() {
            self.fetched_at = Some(Instant::now());
        }
        self.run_net_op(
            "Fetching…",
            Some("Fetched all remotes".into()),
            git::fetch,
            cx,
        );
        self.load_prs(cx);
    }

    /// Fetch all remotes when automatic fetch is on and the last fetch is
    /// older than `gap`. It runs next to other operations, and shows no
    /// toast. It shows only its first error until a fetch works again. Also
    /// reload the pull requests. Returns whether a fetch started.
    fn auto_fetch(&mut self, gap: std::time::Duration, cx: &mut Context<Self>) -> bool {
        let Some(repo) = self.repo.clone() else {
            return false;
        };
        if crate::settings::get(cx).auto_fetch == 0
            || self.auto_fetching.is_some()
            || self.busy.is_some()
            || self.fetched_at.is_some_and(|at| at.elapsed() < gap)
        {
            return false;
        }
        self.fetched_at = Some(Instant::now());
        self.auto_fetching = Some(false);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { git::fetch(&repo) })
                .await;
            let _ = this.update(cx, |this, cx| {
                let show = this.auto_fetching.take() == Some(true);
                let failed_before = std::mem::replace(&mut this.auto_fetch_failed, result.is_err());
                match result {
                    Ok(_) if show => this.toast(Some(true), "Fetched all remotes", cx),
                    Err(e) if show || !failed_before => this.toast(Some(false), e.to_string(), cx),
                    _ => {}
                }
                // The watcher reloads the refs that the fetch moved.
                if this._watcher.is_none() {
                    this.reload(cx);
                }
                cx.notify();
            });
        })
        .detach();
        self.load_prs(cx);
        true
    }

    /// Open pull requests from GitHub. Quietly empty for other hosts.
    /// Without an answer, offline for example, the last list stays.
    fn load_prs(&mut self, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        self.prs_loading = true;
        cx.spawn(async move |this, cx| {
            let r = repo.clone();
            let prs = cx
                .background_executor()
                .spawn(async move { crate::github::list(&r) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.repo.as_ref().map(|r| &r.root) == Some(&repo.root) {
                    this.prs_loading = false;
                    if let Ok(prs) = prs {
                        this.prs_expected = !prs.is_empty();
                        this.prs = prs;
                    }
                    this.load_pr_status(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Load the checks, reviews and merge states of the pull requests.
    fn load_pr_status(&mut self, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        if self.prs.is_empty() {
            self.pr_status.clear();
            return;
        }
        self.pr_epoch += 1;
        let epoch = self.pr_epoch;
        // A slow load does not start again on each tick.
        self.pr_status_at = Some(std::time::Instant::now());
        cx.spawn(async move |this, cx| {
            let status = cx
                .background_executor()
                .spawn(async move { crate::github::statuses(&repo) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if epoch != this.pr_epoch {
                    return;
                }
                // Keep the last status when GitHub does not answer.
                if let Ok(status) = status {
                    this.pr_status = status;
                    this.pr_status_at = Some(std::time::Instant::now());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The pull request status is old: a minute while checks run, else
    /// five minutes.
    fn pr_status_due(&self) -> bool {
        use crate::github::CheckState;
        if self.prs.is_empty() {
            return false;
        }
        let running = self
            .pr_status
            .values()
            .any(|s| s.checks.state() == Some(CheckState::Pending));
        let every = if running {
            PR_TICK_RUNNING
        } else {
            PR_TICK_IDLE
        };
        self.pr_status_at.is_none_or(|at| at.elapsed() >= every)
    }

    /// Fetch a pull request's head and browse it like a branch, or with
    /// `review` review it against its base branch.
    fn browse_pr(&mut self, pr: crate::github::PullRequest, review: bool, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        if self.busy.is_some() {
            return;
        }
        self.set_busy(Some(format!("Fetching #{}…", pr.number).into()), cx);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let p = pr.clone();
            let result = cx
                .background_executor()
                .spawn(async move { crate::github::fetch(&repo, &p) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.set_busy(None, cx);
                match result {
                    Ok(()) if review => this.start_pr_review(&pr, cx),
                    Ok(()) => this.show_target(LogTarget::Ref(pr.refname()), cx),
                    Err(e) => this.toast(Some(false), e.to_string(), cx),
                }
                this.reload_missed(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn pull(&mut self, cx: &mut Context<Self>) {
        self.run_net_op("Pulling…", Some("Pulled".into()), git::pull, cx);
    }

    fn push(&mut self, cx: &mut Context<Self>) {
        let head = self.head.clone();
        self.run_net_op(
            "Pushing…",
            Some("Pushed".into()),
            move |repo| git::push(repo, &head),
            cx,
        );
    }

    /// Commit the staged changes, or with Amend on, replace the last commit.
    /// An amend of a commit that the upstream has asks first.
    fn commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.repo.is_none() || self.busy.is_some() {
            return;
        }
        let amend = self.amend.is_some();
        if !amend && !self.status.iter().any(|e| e.staged.is_some()) {
            self.toast(None, "Stage the changes to commit first.", cx);
            return;
        }
        if self.message.read(cx).value().trim().is_empty() {
            self.toast(None, "Write a commit message first.", cx);
            return;
        }
        let upstream = self.head.upstream.clone().filter(|_| self.head.ahead == 0);
        let Some(upstream) = upstream.filter(|_| amend) else {
            return self.commit_now(window, cx);
        };
        let this = cx.entity();
        window.open_dialog(cx, move |dialog, _, _| {
            let this = this.clone();
            dialog
                .title("Amend a pushed commit?")
                .w(px(420.))
                .child(div().text_size(rems(text::BODY)).child(format!(
                    "The last commit is on {upstream} already. After the amend, a push \
                     needs git push --force-with-lease, which Gibbon does not do."
                )))
                .footer(dialog_footer(
                    "Amend".into(),
                    ButtonVariant::Danger,
                    move |window, cx| {
                        this.update(cx, |app, cx| app.commit_now(window, cx));
                    },
                ))
        });
    }

    fn commit_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        let msg = self.message.read(cx).value().to_string();
        let amend = self.amend.is_some();
        self.set_busy(
            Some(
                if amend {
                    "Amending…"
                } else {
                    "Committing…"
                }
                .into(),
            ),
            cx,
        );
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    if amend {
                        git::amend(&repo, &msg)
                    } else {
                        git::commit(&repo, &msg)
                    }
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.set_busy(None, cx);
                match result {
                    Ok(_) => {
                        this.amend = None;
                        this.message.update(cx, |m, cx| m.set_value("", window, cx));
                        let done = if amend {
                            "Amended the last commit"
                        } else {
                            "Committed"
                        };
                        this.toast(Some(true), done, cx);
                    }
                    Err(e) => this.toast(Some(false), e.to_string(), cx),
                }
                this.reload(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Turn Amend on or off. On, an empty message box gets the message of
    /// the last commit. Off, a message that was not changed goes away.
    fn set_amend(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !on {
            if let Some(last) = self.amend.take()
                && self.message.read(cx).value() == last
            {
                self.message.update(cx, |m, cx| m.set_value("", window, cx));
            }
            cx.notify();
            return;
        }
        let Some(repo) = self.repo.clone() else {
            return;
        };
        self.amend = Some(String::new());
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let last = cx
                .background_executor()
                .spawn(async move { git::last_message(&repo) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                // Amend went off while the message loaded.
                if this.amend.is_none() {
                    return;
                }
                match last {
                    Ok(last) => {
                        if this.message.read(cx).value().trim().is_empty() {
                            let text = last.clone();
                            this.message
                                .update(cx, |m, cx| m.set_value(text, window, cx));
                        }
                        this.amend = Some(last);
                    }
                    Err(e) => {
                        this.amend = None;
                        this.toast(Some(false), e.to_string(), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // -----------------------------------------------------------------------
    // Rendering

    /// The title bar's part for this tab: the branch, what runs, and Fetch,
    /// Pull and Push.
    pub(super) fn render_repo_actions(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let muted = t.colors.muted_foreground;
        let this = cx.entity();
        let branch_label = self.head_name();
        let locals: Vec<Branch> = self
            .branches
            .iter()
            .filter(|b| b.kind == RefKind::Local)
            .take(40)
            .cloned()
            .collect();
        let switch_this = this;
        let branch_button = button("title-branch")
            .ghost()
            .large()
            .off(self.repo.is_none())
            .child(
                h_flex()
                    .gap_1p5()
                    .child(
                        Icon::new(IconName::GitBranch)
                            .size(px(14.))
                            .text_color(muted),
                    )
                    .child(branch_label)
                    .child(
                        Icon::new(IconName::ChevronDown)
                            .size(px(12.))
                            .text_color(muted),
                    ),
            )
            .dropdown_menu(move |mut menu, _, _| {
                menu = menu
                    .menu("New Branch…", Box::new(NewBranch))
                    .menu("Clean Up Branches…", Box::new(CleanUpBranches))
                    .separator()
                    .label("Switch branch")
                    .max_h(px(420.))
                    .scrollable(true);
                for b in &locals {
                    let (branch, this) = (b.clone(), switch_this.clone());
                    menu = menu.item(
                        PopupMenuItem::new(b.name.clone())
                            .checked(b.is_head)
                            .on_click(move |_, _, cx| {
                                let branch = branch.clone();
                                this.update(cx, |app, cx| app.switch_branch(branch, cx));
                            }),
                    );
                }
                menu
            });

        // The commits to pull or push, in an accent pill as the count of new
        // moves beside Activity.
        let accent = t.colors.primary;
        let count = |n: u32| {
            (n > 0).then(|| {
                div()
                    .px_1p5()
                    .rounded_full()
                    .bg(accent.opacity(0.16))
                    .text_color(accent)
                    .text_size(rems(0.85))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(n.to_string())
            })
        };
        let no_repo = self.repo.is_none();
        let busy = self.busy.clone();
        h_flex()
            .flex_none()
            .h_full()
            .gap_0p5()
            .items_center()
            .when_some(busy, |d, b| {
                d.child(
                    h_flex()
                        .gap_1p5()
                        .mr_2()
                        .text_size(rems(text::SMALL))
                        .text_color(muted)
                        .child(busy_spinner(muted))
                        .child(b),
                )
            })
            .child(branch_button)
            .child(div().w(px(1.)).h(px(16.)).mx_1().bg(t.colors.border))
            .child(
                button("fetch")
                    .ghost()
                    .large()
                    .off(no_repo)
                    .tooltip("Fetch all remotes  ⇧⌘F")
                    .child(
                        h_flex()
                            .gap_1()
                            .child(if self.auto_fetching.is_some() {
                                busy_spinner(muted).with_size(px(14.)).into_any_element()
                            } else {
                                Icon::new(IconName::RefreshCw)
                                    .size(px(14.))
                                    .into_any_element()
                            })
                            .child("Fetch"),
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.fetch(cx))),
            )
            .child(
                button("pull")
                    .ghost()
                    .large()
                    .off(no_repo)
                    .tooltip("Pull  ⇧⌘P")
                    .child(
                        h_flex()
                            .gap_1()
                            .child(Icon::new(IconName::ArrowDownToLine).size(px(14.)))
                            .child("Pull")
                            .children(count(self.head.behind)),
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.pull(cx))),
            )
            .child(
                button("push")
                    .ghost()
                    .large()
                    .off(no_repo)
                    .tooltip("Push  ⌘P")
                    .child(
                        h_flex()
                            .gap_1()
                            .child(Icon::new(IconName::ArrowUpFromLine).size(px(14.)))
                            .child("Push")
                            .children(count(self.head.ahead)),
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.push(cx))),
            )
    }

    fn render_status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let path = self
            .repo
            .as_ref()
            .map(|r| crate::clone::tilde(&r.root))
            .unwrap_or_default();
        let n = self.commits.len();
        let commits = if !self.refs_loaded || self.log_pending() {
            "Loading history…".to_string()
        } else if !self.query.is_empty() {
            format!("{} matching commit{}", fmt_int(n), history::plural(n))
        } else if n >= git::LOG_LIMIT {
            format!("{} commits (limit)", fmt_int(n))
        } else {
            format!("{} commits", fmt_int(n))
        };
        // What runs now: its label, its time, and Stop for the network.
        let running = match (&self.busy, self.auto_fetching.is_some()) {
            (Some(label), _) => Some((
                label.clone(),
                self.busy_since.map(|at| at.elapsed().as_secs()),
                self.busy_net,
            )),
            (None, true) => Some(("Fetching…".into(), None, true)),
            (None, false) => None,
        };
        h_flex()
            .h(px(26.))
            .flex_none()
            .px_3()
            .gap_3()
            .border_t_1()
            .border_color(t.colors.border)
            .bg(t.colors.status_bar)
            .text_size(rems(text::CAPTION))
            .text_color(t.colors.muted_foreground)
            .when_some(running, |d, (label, secs, net)| {
                d.child(
                    h_flex()
                        .flex_none()
                        .gap_1p5()
                        .text_color(t.colors.foreground)
                        .child(busy_spinner(t.colors.muted_foreground).with_size(px(12.)))
                        .child(label)
                        // A short operation shows no time.
                        .when_some(secs.filter(|&s| s >= 2), |d, s| {
                            d.child(
                                div()
                                    .text_color(t.colors.muted_foreground)
                                    .child(format!("{s} s")),
                            )
                        })
                        .when(net, |d| {
                            d.child(
                                button("stop-network")
                                    .ghost()
                                    .xsmall()
                                    .label("Stop")
                                    .tooltip("Stop the fetch, pull or push")
                                    .on_click(cx.listener(|this, _, _, cx| this.stop_network(cx))),
                            )
                        }),
                )
            })
            .child(div().flex_1().truncate().child(path))
            .when(self.repo.is_some(), |d| d.child(commits))
            .when_some(self.head.sha.as_ref(), |d, sha| {
                d.child(
                    div()
                        .font_family(crate::theme::mono_font(cx))
                        .child(sha[..sha.len().min(7)].to_string()),
                )
            })
    }
}

/// What a tab asks of the window around it.
pub(super) enum AppEvent {
    /// Open this repository in a tab, or show its tab.
    Open(PathBuf),
    /// Open this worktree in a tab, on its Changes view when it is new, or
    /// show its tab.
    OpenWorktree(PathBuf),
    /// This worktree is gone: close its tab.
    Forget(PathBuf),
    /// What the tabs of these worktrees show (see `agents::TabLabel`).
    Labels(Vec<(PathBuf, agents::TabLabel)>),
    /// A git operation started (true) or ended (false).
    Busy(bool),
    /// Show a toast: success (true), error (false) or information (None).
    Toast(Option<bool>, String),
}

impl EventEmitter<AppEvent> for GitApp {}

impl Render for GitApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(debug_assertions)]
        if std::mem::take(&mut self.check_inspector) {
            window.defer(cx, |window, cx| window.toggle_inspector(cx));
        }
        // The restore dialog waits for the moves, the cleanup for the refs.
        let waits = match self.check_dialog.as_deref() {
            Some("restore") => self.moves.is_empty(),
            Some("cleanup") => !self.refs_loaded,
            _ => false,
        };
        if let Some(which) = self.check_dialog.take_if(|_| !waits) {
            match which.as_str() {
                "new-branch" => self.new_branch_dialog(None, window, cx),
                "stash" => self.stash_dialog(window, cx),
                "palette" => self.open_palette(window, cx),
                "settings" => settings_ui::open_settings(window, cx),
                "restore" => self.check_restore_dialog(window, cx),
                "cleanup" => self.cleanup_dialog(window, cx),
                _ => {}
            }
        }
        let body = match (&self.repo, self.view) {
            (None, _) => div().into_any_element(),
            (Some(_), view) => {
                let shown = match view {
                    View::Changes => self.render_changes(cx).into_any_element(),
                    View::History => self.render_history(cx).into_any_element(),
                    View::Stash(i) => self.render_stash(i, cx),
                    View::Rebase => self.render_rebase(cx),
                    View::Review => self.render_review(cx),
                    View::Activity => self.render_activity(cx),
                    View::Agents => self.render_agents(cx),
                };
                if crate::settings::get(cx).hide_sidebar {
                    div().size_full().child(shown).into_any_element()
                } else {
                    split("main-split", false)
                        .child(
                            split_panel("main-split", 250., 190.0..420., cx)
                                .child(self.pane(Part::Sidebar, cx)),
                        )
                        .child(resizable_panel().child(shown))
                        .into_any_element()
                }
            }
        };
        v_flex()
            .id("git-app")
            .key_context("GitApp")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Refresh, _, cx| {
                this.reload(cx);
                this.load_prs(cx);
            }))
            .on_action(cx.listener(|this, _: &ShowChanges, _, cx| {
                this.view = View::Changes;
                cx.notify();
            }))
            .on_action(
                cx.listener(|this, _: &ShowHistory, _, cx| this.show_target(LogTarget::Head, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ShowAllBranches, _, cx| {
                    this.show_target(LogTarget::All, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &ShowActivity, _, cx| this.show_activity(cx)))
            .on_action(cx.listener(|this, _: &ShowAgents, _, cx| this.show_agents(cx)))
            .on_action(
                cx.listener(|this, _: &SearchHistory, window, cx| this.focus_search(window, cx)),
            )
            .on_action(cx.listener(|this, _: &ToggleBlame, _, cx| this.toggle_blame(cx)))
            .on_action(cx.listener(|this, _: &Fetch, _, cx| this.fetch(cx)))
            .on_action(cx.listener(|this, _: &Pull, _, cx| this.pull(cx)))
            .on_action(cx.listener(|this, _: &Push, _, cx| this.push(cx)))
            .on_action(cx.listener(|this, _: &CommitChanges, window, cx| this.commit(window, cx)))
            .on_action(
                cx.listener(|this, _: &TogglePalette, window, cx| this.open_palette(window, cx)),
            )
            .on_action(cx.listener(|this, _: &StashChanges, window, cx| {
                if this.repo.is_some() {
                    this.stash_dialog(window, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &NewBranch, window, cx| {
                if this.repo.is_some() {
                    this.new_branch_dialog(None, window, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &CleanUpBranches, window, cx| {
                if this.refs_loaded {
                    this.cleanup_dialog(window, cx)
                }
            }))
            .size_full()
            .child(div().flex_1().min_h_0().child(body))
            .child(self.render_status_bar(cx))
    }
}

/// What a segment shows: a word, or an icon with a tooltip.
#[derive(Clone, Copy)]
pub(super) enum Segment {
    Text(&'static str),
    Icon(IconName, &'static str),
}

impl From<&'static str> for Segment {
    fn from(text: &'static str) -> Self {
        Segment::Text(text)
    }
}

/// A segmented control: the chosen option is an accent pill.
pub(super) fn segmented<L: Into<Segment> + Copy, T: Copy + PartialEq + 'static>(
    id: &'static str,
    options: &[(L, T)],
    current: T,
    on_change: impl Fn(T, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Stateful<Div> {
    let t = cx.theme();
    let on_change = Rc::new(on_change);
    h_flex()
        .id(id)
        .flex_none()
        .p(px(2.))
        .gap(px(2.))
        .rounded(px(RADIUS_MD))
        .bg(t.colors.border)
        .children(options.iter().enumerate().map(|(i, &(label, value))| {
            let selected = value == current;
            let cb = on_change.clone();
            let (content, tip) = match label.into() {
                Segment::Text(text) => (text.into_any_element(), None),
                Segment::Icon(icon, tip) => {
                    (Icon::new(icon).size(px(14.)).into_any_element(), Some(tip))
                }
            };
            div()
                .id((id, i))
                .h(px(22.))
                .px_2()
                .flex()
                .items_center()
                .rounded(px(RADIUS_SM))
                .text_size(rems(text::SMALL))
                .cursor_pointer()
                .when(selected, |d| {
                    d.bg(t.colors.primary)
                        .text_color(t.colors.primary_foreground)
                        .font_weight(FontWeight::MEDIUM)
                })
                .when(!selected, |d| {
                    d.text_color(t.colors.muted_foreground)
                        .hover(|d| d.text_color(t.colors.foreground))
                })
                .child(content)
                .when_some(tip, |d, tip| {
                    d.tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(tip).build(window, cx)
                    })
                })
                .on_click(move |_, window, cx| cb(value, window, cx))
        }))
}

/// A one-line text field. The kit's fields have text smaller than the rows
/// (0.875 rem). These have the text of the rows and are at least 2 rem
/// high, so they scale with the UI size. Buttons with text use the kit's
/// `large` size for the same reason: it is 2 rem high, with 1 rem text.
fn field(state: &Entity<InputState>) -> Input {
    Input::new(state)
        .small()
        .min_h(rems(2.))
        .text_size(rems(1.))
}

/// The steps of interface text, in rems: one rem is the interface text
/// size of Settings, so all steps grow with it. Code text has its own size
/// (`code_size`).
pub(super) mod text_steps {
    /// Section labels, counts, badges and the status bar.
    pub const CAPTION: f32 = 11. / 13.;
    /// Details under a row, hints and secondary lines.
    pub const SMALL: f32 = 12. / 13.;
    /// Rows, fields and buttons.
    pub const BODY: f32 = 1.;
    /// The title of the welcome screen.
    pub const TITLE: f32 = 22. / 13.;
}

/// The turning circle that shows a git operation runs. It stands still when
/// macOS reduces motion.
fn busy_spinner(color: Hsla) -> Spinner {
    Spinner::new()
        .icon(Icon::new(IconName::LoaderCircle))
        .with_size(px(13.))
        .color(color)
}

/// A split of the tab that remembers the size of its first panel: a drag
/// saves it in the settings, and `split_panel` starts there.
fn split(id: &'static str, vertical: bool) -> ResizablePanelGroup {
    let group = if vertical {
        v_resizable(id)
    } else {
        h_resizable(id)
    };
    group.on_resize(move |state, _, cx| {
        let Some(size) = state.read(cx).sizes().first().copied() else {
            return;
        };
        let size = f32::from(size).round();
        crate::settings::update_layout(cx, |s| {
            s.panes.insert(id.to_string(), size);
        });
    })
}

/// The first panel of the split `id`, at the size it was last dragged to,
/// else at `default`.
fn split_panel(
    id: &'static str,
    default: f32,
    range: std::ops::Range<f32>,
    cx: &App,
) -> ResizablePanel {
    let size = split_size(id, default, range.clone(), cx);
    resizable_panel()
        .size(px(size))
        .size_range(px(range.start)..px(range.end))
}

/// The size of the first panel of the split `id` (see `split_panel`).
fn split_size(id: &'static str, default: f32, range: std::ops::Range<f32>, cx: &App) -> f32 {
    crate::settings::get(cx)
        .panes
        .get(id)
        .copied()
        .unwrap_or(default)
        .clamp(range.start, range.end)
}

/// The body of a confirm dialog, in the muted color under its title. The
/// first paragraph says what happens. Later paragraphs (after a blank line)
/// are details, smaller. Words wrap at spaces only, so a ref name such as
/// `claude/badges` stays on one line.
fn dialog_body(body: &str, cx: &App) -> Div {
    let muted = cx.theme().colors.muted_foreground;
    v_flex()
        .gap_2()
        .text_color(muted)
        .children(body.split("\n\n").enumerate().map(|(i, para)| {
            div()
                .flex()
                .flex_wrap()
                .gap_x(rems(0.25))
                .text_size(px(if i == 0 { 13. } else { 12. }))
                .children(
                    para.split_whitespace()
                        .map(|w| div().whitespace_nowrap().child(w.to_string())),
                )
        }))
}

/// Cancel and a confirm button, right-aligned; both close the dialog.
fn dialog_footer(
    ok: SharedString,
    variant: ButtonVariant,
    on_ok: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    h_flex()
        .w_full()
        .justify_end()
        .gap_2()
        .child(
            button("dialog-cancel")
                .label("Cancel")
                .on_click(|_, window, cx| window.close_dialog(cx)),
        )
        .child(
            button("dialog-ok")
                .with_variant(variant)
                .label(ok)
                .on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    on_ok(window, cx);
                }),
        )
}

/// The colors of file `ix` of `detail`. None without that file. `worktree`
/// as in `highlight::texts`. For a background task.
async fn first_colors(
    executor: &BackgroundExecutor,
    repo: Repo,
    worktree: Option<PathBuf>,
    detail: &CommitDetail,
    ix: usize,
    theme: Arc<HighlightTheme>,
) -> Option<Colors> {
    let file = detail.files.get(ix)?.clone();
    let task = file_colors(executor, repo, worktree, file, theme);
    Some(within(task, executor.timer(COLORS_WAIT)).await)
}

/// Start to compute the colors of `file`. `worktree` as in
/// `highlight::texts`.
fn file_colors(
    executor: &BackgroundExecutor,
    repo: Repo,
    worktree: Option<PathBuf>,
    file: FileDiff,
    theme: Arc<HighlightTheme>,
) -> Task<DiffStyles> {
    executor.spawn(async move {
        let texts = highlight::texts(&repo, &file, worktree.as_deref());
        highlight::compute(&file, &theme, &texts)
    })
}

/// The result of `work`, or `work` itself when `limit` ends first: it still
/// runs, and gives its result later.
async fn within<W: Future + Unpin>(work: W, limit: impl Future + Unpin) -> Result<W::Output, W> {
    match futures::future::select(work, limit).await {
        Either::Left((result, _)) => Ok(result),
        Either::Right((_, work)) => Err(work),
    }
}

/// The file of `files` at `path`, or before its rename, else the first
/// file in the folder `path`.
fn file_at(files: &[FileDiff], path: &str) -> Option<usize> {
    let folder = format!("{}/", path.trim_end_matches('/'));
    files
        .iter()
        .position(|f| f.path == path || f.old_path.as_deref() == Some(path))
        .or_else(|| files.iter().position(|f| f.path.starts_with(&folder)))
}

/// 1234567 -> "1,234,567".
fn fmt_int(n: usize) -> String {
    let digits = n.to_string();
    let groups: Vec<&str> = digits
        .as_bytes()
        .rchunks(3)
        .rev()
        .map(|g| std::str::from_utf8(g).unwrap_or_default())
        .collect();
    groups.join(",")
}

/// Seconds since 1970.
fn now() -> i64 {
    chrono::Local::now().timestamp()
}

/// A short age for narrow rows: "now", "3m", "5h", "2d", then a date.
fn fmt_age(ts: i64) -> String {
    use chrono::{Local, TimeZone as _};
    let Some(at) = Local.timestamp_opt(ts, 0).single() else {
        return String::new();
    };
    match (Local::now() - at).num_seconds() {
        s if s < 60 => "now".into(),
        s if s < 3600 => format!("{}m", s / 60),
        s if s < 86_400 => format!("{}h", s / 3600),
        s if s < 7 * 86_400 => format!("{}d", s / 86_400),
        _ => at.format("%b %-d").to_string(),
    }
}

/// "3m ago" within a week, then a date.
fn fmt_time(ts: i64) -> String {
    use chrono::{Local, TimeZone as _};
    let Some(at) = Local.timestamp_opt(ts, 0).single() else {
        return String::new();
    };
    let secs = (Local::now() - at).num_seconds();
    match secs {
        s if s < 60 => "just now".into(),
        s if s < 3600 => format!("{}m ago", s / 60),
        s if s < 86_400 => format!("{}h ago", s / 3600),
        s if s < 7 * 86_400 => format!("{}d ago", s / 86_400),
        _ if at.format("%Y").to_string() == Local::now().format("%Y").to_string() => {
            at.format("%b %-d").to_string()
        }
        _ => at.format("%b %-d, %Y").to_string(),
    }
}

fn fmt_full_time(ts: i64) -> String {
    use chrono::{Local, TimeZone as _};
    Local
        .timestamp_opt(ts, 0)
        .single()
        .map(|at| at.format("%a, %b %-d %Y at %H:%M").to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::{DiffStyles, FileStyles, Task, within};
    use futures::channel::oneshot;
    use futures::executor::block_on;
    use std::future::{pending, ready};

    #[test]
    fn work_that_ends_in_time_gives_its_result() {
        assert_eq!(block_on(within(ready(1), pending::<()>())).ok(), Some(1));
    }

    #[test]
    fn work_past_the_limit_goes_on() {
        let (done, work) = oneshot::channel();
        let Err(work) = block_on(within(work, ready(()))) else {
            panic!("the work has no result yet");
        };
        done.send(2).unwrap();
        assert_eq!(block_on(work), Ok(2));
    }

    #[test]
    fn a_file_shows_when_it_has_its_colors() {
        let mut styles = FileStyles::default();
        // The first file of a commit has no file before it.
        assert!(styles.select("a", 0, true));
        assert_eq!(styles.visible("a", 0), 0);
        styles.add(0, DiffStyles::default());

        assert!(styles.select("a", 1, true));
        assert_eq!(styles.visible("a", 1), 0);
        styles.add(1, DiffStyles::default());
        assert_eq!(styles.visible("a", 1), 1);

        // Its colors are there already.
        assert!(!styles.select("a", 0, true));
        assert_eq!(styles.visible("a", 0), 0);
    }

    #[test]
    fn a_picture_shows_without_a_wait() {
        let mut styles = FileStyles::new("a".into(), 0);
        assert!(styles.select("a", 1, false));
        assert_eq!(styles.visible("a", 1), 1);
    }

    #[test]
    fn a_new_selection_stops_the_task_of_another_file() {
        let mut styles = FileStyles::new("a".into(), 0);
        styles.add(0, DiffStyles::default());
        assert!(styles.select("a", 1, true));
        styles.task = Some((1, Task::ready(())));
        // The same file again: its task goes on.
        assert!(!styles.select("a", 1, true));
        assert!(styles.task.is_some());
        // Back to the first file: file 1 must not take its place later.
        assert!(!styles.select("a", 0, true));
        assert!(styles.task.is_none());
    }

    #[test]
    fn another_commit_shows_its_own_file() {
        let mut styles = FileStyles::new("a".into(), 3);
        assert_eq!(styles.visible("b", 1), 1);
        assert!(styles.select("b", 1, true));
        assert_eq!(styles.visible("b", 1), 1);
    }
}
