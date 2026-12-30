//! Where you left off: the window's place, the open tabs, and per repository
//! the view, the browsed branch, the selected commit and file. Saved in
//! `~/Library/Application Support/gibbon/session.json`, so a restart (or the
//! dev loop's rebuild) opens the same screen again.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The place of the window. GPUI gives `x` and `y` from the top left of
/// the display that holds the window, not of the whole desktop: without the
/// display, the window opens at the same offset on the main display.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Place {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// The UUID of the display. It stays the same after a restart and a
    /// new connection of the display. Files from before have none.
    pub display: Option<String>,
}

/// A connected display, for `restore`.
#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    pub id: u64,
    pub uuid: Option<String>,
    pub w: i32,
    pub h: i32,
}

/// The height of the title bar: this part of the window must be on the
/// display, so that you can move the window.
const GRIP: i32 = 40;
/// The window must show at least this width of its title bar.
const GRIP_WIDTH: i32 = 120;

/// The display and the place where the window opens again, from the saved
/// place `p`. `screens` are the connected displays, `main` the id of the
/// main display.
///
/// - The saved display, if it is connected. A place from before the
///   display was saved goes on the main display, as before.
/// - A display that is not connected: the main display, in its middle.
/// - A title bar that is not on the display: the middle of the display.
/// - A window larger than the display gets the size of the display.
pub fn restore(p: &Place, screens: &[Screen], main: u64) -> Option<(u64, Place)> {
    let main_screen = screens
        .iter()
        .find(|s| s.id == main)
        .or_else(|| screens.first())?;
    let saved = match &p.display {
        Some(uuid) => screens.iter().find(|s| s.uuid.as_ref() == Some(uuid)),
        None => Some(main_screen),
    };
    let screen = saved.unwrap_or(main_screen);
    let mut out = p.clone();
    out.display = screen.uuid.clone();
    out.w = p.w.clamp(1, screen.w.max(1));
    out.h = p.h.clamp(1, screen.h.max(1));
    let grip_on = out.x + out.w - GRIP_WIDTH >= 0
        && out.x + GRIP_WIDTH <= screen.w
        && out.y >= 0
        && out.y + GRIP <= screen.h;
    if saved.is_none() || !grip_on {
        out.x = (screen.w - out.w) / 2;
        out.y = (screen.h - out.h) / 2;
    }
    Some((screen.id, out))
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RepoState {
    /// "changes", "history", "review", "activity" or "stash:<n>".
    pub view: String,
    /// None for the checked-out branch, "all", or a full ref name.
    pub target: Option<String>,
    pub commit: Option<String>,
    pub file: usize,
    /// A working-tree file: (path, staged side).
    pub change: Option<(String, bool)>,
    /// The shown review, when the view is "review".
    pub review: Option<ReviewState>,
    /// The files marked as viewed, by the ref under review. Each is a path
    /// and a hash of its diff, so a file that changes again is not viewed.
    pub viewed: HashMap<String, Vec<String>>,
    /// The base that you chose for the review of each branch.
    pub review_bases: HashMap<String, String>,
    /// Moves of the branches after this time are new.
    pub activity_seen: Option<i64>,
    /// It had open pull requests: the sidebar keeps a place for them.
    pub pulls: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReviewState {
    /// Full ref names or commits.
    pub target: String,
    pub base: String,
    /// The worktree whose uncommitted changes the review shows.
    pub worktree: Option<PathBuf>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub window: Option<Place>,
    /// The open tabs, left to right.
    pub tabs: Vec<PathBuf>,
    /// The index of the shown tab.
    pub active: usize,
    pub repos: HashMap<PathBuf, RepoState>,
}

fn file() -> Option<PathBuf> {
    Some(dirs::data_dir()?.join("gibbon").join("session.json"))
}

pub fn load() -> Session {
    file()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// Save the window place, the tabs and one repository's state, keeping the
/// states of the other repositories.
pub fn save(
    window: Option<Place>,
    tabs: &[PathBuf],
    active: usize,
    repo: Option<(&Path, &RepoState)>,
) {
    let mut s = load();
    if window.is_some() {
        s.window = window;
    }
    s.tabs = tabs.to_vec();
    s.active = active;
    if let Some((root, state)) = repo {
        s.repos.insert(root.to_path_buf(), state.clone());
    }
    let Some(f) = file() else { return };
    if let Some(dir) = f.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(text) = serde_json::to_string_pretty(&s) {
        let _ = std::fs::write(f, text);
    }
}

#[cfg(test)]
mod tests {
    use super::{Place, Screen, Session, restore};

    fn screens() -> Vec<Screen> {
        vec![
            Screen {
                id: 1,
                uuid: Some("built-in".into()),
                w: 1512,
                h: 982,
            },
            Screen {
                id: 3,
                uuid: Some("left".into()),
                w: 2560,
                h: 1440,
            },
        ]
    }

    fn place(x: i32, y: i32, w: i32, h: i32, display: Option<&str>) -> Place {
        Place {
            x,
            y,
            w,
            h,
            display: display.map(String::from),
        }
    }

    #[test]
    fn the_window_opens_on_its_display_at_its_place() {
        let p = place(600, 300, 1400, 900, Some("left"));
        assert_eq!(restore(&p, &screens(), 1), Some((3, p)));
    }

    #[test]
    fn a_window_without_its_display_goes_to_the_middle_of_the_main_one() {
        let p = place(600, 300, 1400, 900, Some("gone"));
        let (id, got) = restore(&p, &screens(), 1).unwrap();
        assert_eq!(id, 1);
        assert_eq!((got.x, got.y, got.w, got.h), (56, 41, 1400, 900));
        assert_eq!(got.display.as_deref(), Some("built-in"));
        // A file from before the display was saved: the main display.
        let old = place(100, 100, 1280, 820, None);
        assert_eq!(restore(&old, &screens(), 1).unwrap().0, 1);
        // No display at all.
        assert_eq!(restore(&old, &[], 1), None);
    }

    #[test]
    fn a_window_off_its_display_comes_back_in_sight() {
        // Too large: the size of the display, in its middle.
        let big = place(0, 0, 2560, 1400, Some("built-in"));
        let (_, got) = restore(&big, &screens(), 1).unwrap();
        assert_eq!((got.x, got.y, got.w, got.h), (0, 0, 1512, 982));
        // The title bar out of sight, as the x of -3300 that an old file
        // can have: the middle.
        for (x, y) in [(1500, 100), (-3300, 100), (100, -10), (100, 960)] {
            let p = place(x, y, 1280, 820, Some("built-in"));
            let (_, got) = restore(&p, &screens(), 1).unwrap();
            assert_eq!((got.x, got.y), (116, 81), "{x} {y}");
        }
        // Partly off, with the title bar in sight: it stays.
        let p = place(-600, 400, 1280, 820, Some("built-in"));
        assert_eq!(restore(&p, &screens(), 1).unwrap().1, p);
    }

    #[test]
    fn an_old_place_still_loads() {
        let old: Session =
            serde_json::from_str(r#"{"window":{"x":1,"y":2,"w":3,"h":4}}"#).expect("parses");
        assert_eq!(old.window, Some(place(1, 2, 3, 4, None)));
    }
}
