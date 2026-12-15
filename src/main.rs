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
mod process;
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

/// `GIBBON_DISPLAY=<name>`: open the window in the middle of the display
/// with that name, if it is connected. For check runs on another display
/// than the one you work on.
fn wanted_display() -> Option<DisplayId> {
    let name = std::env::var("GIBBON_DISPLAY").ok()?;
    let out = std::process::Command::new("osascript")
        .args(["-l", "JavaScript", "-e", SCREENS])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    let id = display_named(&String::from_utf8_lossy(&out.stdout), &name);
    if id.is_none() {
        eprintln!("GIBBON_DISPLAY: no display \"{name}\". The main display opens.");
    }
    id.map(DisplayId::from)
}

/// The connected displays as lines of `<name>\t<number>`. GPUI uses the
/// number (a `CGDirectDisplayID`) as the id of a display on macOS.
const SCREENS: &str = r#"ObjC.import("AppKit"); $.NSScreen.screens.js.map(s => ObjC.unwrap(s.localizedName) + "\t" + ObjC.unwrap(s.deviceDescription.objectForKey("NSScreenNumber"))).join("\n")"#;

/// The number of the display `name` in the lines of `SCREENS`: the same
/// name first, then a name that contains it. Case does not matter.
fn display_named(screens: &str, name: &str) -> Option<u64> {
    let name = name.trim().to_lowercase();
    if name.is_empty() {
        return None;
    }
    let all: Vec<(String, u64)> = screens
        .lines()
        .filter_map(|l| {
            let (n, id) = l.rsplit_once('\t')?;
            Some((n.trim().to_lowercase(), id.trim().parse().ok()?))
        })
        .collect();
    all.iter()
        .find(|(n, _)| *n == name)
        .or_else(|| all.iter().find(|(n, _)| n.contains(&name)))
        .map(|(_, id)| *id)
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
    // `GIBBON_DISPLAY`: the middle of that display, with the saved size.
    // Else the last place on its display.
    let wanted = wanted_display().filter(|id| cx.find_display(*id).is_some());
    let screens: Vec<session::Screen> = cx
        .displays()
        .iter()
        .map(|d| {
            let size = d.bounds().size;
            session::Screen {
                id: u64::from(d.id()),
                uuid: d.uuid().ok().map(|u| u.to_string()),
                w: f32::from(size.width).round() as i32,
                h: f32::from(size.height).round() as i32,
            }
        })
        .collect();
    let main = cx.primary_display().map_or(0, |d| u64::from(d.id()));
    let saved = session::load().window;
    let restored = saved
        .as_ref()
        .filter(|_| wanted.is_none())
        .and_then(|p| session::restore(p, &screens, main));
    let (display_id, bounds) = match restored {
        Some((id, p)) => (
            Some(DisplayId::from(id)),
            Bounds::new(
                point(px(p.x as f32), px(p.y as f32)),
                size(px(p.w as f32), px(p.h as f32)),
            ),
        ),
        None => {
            let size = saved.map_or(size(px(1320.), px(840.)), |p| {
                size(px(p.w as f32), px(p.h as f32))
            });
            (wanted, Bounds::centered(wanted, size, cx))
        }
    };
    // The kit wraps the content in its Root, which hosts dialogs and
    // notifications.
    let result = gpui_kit::open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(900.), px(560.))),
            display_id,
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
    cx.spawn(async move |_| {
        if let Err(e) = result.await {
            eprintln!("failed to open window: {e}");
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::display_named;

    #[test]
    fn a_display_is_found_by_its_name_or_a_part_of_it() {
        let screens = "Built-in Retina Display\t1\nLG HDR 4K\t3\n";
        assert_eq!(display_named(screens, "lg hdr 4k"), Some(3));
        assert_eq!(display_named(screens, "built-in"), Some(1));
        assert_eq!(display_named(screens, "Retina"), Some(1));
        assert_eq!(display_named(screens, "dell"), None);
        assert_eq!(display_named(screens, " "), None);
    }
}
