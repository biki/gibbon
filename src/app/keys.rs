//! Keyboard use of the lists of a tab. ↑ and ↓ move the selection, Enter
//! opens the selected row, and Space stages or unstages the selected file
//! (in a review: marks it as viewed). Tab moves the focus to the next list
//! or control.
//!
//! The commit list has its own key context (`CommitList`, in `history`).
//! The other lists share the `KeyList` context and tell their keys apart
//! by `KeyList`. The row that the keys act on has a ring while its list has
//! the focus and the last input came from the keyboard.

use super::*;
use crate::{Activate, ToggleStage};

/// A list that the keyboard can use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum KeyList {
    Sidebar,
    /// The commit list. It has its own key context and focus handle
    /// (`list_focus`), and only shares the ring.
    Commits,
    /// The changed files.
    Changes,
    /// The files of the shown commit, stash or review.
    Files,
    /// The moves of the Activity view.
    Activity,
    /// The cards of the Agents view.
    Agents,
}

/// The focus handles of the lists, one for each `KeyList`.
pub(super) struct KeyFocus {
    sidebar: FocusHandle,
    changes: FocusHandle,
    files: FocusHandle,
    activity: FocusHandle,
    agents: FocusHandle,
}

impl KeyFocus {
    pub(super) fn new(cx: &mut App) -> Self {
        let handle = |cx: &mut App| cx.focus_handle().tab_stop(true);
        KeyFocus {
            sidebar: handle(cx),
            changes: handle(cx),
            files: handle(cx),
            activity: handle(cx),
            agents: handle(cx),
        }
    }

    pub(super) fn get(&self, list: KeyList) -> &FocusHandle {
        match list {
            KeyList::Sidebar => &self.sidebar,
            KeyList::Changes => &self.changes,
            KeyList::Files => &self.files,
            KeyList::Activity => &self.activity,
            KeyList::Agents => &self.agents,
            KeyList::Commits => unreachable!("the commit list has its own focus"),
        }
    }

    const ALL: [KeyList; 5] = [
        KeyList::Sidebar,
        KeyList::Changes,
        KeyList::Files,
        KeyList::Activity,
        KeyList::Agents,
    ];

    /// The list that has the focus.
    fn focused(&self, window: &Window) -> Option<KeyList> {
        Self::ALL
            .into_iter()
            .find(|&l| self.get(l).is_focused(window))
    }
}

/// A ring around a row or a card, for the row that the keys act on. Add it
/// as a child of the row.
pub(super) fn focus_ring(radius: Pixels, cx: &App) -> Div {
    div()
        .absolute()
        .inset_0()
        .rounded(radius)
        .border_1()
        .border_color(cx.theme().colors.ring)
}

impl GitApp {
    /// Render again when a list gets or loses the focus, for its ring.
    pub(super) fn watch_key_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let handles = KeyFocus::ALL
            .into_iter()
            .map(|l| self.keys.get(l).clone())
            .chain([self.list_focus.clone()])
            .collect::<Vec<_>>();
        for handle in handles {
            self._subs
                .push(cx.on_focus(&handle, window, |_, _, cx| cx.notify()));
            self._subs
                .push(cx.on_blur(&handle, window, |_, _, cx| cx.notify()));
        }
    }

    /// Which list shows a ring in this frame: the list with the focus, while
    /// the last input came from the keyboard.
    pub(super) fn update_ring(&mut self, window: &Window) {
        self.ring = if window.last_input_was_keyboard() {
            self.keys.focused(window).or_else(|| {
                self.list_focus
                    .is_focused(window)
                    .then_some(KeyList::Commits)
            })
        } else {
            None
        };
    }

    /// The selected row of `list` has the ring now.
    pub(super) fn has_ring(&self, list: KeyList) -> bool {
        self.ring == Some(list)
    }

    /// The frame of `list`: it takes the keys, and a click in it gives it
    /// the focus.
    pub(super) fn key_area(&self, list: KeyList, cx: &mut Context<Self>) -> Div {
        div()
            .key_context("KeyList")
            .track_focus(self.keys.get(list))
            .on_action(cx.listener(move |this, _: &SelectPrev, window, cx| {
                if this.owns_keys(list, window, cx) {
                    this.key_step(list, -1, window, cx)
                }
            }))
            .on_action(cx.listener(move |this, _: &SelectNext, window, cx| {
                if this.owns_keys(list, window, cx) {
                    this.key_step(list, 1, window, cx)
                }
            }))
            .on_action(cx.listener(move |this, _: &Activate, window, cx| {
                if this.owns_keys(list, window, cx) {
                    this.key_activate(list, window, cx)
                }
            }))
            .on_action(cx.listener(move |this, _: &ToggleStage, window, cx| {
                if this.owns_keys(list, window, cx) {
                    this.key_toggle(list, cx)
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| this.keys.get(list).focus(window, cx)),
            )
    }

    /// The list itself has the focus, not a button in it: a focused button
    /// takes Enter and Space for its own click.
    fn owns_keys(&self, list: KeyList, window: &Window, cx: &mut Context<Self>) -> bool {
        let owns = self.keys.get(list).is_focused(window);
        if !owns {
            cx.propagate();
        }
        owns
    }

    fn key_step(&mut self, list: KeyList, delta: isize, _: &mut Window, cx: &mut Context<Self>) {
        match list {
            KeyList::Sidebar => self.side_step(delta, cx),
            KeyList::Changes => self.change_step(delta, cx),
            KeyList::Files => self.files_step(delta, cx),
            KeyList::Activity => self.activity_step(delta, cx),
            KeyList::Agents => self.agent_step(delta, cx),
            KeyList::Commits => {}
        }
        cx.notify();
    }

    fn key_activate(&mut self, list: KeyList, window: &mut Window, cx: &mut Context<Self>) {
        match list {
            KeyList::Sidebar => self.side_activate(window, cx),
            KeyList::Activity => self.activity_activate(window, cx),
            KeyList::Agents => self.agent_activate(cx),
            KeyList::Changes | KeyList::Files | KeyList::Commits => {}
        }
    }

    fn key_toggle(&mut self, list: KeyList, cx: &mut Context<Self>) {
        match list {
            KeyList::Changes => self.stage_selected(cx),
            KeyList::Files if self.view == View::Review => self.toggle_viewed_selected(cx),
            _ => {}
        }
    }
}

/// The next place of a cursor in a list of `n` items: `delta` from `at`,
/// or the first (or the last, going up) item when nothing is selected.
pub(super) fn step_index(at: Option<usize>, delta: isize, n: usize) -> Option<usize> {
    if n == 0 {
        return None;
    }
    Some(match at {
        Some(at) => (at.min(n - 1) as isize + delta).clamp(0, n as isize - 1) as usize,
        None if delta < 0 => n - 1,
        None => 0,
    })
}

#[cfg(test)]
mod tests {
    use super::step_index;

    #[test]
    fn the_cursor_stays_in_the_list() {
        assert_eq!(step_index(None, 1, 0), None);
        assert_eq!(step_index(None, 1, 3), Some(0));
        assert_eq!(step_index(None, -1, 3), Some(2));
        assert_eq!(step_index(Some(1), 1, 3), Some(2));
        assert_eq!(step_index(Some(2), 1, 3), Some(2));
        assert_eq!(step_index(Some(0), -1, 3), Some(0));
        // The list got shorter since the last step.
        assert_eq!(step_index(Some(7), -1, 3), Some(1));
    }
}
