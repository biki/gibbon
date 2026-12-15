use std::path::PathBuf;

use gpui_kit::assets::AllAssets;
use gpui_kit::component::TitleBar;
use gpui_kit::*;

mod agents;
mod app;
mod clone;
mod fonts;
mod git;
mod github;
mod graph;
mod highlight;
mod recent;
mod search;
mod session;
mod settings;
mod theme;
mod update;
mod watch;

actions!(
    gibbon,
    [
        Quit,
        HideApp,
        OpenRepo,
        CloneRepo,
        CloseTab,
        NextTab,
        PrevTab,
        Refresh,
        ShowChanges,
        ShowHistory,
        ShowAllBranches,
        ShowActivity,
        ShowAgents,
        SearchHistory,
        Fetch,
        Pull,
        Push,
        CommitChanges,
        NewBranch,
        CleanUpBranches,
        StashChanges,
        TogglePalette,
        OpenSettings,
        CheckForUpdates,
        ToggleWordWrap,
        ToggleBlame,
        SelectPrev,
        SelectNext,
        Activate,
        ToggleStage,
        ToggleSidebar,
    ]
);

fn main() {
    // Started from Finder, the app gets a minimal PATH: add Homebrew so
    // `git` and `gh` resolve as they do in the terminal.
    let path = std::env::var("PATH").unwrap_or_default();
    let extra: Vec<&str> = ["/opt/homebrew/bin", "/usr/local/bin"]
        .into_iter()
        .filter(|p| !path.split(':').any(|q| q == *p))
        .collect();
    if !extra.is_empty() {
        let full = format!("{}:{path}", extra.join(":"));
        // SAFETY: no other threads exist yet.
        unsafe { std::env::set_var("PATH", full) };
    }
    migrate_data_dir();
    highlight::register_languages();
    // `gibbon <path>` opens that repository in a tab, next to the tabs of
    // the last session.
    let arg = std::env::args().nth(1).map(PathBuf::from);
    let app = gpui_kit::application().with_assets(AllAssets);
    app.run(move |cx: &mut App| {
        gpui_kit::init(cx);
        bind_keys(cx);
        install_menus(cx);
        let mut set = settings::load();
        if background() {
            // UI checks stay off the network.
            set.auto_fetch = 0;
        }
        cx.set_global(set);
        if let Err(e) = fonts::load(cx) {
            eprintln!("font load error: {e:#}");
        }
        theme::apply(cx);
        update::start(cx);
        open_window(cx, arg.clone());
        if !no_activate() {
            cx.activate(true);
        }
    });
}

/// Settings and recent repositories lived in `gittool/` before the rename.
fn migrate_data_dir() {
    let Some(base) = dirs::data_dir() else { return };
    let (old, new) = (base.join("gittool"), base.join("gibbon"));
    if old.is_dir() && !new.exists() {
        let _ = std::fs::rename(old, new);
    }
}

/// `GIBBON_BACKGROUND=1`: never take focus (automated UI checks).
fn background() -> bool {
    std::env::var_os("GIBBON_BACKGROUND").is_some()
}

/// `GIBBON_NO_ACTIVATE=1` (set by the dev loop on restarts): open the window
/// without taking focus from the editor.
fn no_activate() -> bool {
    background() || std::env::var_os("GIBBON_NO_ACTIVATE").is_some()
}

fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-h", HideApp, None),
        KeyBinding::new("cmd-o", OpenRepo, Some("Workspace")),
        KeyBinding::new("cmd-shift-o", CloneRepo, Some("Workspace")),
        KeyBinding::new("cmd-w", CloseTab, Some("Workspace")),
        // ⇧⌘] and ⇧⌘[, by the typed character or by the key.
        KeyBinding::new("cmd-}", NextTab, Some("Workspace")),
        KeyBinding::new("cmd-{", PrevTab, Some("Workspace")),
        KeyBinding::new("cmd-shift-]", NextTab, Some("Workspace")),
        KeyBinding::new("cmd-shift-[", PrevTab, Some("Workspace")),
        KeyBinding::new("ctrl-tab", NextTab, Some("Workspace")),
        KeyBinding::new("ctrl-shift-tab", PrevTab, Some("Workspace")),
        KeyBinding::new("cmd-r", Refresh, Some("GitApp")),
        KeyBinding::new("cmd-1", ShowChanges, Some("GitApp")),
        KeyBinding::new("cmd-2", ShowHistory, Some("GitApp")),
        KeyBinding::new("cmd-3", ShowAllBranches, Some("GitApp")),
        KeyBinding::new("cmd-4", ShowActivity, Some("GitApp")),
        KeyBinding::new("cmd-5", ShowAgents, Some("GitApp")),
        KeyBinding::new("cmd-f", SearchHistory, Some("GitApp")),
        KeyBinding::new("cmd-shift-f", Fetch, Some("GitApp")),
        KeyBinding::new("cmd-shift-p", Pull, Some("GitApp")),
        KeyBinding::new("cmd-p", Push, Some("GitApp")),
        KeyBinding::new("cmd-enter", CommitChanges, Some("GitApp")),
        KeyBinding::new("cmd-shift-n", NewBranch, Some("GitApp")),
        KeyBinding::new("cmd-alt-s", StashChanges, Some("GitApp")),
        KeyBinding::new("cmd-k", TogglePalette, Some("GitApp")),
        KeyBinding::new("cmd-b", ToggleBlame, Some("GitApp")),
        KeyBinding::new("cmd-\\", ToggleSidebar, None),
        KeyBinding::new("cmd-,", OpenSettings, Some("Workspace")),
        KeyBinding::new("up", SelectPrev, Some("CommitList")),
        KeyBinding::new("down", SelectNext, Some("CommitList")),
        KeyBinding::new("up", SelectPrev, Some("KeyList")),
        KeyBinding::new("down", SelectNext, Some("KeyList")),
        KeyBinding::new("enter", Activate, Some("KeyList")),
        KeyBinding::new("space", ToggleStage, Some("KeyList")),
    ]);
}

