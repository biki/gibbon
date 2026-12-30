//! Signs that something loads: a spinner, alone or with a text. A sign
//! waits for `DELAY` before it shows, so a load that is done at once shows
//! none. Without the wait, each click would flicker.

use std::time::Duration;

use super::*;

/// How long a load runs before a sign shows. A shorter load feels like no
/// load.
const DELAY: Duration = Duration::from_millis(150);

/// Whether a sign shows now. It lives as long as the sign is in each frame.
struct Late(bool);

/// Shows `before`, and in its place `after` when the load takes longer than
/// `DELAY`.
#[derive(IntoElement)]
pub(super) struct Loading {
    id: ElementId,
    before: Option<AnyElement>,
    after: AnyElement,
}

impl RenderOnce for Loading {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let late = window.use_keyed_state(self.id, cx, |_, cx| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(DELAY).await;
                let _ = this.update(cx, |late: &mut Late, cx| {
                    late.0 = true;
                    cx.notify();
                });
            })
            .detach();
            Late(false)
        });
        let shown = if late.read(cx).0 {
            Some(self.after)
        } else {
            self.before
        };
        div().flex_none().children(shown)
    }
}

/// The body of a pane whose content loads: a spinner and `text`, in the
/// middle.
pub(super) fn loading_note(text: impl Into<SharedString>, cx: &App) -> Div {
    let muted = cx.theme().colors.muted_foreground;
    let text = text.into();
    div()
        .size_full()
        .flex_1()
        .flex()
        .items_center()
        .justify_center()
        .text_color(muted)
        .child(Loading {
            id: text.clone().into(),
            before: None,
            after: h_flex()
                .gap_2()
                .child(busy_spinner(muted))
                .child(text)
                .into_any_element(),
        })
}

/// A small spinner for a header or a row. It keeps its place while it waits
/// to show, so nothing beside it moves.
pub(super) fn loading_dot(id: impl Into<ElementId>, cx: &App) -> Div {
    let muted = cx.theme().colors.muted_foreground;
    div().flex_none().size(px(13.)).child(Loading {
        id: id.into(),
        before: None,
        after: busy_spinner(muted).into_any_element(),
    })
}
