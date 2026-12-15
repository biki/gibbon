//! `GIBBON_PROFILE=1`: measure the frames of each view of the shown tab,
//! print the times, and quit. The numbers are the CPU work of a frame
//! (render, layout, paint), without the GPU. Use a release build and the
//! other check variables, for example:
//!
//! ```sh
//! cargo build --release
//! GIBBON_BACKGROUND=1 GIBBON_PROFILE=1 target/release/gibbon ~/some/repo
//! ```
//!
//! - "frame": the sidebar pane renders again and the other panes come from
//!   their cache, as on a hover or a scroll in one pane.
//! - "render": the tab notifies, so every pane renders again, as after a
//!   reload or a key in a list.
//! - "switch": the first frame after a switch from another view.
//!
//! `GIBBON_PROFILE_FRAMES=n` measures n frames of each kind. The time is
//! wall time on a busy or idle CPU: compare runs on the same machine, and
//! look at the median.

use std::time::{Duration, Instant};

use super::*;

const FRAMES: usize = 40;

const VIEWS: [(&str, View); 4] = [
    ("changes", View::Changes),
    ("history", View::History),
    ("activity", View::Activity),
    ("agents", View::Agents),
];

pub(super) fn enabled() -> bool {
    std::env::var_os("GIBBON_PROFILE").is_some()
}

/// Draw one frame, after `before` changed the tab. None when the window or
/// the tab is gone.
fn draw(
    app: &WeakEntity<GitApp>,
    before: impl FnOnce(&mut GitApp, &mut Context<GitApp>),
    cx: &mut AsyncWindowContext,
) -> Option<Duration> {
    // The tab must not be in an update while the window draws.
    app.update(cx, before).ok()?;
    cx.update(|window, cx| {
        let t = Instant::now();
        window.draw(cx).clear(cx);
        t.elapsed()
    })
    .ok()
}

fn report(name: &str, kind: &str, mut frames: Vec<Duration>) {
    let n = frames.len();
    frames.sort();
    let ms = |d: Duration| d.as_secs_f64() * 1000.;
    eprintln!(
        "profile {name:>9} {kind:>6}: median {:6.2} ms  p90 {:6.2} ms  max {:6.2} ms",
        ms(frames[n / 2]),
        ms(frames[n * 9 / 10]),
        ms(frames[n - 1]),
    );
}

/// Measure the views of `app`, after its data has loaded.
pub(super) fn start(app: &Entity<GitApp>, window: &mut Window, cx: &mut App) {
    let n: usize = std::env::var("GIBBON_PROFILE_FRAMES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(FRAMES)
        .max(1);
    let app = app.downgrade();
    window
        .spawn(cx, async move |cx| {
            // Show each view once, so that its data loads.
            for (_, view) in VIEWS {
                let shown = app.update(cx, |app, cx| match view {
                    View::Activity => app.show_activity(cx),
                    View::Agents => app.show_agents(cx),
                    view => {
                        app.view = view;
                        cx.notify();
                    }
                });
                shown.ok()?;
                cx.background_executor().timer(Duration::from_secs(2)).await;
            }
            for (name, view) in VIEWS {
                let show = move |app: &mut GitApp, cx: &mut Context<GitApp>| {
                    app.view = view;
                    cx.notify();
                };
                let other = if view == View::Changes {
                    View::History
                } else {
                    View::Changes
                };
                draw(&app, show, cx);
                let (mut frame, mut render, mut switch) = (vec![], vec![], vec![]);
                for _ in 0..n {
                    let one_pane = |app: &mut GitApp, cx: &mut Context<GitApp>| {
                        if let Some(pane) = app.panes.get(&Part::Sidebar) {
                            pane.update(cx, |_, cx| cx.notify());
                        }
                    };
                    frame.push(draw(&app, one_pane, cx)?);
                }
                for _ in 0..n {
                    render.push(draw(&app, |_, cx| cx.notify(), cx)?);
                }
                for _ in 0..n {
                    draw(
                        &app,
                        move |app, cx| {
                            app.view = other;
                            cx.notify();
                        },
                        cx,
                    )?;
                    switch.push(draw(&app, show, cx)?);
                }
                report(name, "frame", frame);
                report(name, "render", render);
                report(name, "switch", switch);
            }
            cx.update(|_, cx| cx.quit()).ok()
        })
        .detach();
}