fn install_menus(cx: &mut App) {
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &HideApp, cx| cx.hide());
    cx.on_action(|_: &CheckForUpdates, cx| update::check(true, cx));
    cx.on_action(|_: &ToggleSidebar, cx| {
        settings::update_layout(cx, |s| s.hide_sidebar = !s.hide_sidebar);
        cx.refresh_windows();
    });
    cx.on_action(|_: &ToggleWordWrap, cx| {
        settings::update_layout(cx, |s| s.wrap_diff = !s.wrap_diff)
    });
    cx.set_menus([
        Menu::new("Gibbon").items([
            MenuItem::action("Settings…", OpenSettings),
            MenuItem::action("Check for Updates…", CheckForUpdates),
            MenuItem::action("Command Palette…", TogglePalette),
            MenuItem::separator(),
            MenuItem::action("Hide Gibbon", HideApp),
            MenuItem::action("Quit Gibbon", Quit),
        ]),
        Menu::new("File").items([
            MenuItem::action("Open Repository…", OpenRepo),
            MenuItem::action("Clone Repository…", CloneRepo),
            MenuItem::action("Close Tab", CloseTab),
        ]),
        Menu::new("View").items([
            MenuItem::action("Changes", ShowChanges),
            MenuItem::action("History", ShowHistory),
            MenuItem::action("All Branches", ShowAllBranches),
            MenuItem::action("Activity", ShowActivity),
            MenuItem::action("Agents", ShowAgents),
            MenuItem::separator(),
            MenuItem::action("Search History", SearchHistory),
            MenuItem::separator(),
            MenuItem::action("Sidebar", ToggleSidebar),
            MenuItem::action("Word Wrap in Diffs", ToggleWordWrap),
            MenuItem::action("Blame", ToggleBlame),
            MenuItem::separator(),
            MenuItem::action("Refresh", Refresh),
        ]),
        Menu::new("Window").items([
            MenuItem::action("Show Previous Tab", PrevTab),
            MenuItem::action("Show Next Tab", NextTab),
        ]),
        Menu::new("Repository").items([
            MenuItem::action("Fetch", Fetch),
            MenuItem::action("Pull", Pull),
            MenuItem::action("Push", Push),
            MenuItem::separator(),
            MenuItem::action("New Branch…", NewBranch),
            MenuItem::action("Clean Up Branches…", CleanUpBranches),
            MenuItem::action("Stash Changes…", StashChanges),
            MenuItem::action("Commit", CommitChanges),
        ]),
    ]);
}

fn open_window(cx: &mut App, path: Option<PathBuf>) {
    // The last window place, if it is still on a screen.
    let bounds = session::load()
        .window
        .map(|p| {
            Bounds::new(
                point(px(p.x as f32), px(p.y as f32)),
                size(px(p.w as f32), px(p.h as f32)),
            )
        })
        .filter(|b| cx.displays().iter().any(|d| d.bounds().intersects(b)))
        .unwrap_or_else(|| Bounds::centered(None, size(px(1320.), px(840.)), cx));
    // The kit wraps the content in its Root, which hosts dialogs and
    // notifications.
    let result = gpui_kit::open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(900.), px(560.))),
            focus: !no_activate(),
            // Occluded windows stop painting: keep UI-check windows on top.
            kind: if background() {
                WindowKind::PopUp
            } else {
                WindowKind::Normal
            },
            ..TitleBar::window_options()
        },
        cx,
        |window, cx| {
            let view = cx.new(app::Workspace::new);
            view.update(cx, |ws, cx| {
                ws.restore(path, window, cx);
                ws.watch_updates(window, cx);
            });
            window
                .observe_window_appearance(|_, cx| {
                    theme::apply(cx);
                    cx.refresh_windows();
                })
                .detach();
            view.read(cx).focus_handle(cx).focus(window, cx);
            view
        },
    );
    if let Err(e) = result {
        eprintln!("failed to open window: {e}");
    }
}
