//! Stashes: save all changes, then look at, apply, pop or drop them.

use std::ops::Range;

use gpui_kit::component::menu::ContextMenuExt as _;

use super::*;

impl GitApp {
    pub(super) fn show_stash(&mut self, index: usize, cx: &mut Context<Self>) {
        self.view = View::Stash(index);
        self.load_stash_detail(cx);
        cx.notify();
    }

    /// Load the files of the shown stash. The files of another stash go at
    /// once: they must not show under the title of this one. A stash never
    /// changes, so one that shows already stays, with its selected file.
    pub(super) fn load_stash_detail(&mut self, cx: &mut Context<Self>) {
        let View::Stash(index) = self.view else {
            return;
        };
        let (Some(repo), Some(stash)) = (
            self.repo.clone(),
            self.stashes.iter().find(|s| s.index == index).cloned(),
        ) else {
            self.stash_detail = None;
            self.stash_task = None;
            return;
        };
        if self
            .stash_detail
            .as_ref()
            .is_some_and(|d| d.sha == stash.sha)
        {
            self.stash_task = None;
            return;
        }
        self.stash_detail = None;
        self.stash_file = 0;
        self.stash_styles.task = None;
        let shown = self.shown_file_rule("stash", cx);
        let theme = cx.theme().highlight_theme.clone();
        let executor = cx.background_executor().clone();
        // The load of another stash stops.
        self.stash_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let d = git::stash_detail(&repo, &stash)?;
                    let ix = shown(&d.files).unwrap_or(0);
                    let colors = first_colors(&executor, repo, None, &d, ix, theme).await;
                    anyhow::Ok((d, ix, colors))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.stash_task = None;
                match result {
                    Ok((d, ix, colors)) => {
                        this.stash_file = ix;
                        this.show_first_colors(Shown::Stash, d.sha.clone(), ix, colors, cx);
                        this.stash_detail = Some(Rc::new(d));
                        this.highlight_shown(cx);
                    }
                    Err(e) => this.toast(Some(false), e.to_string(), cx),
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn stash_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.status.is_empty() {
            self.toast(None, "There are no changes to stash.", cx);
            return;
        }
        let n = self.status.len();
        self.prompt(
            "Stash changes",
            format!(
                "Put {n} changed file{} away, new files included. Message (optional):",
                history::plural(n)
            ),
            "",
            "Stash",
            |this, msg, cx| {
                this.run_op(
                    "Stashing…",
                    Some("Stashed your changes".into()),
                    move |repo| git::stash_push(repo, &msg),
                    cx,
                )
            },
            window,
            cx,
        );
    }

    pub(super) fn stash_op(&mut self, index: usize, pop: bool, cx: &mut Context<Self>) {
        let label = if pop { "Popping…" } else { "Applying…" };
        let done = if pop {
            "Applied and removed the stash"
        } else {
            "Applied the stash"
        };
        if pop {
            self.view = View::Changes;
        }
        self.run_op(
            label,
            Some(done.into()),
            move |repo| git::stash_apply(repo, index, pop),
            cx,
        );
    }

    pub(super) fn drop_stash_dialog(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.confirm(
            "Drop stash?",
            "This deletes the stash and its changes. You cannot undo it.".into(),
            "Drop",
            ButtonVariant::Danger,
            move |this, cx| {
                // The later stashes move up one index: the view would
                // show the next stash under the old number.
                if matches!(this.view, View::Stash(i) if i >= index) {
                    this.view = View::Changes;
                }
                this.run_op(
                    "Dropping…",
                    Some("Dropped the stash".into()),
                    move |repo| git::stash_drop(repo, index),
                    cx,
                )
            },
            window,
            cx,
        );
    }

    pub(super) fn render_stash(&mut self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let muted = t.colors.muted_foreground;
        let Some(stash) = self.stashes.iter().find(|s| s.index == index).cloned() else {
            if !self.refs_loaded {
                return loading_note("Loading stash…", cx).into_any_element();
            }
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(muted)
                .child("This stash no longer exists.")
                .into_any_element();
        };
        let busy = self.busy.is_some();
        let header = h_flex()
            .flex_none()
            .px_3()
            .py_2()
            .gap_3()
            .border_b_1()
            .border_color(t.colors.border)
            .child(
                Icon::new(IconName::Archive)
                    .size(px(18.))
                    .text_color(t.colors.primary),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .child(stash.title().to_string()),
                    )
                    .child(
                        div()
                            .text_size(rems(text::SMALL))
                            .text_color(muted)
                            .child(format!(
                                "{} · on {} · {}",
                                stash.refname(),
                                stash.branch().unwrap_or("?"),
                                fmt_time(stash.time)
                            )),
                    ),
            )
            .child(
                quiet_danger("stash-drop", IconName::Trash, "Drop…", cx)
                    .off(busy)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.drop_stash_dialog(index, window, cx)
                    })),
            )
            .child(
                secondary("stash-apply")
                    .label("Apply")
                    .tooltip("Apply the changes and keep the stash")
                    .off(busy)
                    .on_click(cx.listener(move |this, _, _, cx| this.stash_op(index, false, cx))),
            )
            .child(
                primary("stash-pop")
                    .label("Pop")
                    .tooltip("Apply the changes and delete the stash")
                    .off(busy)
                    .on_click(cx.listener(move |this, _, _, cx| this.stash_op(index, true, cx))),
            );
        if self.stash_detail.is_none() {
            let body = if self.stash_task.is_some() {
                loading_note("Loading stash…", cx)
            } else {
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(muted)
                    .child("The files of this stash did not load.")
            };
            return v_flex()
                .size_full()
                .child(header)
                .child(body)
                .into_any_element();
        }
        let border = cx.theme().colors.border;
        v_flex()
            .size_full()
            .child(header)
            .child(
                split("stash-split", false)
                    .child(
                        split_panel("stash-split", 340., 220.0..700., cx).child(
                            div()
                                .size_full()
                                .border_r_1()
                                .border_color(border)
                                .child(self.pane(Part::StashFiles, cx)),
                        ),
                    )
                    .child(resizable_panel().child(self.pane(Part::Diff, cx))),
            )
            .into_any_element()
    }

    /// The files of the shown stash.
    pub(super) fn render_stash_files(
        &mut self,
        memo: &mut Memo,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(d) = self.stash_detail.clone() else {
            return div().into_any_element();
        };
        let rows = keep(memo, || {
            self.file_rows("stash", &files::paths(&d.files), cx)
        });
        // A tree lists its folders first.
        let has_dirs = matches!(rows.first(), Some(FileRow::Dir(_)));
        let files = d.clone();
        let list = uniform_list(
            "stash-files",
            rows.len(),
            cx.processor(move |this, range: Range<usize>, _window, cx| {
                range
                    .map(|i| match rows[i] {
                        FileRow::Dir(ref dir) => this.dir_row("stash", dir, ("stash-dir", i), cx),
                        FileRow::File { ix, depth } => {
                            let selected = this.stash_file == ix;
                            let (path, app) = (files.files[ix].path.clone(), cx.entity());
                            diff::file_row(
                                &files.files[ix],
                                selected,
                                depth,
                                ("stash-file", ix),
                                cx,
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.stash_file = ix;
                                    this.highlight_shown(cx);
                                    cx.notify();
                                }),
                            )
                            .when(selected && this.has_ring(KeyList::Files), |d| {
                                d.child(keys::focus_ring(cx.theme().radius, cx))
                            })
                            .context_menu(move |menu, _, _| files::file_menu(menu, &path, &app))
                            .into_any_element()
                        }
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.files_scroll)
        .size_full()
        .px_1p5()
        .py_1();
        let list = self
            .key_area(KeyList::Files, cx)
            .flex_1()
            .min_h_0()
            .child(list);
        let border = cx.theme().colors.border;
        v_flex()
            .size_full()
            .child(
                // As tall as the diff header beside it.
                files::files_bar(&d.files, self.folder_buttons(&["stash"], has_dirs, cx), cx)
                    .h(px(36.))
                    .border_b_1()
                    .border_color(border),
            )
            .child(list)
            .into_any_element()
    }
}
