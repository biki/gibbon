//! History: the commit list with its graph, and the selected commit below.
//!
//! Browsing another branch turns the list into a pick list: commits the
//! checked-out branch already has are dimmed, earlier picks are marked, and
//! the rest can be picked into the current branch without leaving it.

use std::cell::RefCell;
use std::ops::Range;

use gpui_kit::component::Colorize as _;
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::scroll::ScrollbarHandle as _;

use super::*;

const ROW_H: f32 = 30.;

/// What the commit list keeps between renders (see `pane::Memo`).
struct LogMemo {
    /// "3m ago" by commit index, made when the row is first shown.
    times: RefCell<HashMap<usize, SharedString>>,
    /// Commits of the browsed branch that HEAD does not have, and that were
    /// picked before.
    available: usize,
    picked: usize,
}

impl LogMemo {
    fn time(&self, ix: usize, ts: i64) -> SharedString {
        self.times
            .borrow_mut()
            .entry(ix)
            .or_insert_with(|| fmt_time(ts).into())
            .clone()
    }
}

/// What the commit detail keeps between renders.
struct CommitMemo {
    subject: SharedString,
    /// The body, joined to the width of the pane.
    body: SharedString,
    /// The first line of the body, while the body is folded.
    preview: SharedString,
    rows: Rc<Vec<FileRow>>,
}

/// Where the rows of a commit list are after it loads again.
struct Place<'a> {
    old: &'a [Commit],
    new: HashMap<&'a str, usize>,
}

impl<'a> Place<'a> {
    fn new(old: &'a [Commit], new: &'a [Commit]) -> Self {
        let new = new.iter().enumerate();
        Place {
            old,
            new: new.map(|(i, c)| (c.sha.as_str(), i)).collect(),
        }
    }

    /// The new row of the commit in row `ix`. None when it is gone.
    fn of(&self, ix: usize) -> Option<usize> {
        self.new.get(self.old.get(ix)?.sha.as_str()).copied()
    }

    /// The row to put at the top, where row `top` was: the commits on
    /// screen stay where they are. A list at its top stays there, so new
    /// commits show. `top` has a fraction when it cuts a row.
    fn top(&self, top: f32) -> f32 {
        if top < 1. {
            return top;
        }
        (top as usize..self.old.len())
            .find_map(|i| Some(top + self.of(i)? as f32 - i as f32))
            .unwrap_or(top)
            .max(0.)
    }
}

/// What a commit list shows. A log with the same key is the same list,
/// loaded again.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct LogKey {
    target: LogTarget,
    /// The checked-out branch, when the list is its history: after a switch
    /// it is another list.
    branch: Option<String>,
    query: crate::search::Query,
}

impl GitApp {
    /// What the commit list must show now.
    pub(super) fn log_key(&self) -> LogKey {
        LogKey {
            target: self.target.clone(),
            branch: self
                .head
                .branch
                .clone()
                .filter(|_| self.target == LogTarget::Head),
            query: self.query.clone(),
        }
    }

    /// The commit list does not show what it must yet. A list that loads
    /// again shows the right commits meanwhile.
    pub(super) fn log_pending(&self) -> bool {
        self.log_loading && (self.log_partial || self.log_of.as_ref() != Some(&self.log_key()))
    }

    /// Show the first commits of a log that still loads. The rest then
    /// comes as a reload of the same list, which keeps the place. Not when
    /// the list must open at the commit `wanted`, and it is further down.
    pub(super) fn show_log_start(
        &mut self,
        key: &LogKey,
        commits: Vec<Commit>,
        graph: Graph,
        wanted: &mut Option<String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(sha) = wanted.as_ref()
            && !commits.iter().any(|c| &c.sha == sha)
        {
            return;
        }
        self.show_log(key.clone(), commits, wanted.take());
        self.log_partial = true;
        self.graph = Rc::new(graph);
        self.picks = Rc::new(HashMap::new());
        self.load_detail(cx);
        cx.notify();
    }

    /// Take the commits of a log. The same list again, after a fetch for
    /// example, keeps its selected commits and the rows on screen. Another
    /// list, or a list for the commit `wanted`, scrolls to its selected
    /// commit.
    pub(super) fn show_log(&mut self, key: LogKey, commits: Vec<Commit>, wanted: Option<String>) {
        let again = wanted.is_none() && self.log_of.as_ref() == Some(&key);
        let place = Place::new(&self.commits, &commits);
        let found = match &wanted {
            Some(sha) => commits.iter().position(|c| &c.sha == sha),
            None => self.cursor.and_then(|i| place.of(i)),
        };
        let last = commits.len().checked_sub(1);
        if again {
            // An amend or a rebase puts another commit in the same row.
            let cursor = found.or(self.cursor.or(Some(0)).min(last));
            self.selected = self.selected.iter().filter_map(|&i| place.of(i)).collect();
            if self.selected.is_empty() {
                self.selected.extend(cursor);
            }
            self.anchor = self.anchor.and_then(|i| place.of(i)).or(cursor);
            self.cursor = cursor;
            let mut offset = self.log_scroll.offset();
            offset.y = -px(ROW_H) * place.top(-offset.y / px(ROW_H));
            self.log_scroll.set_offset(offset);
        } else {
            let cursor = found.or(last.map(|_| 0));
            self.selected = cursor.into_iter().collect();
            self.anchor = cursor;
            self.cursor = cursor;
            if let Some(ix) = cursor {
                self.log_scroll.scroll_to_item(ix, ScrollStrategy::Top);
            }
        }
        self.commits = Rc::new(commits);
        self.log_of = Some(key);
    }

    /// The commit list above, the shown commit below: its files beside its
    /// diff. Each is a pane.
    pub(super) fn render_history(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let (border, muted) = (cx.theme().colors.border, cx.theme().colors.muted_foreground);
        let detail = if self.detail.is_some() {
            split("detail-split", false)
                .child(
                    split_panel("detail-split", 380., 260.0..800., cx).child(
                        div()
                            .size_full()
                            .border_t_1()
                            .border_r_1()
                            .border_color(border)
                            .child(self.pane(Part::Commit, cx)),
                    ),
                )
                .child(
                    resizable_panel().child(
                        div()
                            .size_full()
                            .border_t_1()
                            .border_color(border)
                            .child(self.pane(Part::Diff, cx)),
                    ),
                )
                .into_any_element()
        } else {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .border_t_1()
                .border_color(border)
                .text_color(muted)
                // An empty list has nothing to select.
                .when(!self.commits.is_empty(), |d| {
                    d.child(if self.cursor.is_some() {
                        loading_note("Loading commit…", cx)
                    } else {
                        div().child("Select a commit.")
                    })
                })
                .into_any_element()
        };
        split("history-split", true)
            .child(
                split_panel("history-split", 430., 160.0..4000., cx)
                    .child(self.pane(Part::Log, cx)),
            )
            .child(resizable_panel().child(detail))
    }

    pub(super) fn render_log(
        &mut self,
        memo: &mut Memo,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let memo = keep(memo, || self.log_memo());
        let t = cx.theme();
        let muted = t.colors.muted_foreground;
        let n = self.commits.len();
        let graph_w = graph::LANE_W * self.graph.width.min(graph::MAX_LANES) as f32 + 10.;
        let header = h_flex()
            .h(px(28.))
            .flex_none()
            .pr_3()
            .gap_3()
            .border_b_1()
            .border_color(t.colors.border)
            .text_size(rems(text::CAPTION))
            .font_weight(FontWeight::MEDIUM)
            .text_color(muted)
            .child(div().w(px(graph_w.max(56.))).pl_2().child("Graph"))
            .child(
                div()
                    .flex_1()
                    .min_w(px(DESCRIPTION_MIN_W))
                    .child("Description"),
            )
            .child(author_cell().truncate().child("Author"))
            .child(div().w(px(90.)).child("Date"))
            .child(div().w(px(64.)).child("Commit"));
        let search = div()
            .flex_none()
            .px_2()
            .py_1p5()
            .border_b_1()
            .border_color(t.colors.border)
            .child(
                field(&self.search)
                    .cleanable(true)
                    // The last results stay until the new ones are there.
                    .when(n > 0 && self.log_pending(), |f| {
                        f.suffix(loading_dot("loading-search", cx))
                    })
                    .prefix(Icon::new(IconName::Search).size(px(14.)).text_color(muted)),
            );
        let searching = !self.query.is_empty();
        let loading = !self.refs_loaded || self.log_loading;
        v_flex()
            .size_full()
            .when_some(self.render_pick_banner(&memo, cx), |d, b| d.child(b))
            .child(search)
            .child(header)
            .child(
                div()
                    .id("commit-list")
                    .key_context("CommitList")
                    .track_focus(&self.list_focus)
                    .on_action(cx.listener(|this, _: &SelectPrev, _, cx| this.step(-1, cx)))
                    .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.step(1, cx)))
                    .flex_1()
                    .min_h_0()
                    .when(n == 0, |d| {
                        d.flex()
                            .flex_col()
                            .gap_2()
                            .items_center()
                            .justify_center()
                            .text_color(muted)
                            .child(match (loading, searching) {
                                (true, true) => loading_note("Searching…", cx),
                                (true, false) => loading_note("Loading history…", cx),
                                (false, true) => div().child("No commits match the search."),
                                (false, false) => div().child("No commits yet."),
                            })
                            .when(searching && !loading, |d| {
                                d.child(
                                    secondary("clear-search")
                                        .child(icon_label(IconName::X, "Clear Search"))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.search
                                                .update(cx, |s, cx| s.set_value("", window, cx));
                                            this.search_now(cx);
                                        })),
                                )
                            })
                    })
                    .when(n > 0, |d| {
                        d.child(
                            uniform_list(
                                "commits",
                                n,
                                cx.processor(move |this, range: Range<usize>, _window, cx| {
                                    range
                                        .map(|i| this.render_commit_row(i, graph_w, &memo, cx))
                                        .collect::<Vec<_>>()
                                }),
                            )
                            .track_scroll(&self.log_scroll)
                            .size_full(),
                        )
                    }),
            )
    }

    fn log_memo(&self) -> LogMemo {
        let count = |state| self.picks.values().filter(|s| **s == state).count();
        LogMemo {
            times: RefCell::default(),
            available: count(PickState::Pickable),
            picked: count(PickState::AlreadyPicked),
        }
    }

    /// Shown while browsing a branch that is not checked out.
    fn render_pick_banner(&self, memo: &LogMemo, cx: &mut Context<Self>) -> Option<AnyElement> {
        let target = self.foreign_target()?;
        let t = cx.theme();
        let pr =
            crate::github::number_of(target).and_then(|n| self.prs.iter().find(|p| p.number == n));
        let short = pr
            .map(|p| format!("#{} {}", p.number, p.title))
            .unwrap_or_else(|| target.to_string());
        let short = short
            .strip_prefix("refs/heads/")
            .or_else(|| short.strip_prefix("refs/remotes/"))
            .or_else(|| short.strip_prefix("refs/tags/"))
            .unwrap_or(&short)
            .to_string();
        let head = self.head_name();
        let (available, picked) = (memo.available, memo.picked);
        let chosen = self.pickable_selection().len();
        let accent = t.colors.primary;
        let text = if !self.refs_loaded || self.log_loading {
            format!("Comparing with {head}…")
        } else if available == 0 && picked == 0 {
            format!("{head} already contains every commit of {short}.")
        } else {
            let mut s = format!("{available} commit{} not in {head}", plural(available));
            if picked > 0 {
                s.push_str(&format!(" · {picked} picked before"));
            }
            s
        };
        // The pull request of the browsed branch: its checks and review.
        let status_pr = pr
            .or_else(|| {
                target
                    .strip_prefix("refs/heads/")
                    .and_then(|b| self.pr_of_branch(b))
            })
            .map(|p| p.number);
        let status = status_pr
            .map(|n| (self.pr_badges(n, cx), self.pr_status_lines(n).join(" · ")))
            .filter(|(_, text)| !text.is_empty());
        Some(
            h_flex()
                .flex_none()
                .gap_3()
                .px_3()
                .py_2()
                .border_b_1()
                .border_color(t.colors.border)
                .bg(accent.opacity(0.08))
                .child(Icon::new(IconName::Cherry).size(px(16.)).text_color(accent))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            h_flex()
                                .gap_1()
                                .child("Browsing")
                                .child(div().font_weight(FontWeight::SEMIBOLD).child(short))
                                .child(div().text_color(t.colors.muted_foreground).child("·"))
                                .child("you stay on")
                                .child(div().font_weight(FontWeight::SEMIBOLD).child(head.clone())),
                        )
                        .child(
                            div()
                                .text_size(rems(text::SMALL))
                                .text_color(t.colors.muted_foreground)
                                .truncate()
                                .child(text),
                        )
                        .when_some(status, |d, (badges, text)| {
                            d.child(
                                h_flex()
                                    .gap_1()
                                    .text_size(rems(text::SMALL))
                                    .text_color(t.colors.muted_foreground)
                                    .children(badges)
                                    .child(div().min_w_0().truncate().child(text)),
                            )
                        }),
                )
                .child(
                    quiet("back-to-head", IconName::Undo2, format!("Back to {head}")).on_click(
                        cx.listener(|this, _, _, cx| this.show_target(LogTarget::Head, cx)),
                    ),
                )
                .child({
                    let (target, pr) = (target.to_string(), pr.cloned());
                    secondary("review-branch")
                        .child(icon_label(IconName::GitCompare, "Review Changes"))
                        .tooltip("All changes of the branch as one diff")
                        .on_click(cx.listener(move |this, _, _, cx| match &pr {
                            Some(pr) => this.start_pr_review(pr, cx),
                            None => this.start_review(target.clone(), cx),
                        }))
                })
                .child(
                    primary("pick")
                        .off(chosen == 0 || self.busy.is_some())
                        .child(icon_label(
                            IconName::Cherry,
                            if chosen == 0 {
                                format!("Pick into {head}")
                            } else {
                                format!("Pick {chosen} into {head}")
                            },
                        ))
                        .tooltip("Select commits with click, ⌘-click or ⇧-click")
                        .on_click(cx.listener(|this, _, _, cx| this.pick_selected(cx))),
                )
                .into_any_element(),
        )
    }

    fn render_commit_row(
        &self,
        ix: usize,
        graph_w: f32,
        memo: &LogMemo,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = cx.theme();
        let muted = t.colors.muted_foreground;
        let c = &self.commits[ix];
        let selected = self.selected.contains(&ix);
        let foreign = self.foreign_target().is_some();
        let pick = self.picks.get(&c.sha).copied();
        // Browsing another branch: commits HEAD already has step back.
        let in_head = foreign && pick.is_none() && !self.log_partial;
        let row_bg = if selected {
            t.colors.list_active
        } else {
            t.colors.background
        };
        let g = self.graph.clone();
        let ring = row_bg;
        let first = crate::theme::current(cx).lane;
        let graph_cell = canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                if let Some(row) = g.rows.get(ix) {
                    window.with_content_mask(Some(ContentMask { bounds }), |window| {
                        graph::paint_row(row, bounds, ring, first, window)
                    });
                }
            },
        )
        .w(px(graph_w.max(56.)))
        .h_full()
        .flex_none();

        let head_name = self.head_name();
        let sha = c.sha.clone();
        let subject = c.subject.clone();
        let pickable = pick == Some(PickState::Pickable);
        let on_head = self.target == LogTarget::Head;
        // Reset to the commit that the branch is on does nothing.
        let at_head = self.head.sha.as_ref() == Some(&c.sha);
        let this = cx.entity();
        h_flex()
            .id(("commit", ix))
            .h(px(ROW_H))
            .w_full()
            .pr_3()
            .gap_3()
            .bg(row_bg)
            .cursor_pointer()
            .when(!selected, |d| {
                d.child(hover_fill(t.colors.list_hover, px(0.)))
            })
            .child(graph_cell)
            .child(
                h_flex()
                    .flex_1()
                    .min_w(px(DESCRIPTION_MIN_W))
                    .gap_1p5()
                    .overflow_hidden()
                    .when(in_head, |d| d.opacity(0.45))
                    .children(c.refs.iter().take(4).enumerate().map(|(i, r)| {
                        let badge = ref_badge(r, cx);
                        if r.head || r.kind == RefKind::Tag {
                            return badge.into_any_element();
                        }
                        // A double click switches, as in the sidebar. One
                        // click still selects the commit.
                        let (label, tip) =
                            (r.clone(), format!("Double-click to switch to {}", r.name));
                        badge
                            .id(("ref", i))
                            .tooltip(move |window, cx| {
                                gpui_kit::component::tooltip::Tooltip::new(tip.clone())
                                    .build(window, cx)
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                                    if e.click_count >= 2 {
                                        cx.stop_propagation();
                                        this.switch_to_ref(&label, cx);
                                    }
                                }),
                            )
                            .into_any_element()
                    }))
                    .when(pick == Some(PickState::AlreadyPicked), |d| {
                        d.child(
                            h_flex()
                                .flex_none()
                                .h(px(18.))
                                .px_1p5()
                                .gap_1()
                                .rounded(px(RADIUS_SM))
                                .bg(t.colors.green.opacity(0.15))
                                .text_color(t.colors.green)
                                .text_size(rems(text::CAPTION))
                                .child(Icon::new(IconName::Check).size(px(11.)))
                                .child("picked"),
                        )
                    })
                    .child(div().flex_1().min_w_0().truncate().child(c.subject.clone())),
            )
            .child(
                author_cell()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .when(in_head, |d| d.opacity(0.45))
                    .child(div().flex_none().child(avatar(&c.author, 16., cx)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(muted)
                            .child(c.author.clone()),
                    ),
            )
            .child(
                div()
                    .w(px(90.))
                    .flex_none()
                    .truncate()
                    .text_color(muted)
                    .when(in_head, |d| d.opacity(0.45))
                    .child(memo.time(ix, c.time)),
            )
            .child(
                div()
                    .w(px(64.))
                    .flex_none()
                    .font_family(crate::theme::mono_font(cx))
                    .text_size(rems(text::SMALL))
                    .text_color(muted)
                    .when(in_head, |d| d.opacity(0.45))
                    .child(c.short().to_string()),
            )
            // Lists select on mouse down, as macOS lists do.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                    this.click_commit(ix, e.modifiers, window, cx)
                }),
            )
            .context_menu(move |menu, window, cx| {
                let mut menu = menu;
                if foreign {
                    let this = this.clone();
                    menu = menu.item(
                        PopupMenuItem::new(format!("Pick into {head_name}"))
                            .disabled(!pickable)
                            .on_click(move |_, _, cx| {
                                this.update(cx, |app, cx| {
                                    if !app.selected.contains(&ix) {
                                        app.selected = HashSet::from([ix]);
                                        app.cursor = Some(ix);
                                    }
                                    app.pick_selected(cx)
                                });
                            }),
                    );
                    menu = menu.separator();
                }
                let (sha, subject) = (sha.clone(), subject.clone());
                let (this2, start) = (this.clone(), sha.clone());
                let menu = if on_head {
                    let (this3, from) = (this.clone(), sha.clone());
                    let (this4, undo) = (this.clone(), sha.clone());
                    let (this5, to) = (this.clone(), sha.clone());
                    let menu = menu
                        .item(
                            PopupMenuItem::new("Interactive Rebase from Here…").on_click(
                                move |_, _, cx| {
                                    let from = from.clone();
                                    this3.update(cx, |app, cx| app.start_rebase(from, cx));
                                },
                            ),
                        )
                        .item(
                            PopupMenuItem::new("Revert Commit").on_click(move |_, _, cx| {
                                let sha = undo.clone();
                                this4.update(cx, |app, cx| app.revert_commit(sha, cx));
                            }),
                        );
                    if at_head {
                        menu
                    } else {
                        let label = format!("Reset {head_name} to Here");
                        menu.submenu(label, window, cx, move |sub, _, _| {
                            reset_menu(sub, &to, &this5)
                        })
                    }
                } else {
                    menu
                };
                let (this6, tag_at) = (this.clone(), sha.clone());
                let menu = menu
                    .item(
                        PopupMenuItem::new("New Branch Here…").on_click(move |_, window, cx| {
                            let s = (start.clone(), start[..7].to_string());
                            this2.update(cx, |app, cx| app.new_branch_dialog(Some(s), window, cx));
                        }),
                    )
                    .item(
                        PopupMenuItem::new("New Tag Here…").on_click(move |_, window, cx| {
                            let sha = tag_at.clone();
                            this6.update(cx, |app, cx| app.new_tag_dialog(sha, window, cx));
                        }),
                    )
                    .separator();
                menu.item(PopupMenuItem::new("Copy SHA").on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(sha.clone()))
                }))
                .item(
                    PopupMenuItem::new("Copy Subject").on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(subject.clone()))
                    }),
                )
            })
            .into_any_element()
    }

    /// Undo the changes of commit `sha` with a new commit on top.
    fn revert_commit(&mut self, sha: String, cx: &mut Context<Self>) {
        let short = sha[..sha.len().min(7)].to_string();
        self.run_op(
            "Reverting…",
            Some(format!("Reverted {short}")),
            move |repo| git::revert(repo, &sha),
            cx,
        );
    }

    /// Move the checked-out branch to `sha`. Activity can move it back. A
    /// hard reset of uncommitted changes asks first: those are lost.
    fn reset_to(
        &mut self,
        sha: String,
        mode: git::ResetMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let head = self.head_name();
        let short = sha[..sha.len().min(7)].to_string();
        let done = format!("Reset {head} to {short}. Activity can undo it.");
        let run = move |this: &mut GitApp, cx: &mut Context<GitApp>| {
            let sha = sha.clone();
            this.run_op(
                "Resetting…",
                Some(done.clone()),
                move |repo| git::reset(repo, &sha, mode),
                cx,
            );
        };
        // A hard reset keeps new files: Git does not track them.
        let lost = self
            .status
            .iter()
            .filter(|e| e.unstaged != Some(git::Change::Untracked))
            .count();
        if mode != git::ResetMode::Hard || lost == 0 {
            return run(self, cx);
        }
        self.confirm(
            "Discard changes?",
            format!(
                "This moves {head} to {short} and throws away the uncommitted changes of \
                 {lost} file{}. Activity can bring back the commits, but not these changes.",
                plural(lost)
            ),
            "Reset",
            ButtonVariant::Danger,
            run,
            window,
            cx,
        );
    }

    fn click_commit(
        &mut self,
        ix: usize,
        mods: Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.list_focus.focus(window, cx);
        if mods.platform {
            if !self.selected.remove(&ix) {
                self.selected.insert(ix);
            }
            self.anchor = Some(ix);
        } else if mods.shift
            && let Some(a) = self.anchor
        {
            let (lo, hi) = (a.min(ix), a.max(ix));
            self.selected = (lo..=hi).collect();
        } else {
            self.selected = HashSet::from([ix]);
            self.anchor = Some(ix);
        }
        self.cursor = Some(ix);
        self.load_detail(cx);
        cx.notify();
    }

    /// Switch to the branch of a badge in the commit list. A remote branch
    /// gets a local branch that tracks it, as in the sidebar.
    fn switch_to_ref(&mut self, label: &git::RefLabel, cx: &mut Context<Self>) {
        let refname = match label.kind {
            RefKind::Local => format!("refs/heads/{}", label.name),
            RefKind::Remote => format!("refs/remotes/{}", label.name),
            RefKind::Tag => return,
        };
        if let Some(b) = self.branches.iter().find(|b| b.refname == refname) {
            self.switch_branch(b.clone(), cx);
        }
    }

    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let n = self.commits.len();
        if n == 0 {
            return;
        }
        let ix = match self.cursor {
            Some(c) => (c as isize + delta).clamp(0, n as isize - 1) as usize,
            None => 0,
        };
        self.cursor = Some(ix);
        self.anchor = Some(ix);
        self.selected = HashSet::from([ix]);
        self.log_scroll.scroll_to_item(ix, ScrollStrategy::Center);
        self.load_detail(cx);
        cx.notify();
    }

    /// The shown commit: message, author, parents and files.
    pub(super) fn render_commit(&mut self, memo: &mut Memo, cx: &mut Context<Self>) -> AnyElement {
        let Some(d) = self.detail.clone() else {
            return div().into_any_element();
        };
        let memo = keep(memo, || {
            let (subject, body) = match d.message.split_once('\n') {
                Some((s, b)) => (s.to_string(), reflow(b).trim().to_string()),
                None => (d.message.clone(), String::new()),
            };
            let preview = body
                .lines()
                .find(|l| !l.trim().is_empty())
                .unwrap_or_default()
                .to_string();
            CommitMemo {
                subject: subject.into(),
                preview: preview.into(),
                body: body.into(),
                rows: Rc::new(self.file_rows("commit", &files::paths(&d.files), cx)),
            }
        });
        let t = cx.theme();
        let muted = t.colors.muted_foreground;
        let multi = self.selected.len() > 1;
        let open = crate::settings::get(cx).commit_body;
        // The details that the line of the author leaves out.
        let mut who = vec![
            format!("{} <{}>", d.author, d.email),
            format!("Authored {}", fmt_full_time(d.time)),
        ];
        // Picks and rebases keep the author but change the committer.
        if d.committer != d.author || d.commit_time != d.time {
            who.push(format!(
                "Committed by {} · {}",
                d.committer,
                fmt_full_time(d.commit_time)
            ));
        }
        let short: Vec<&str> = d.parents.iter().map(|p| &p[..7.min(p.len())]).collect();
        match short.as_slice() {
            [] => {}
            [one] => who.push(format!("Parent {one}")),
            many => who.push(format!("Parents {}", many.join(", "))),
        }
        // Small: the files below are what a commit is about.
        let info = v_flex()
            .flex_none()
            .px_3()
            .py_2()
            .gap_1()
            .border_b_1()
            .border_color(t.colors.border)
            .when(multi, |d| {
                d.child(
                    div()
                        .text_size(rems(text::CAPTION))
                        .text_color(t.colors.primary)
                        .child(format!("{} commits selected", self.selected.len())),
                )
            })
            .child(
                div()
                    .text_size(rems(text::BODY))
                    .font_weight(FontWeight::SEMIBOLD)
                    .line_clamp(2)
                    .child(memo.subject.clone()),
            )
            .child(
                h_flex()
                    .gap_1p5()
                    .text_size(rems(text::SMALL))
                    .text_color(muted)
                    .child(avatar(&d.author, 16., cx))
                    .child(
                        h_flex()
                            .id("commit-author")
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(div().min_w_0().truncate().child(d.author.clone()))
                            .child("·")
                            .child(div().flex_none().child(fmt_time(d.time)))
                            .tooltip(pulls::lines_tooltip(Rc::new(who))),
                    )
                    .when(d.parents.len() > 1, |el| {
                        el.child(
                            div()
                                .flex_none()
                                .px_1p5()
                                .rounded(px(RADIUS_SM))
                                .bg(t.colors.muted)
                                .text_size(rems(text::CAPTION))
                                .child("merge"),
                        )
                    })
                    // This commit stays until the selected one is there.
                    .when(self.detail_task.is_some(), |el| {
                        el.child(loading_dot("loading-commit", cx))
                    })
                    .child(sha_chip(&d.sha, cx)),
            )
            .when(!memo.body.is_empty(), |el| {
                el.child(
                    h_flex()
                        .id("commit-body-toggle")
                        .gap_1()
                        .text_size(rems(text::SMALL))
                        .text_color(muted)
                        .cursor_pointer()
                        .hover(|d| d.text_color(t.colors.foreground))
                        .child(
                            Icon::new(if open {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            })
                            .size(px(12.)),
                        )
                        .child(div().min_w_0().truncate().child(if open {
                            "Hide message".into()
                        } else {
                            memo.preview.clone()
                        }))
                        .on_click(|_, _, cx| {
                            crate::settings::update_layout(cx, |s| s.commit_body = !s.commit_body)
                        }),
                )
                .when(open, |el| {
                    el.child(
                        div()
                            .id("commit-body")
                            .max_h(px(160.))
                            .overflow_y_scroll()
                            .text_size(rems(text::SMALL))
                            .text_color(muted)
                            .child(memo.body.clone()),
                    )
                })
            });
        // A tree lists its folders first.
        let has_dirs = matches!(memo.rows.first(), Some(FileRow::Dir(_)));
        let folders = self.folder_buttons(&["commit"], has_dirs, cx);
        let files_header = files::files_bar(&d.files, folders, cx);
        let rows = memo.rows.clone();
        let files = d.clone();
        let file_list = uniform_list(
            "detail-files",
            rows.len(),
            cx.processor(move |this, range: Range<usize>, _window, cx| {
                range
                    .map(|i| match rows[i] {
                        FileRow::Dir(ref dir) => this.dir_row("commit", dir, ("detail-dir", i), cx),
                        FileRow::File { ix, depth } => {
                            let selected = this.detail_file == ix;
                            let (path, app) = (files.files[ix].path.clone(), cx.entity());
                            diff::file_row(
                                &files.files[ix],
                                selected,
                                depth,
                                ("detail-file", ix),
                                cx,
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.detail_file = ix;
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
        .px_1p5();
        let file_list = self
            .key_area(KeyList::Files, cx)
            .flex_1()
            .min_h_0()
            .child(file_list);
        v_flex()
            .size_full()
            .child(info)
            .child(files_header)
            .child(file_list)
            .into_any_element()
    }
}

/// The Description column keeps this width in a narrow pane. The Author
/// column gives way first, down to the avatar.
const DESCRIPTION_MIN_W: f32 = 320.;

/// The Author column: 150 wide, and down to the avatar in a narrow pane.
fn author_cell() -> Div {
    div()
        .w(px(150.))
        .min_w(px(16.))
        .flex_shrink(1.)
        .overflow_hidden()
}

/// Join the lines that a commit body is wrapped at (often 72 columns), so
/// the text wraps to the width of the pane. Blank lines, list items,
/// indented lines, code fences and trailers (`Refs: #12`) keep their breaks.
fn reflow(body: &str) -> String {
    let mut out = vec![];
    let mut para = vec![];
    let mut fence = false;
    for line in body.lines().map(str::trim_end) {
        let fence_line = line.trim_start().starts_with("```");
        if fence || fence_line || line.is_empty() {
            join_lines(&mut para, &mut out);
            out.push(line.to_string());
            fence ^= fence_line;
        } else {
            para.push(line);
        }
    }
    join_lines(&mut para, &mut out);
    out.join("\n")
}

/// Move the lines of one paragraph to `out`, joined where they are prose.
fn join_lines(para: &mut Vec<&str>, out: &mut Vec<String>) {
    if para.iter().all(|l| is_trailer(l)) {
        out.extend(para.drain(..).map(String::from));
        return;
    }
    // The last line in `out` takes the next line of prose.
    let mut open = false;
    let mut in_item = false;
    for line in para.drain(..) {
        let text = line.trim_start();
        let item = is_list_item(text);
        let indented = text.len() < line.len();
        match out.last_mut() {
            Some(last) if open && !item && (!indented || in_item) => {
                last.push(' ');
                last.push_str(text);
            }
            _ => {
                out.push(line.to_string());
                in_item = item;
                open = item || !indented;
            }
        }
    }
}

fn is_list_item(text: &str) -> bool {
    let rest = text.trim_start_matches(|c: char| c.is_ascii_digit());
    if rest.len() < text.len() {
        return rest.starts_with(". ") || rest.starts_with(") ");
    }
    ["- ", "* ", "+ ", "• "].iter().any(|m| text.starts_with(m))
}

/// `Signed-off-by: …`, `Refs: #12`, `BREAKING CHANGE: …`.
fn is_trailer(line: &str) -> bool {
    line.split_once(": ").is_some_and(|(key, _)| {
        key == "BREAKING CHANGE"
            || !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    })
}

/// The ways to reset the branch to `sha`, for the commit menu.
fn reset_menu(
    menu: gpui_kit::component::menu::PopupMenu,
    sha: &str,
    this: &Entity<GitApp>,
) -> gpui_kit::component::menu::PopupMenu {
    use git::ResetMode::*;
    [
        ("Keep the Changes, Staged", Soft),
        ("Keep the Changes, Not Staged", Mixed),
        ("Discard the Changes…", Hard),
    ]
    .into_iter()
    .fold(menu, |menu, (label, mode)| {
        let (sha, this) = (sha.to_string(), this.clone());
        menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
            let sha = sha.clone();
            this.update(cx, |app, cx| app.reset_to(sha, mode, window, cx));
        }))
    })
}

pub(super) fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

fn ref_badge(r: &git::RefLabel, cx: &App) -> Div {
    let t = cx.theme();
    let (fg, bg, icon) = match r.kind {
        RefKind::Local if r.head => (
            t.colors.primary_foreground,
            t.colors.primary,
            IconName::GitBranch,
        ),
        RefKind::Local => (
            t.colors.primary,
            t.colors.primary.opacity(0.14),
            IconName::GitBranch,
        ),
        RefKind::Remote => (t.colors.muted_foreground, t.colors.muted, IconName::Cloud),
        RefKind::Tag => (
            t.colors.yellow,
            t.colors.yellow.opacity(0.14),
            IconName::Tag,
        ),
    };
    h_flex()
        .flex_none()
        .h(px(18.))
        .px_1p5()
        .gap_1()
        .rounded(px(RADIUS_SM))
        .bg(bg)
        .text_color(fg)
        .text_size(rems(text::CAPTION))
        .font_weight(FontWeight::MEDIUM)
        .child(Icon::new(icon).size(px(11.)))
        .child(div().max_w(px(180.)).truncate().child(r.name.clone()))
}

/// A round badge with the author's initials, colored by name. The
/// initials are a light form of the color on a dark ground, and a dark form
/// on a light ground.
pub(super) fn avatar(name: &str, size: f32, cx: &App) -> impl IntoElement {
    let initials: String = name
        .split_whitespace()
        .filter_map(|w| w.chars().next())
        .take(2)
        .collect::<String>()
        .to_uppercase();
    let hash = name
        .bytes()
        .fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
    let color = graph::lane_color(hash as usize);
    div()
        .flex_none()
        .size(px(size))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(color.opacity(0.22))
        .text_color(if cx.theme().mode.is_dark() {
            color.lighten(0.1)
        } else {
            Hsla { l: 0.3, ..color }
        })
        .text_size(px(size * 0.42))
        .font_weight(FontWeight::BOLD)
        .child(initials)
}

fn sha_chip(sha: &str, cx: &App) -> impl IntoElement {
    let t = cx.theme();
    let full = sha.to_string();
    h_flex()
        .id("sha-chip")
        .gap_1()
        .px_1p5()
        .h(px(20.))
        .rounded(px(RADIUS_SM))
        .bg(t.colors.muted)
        .cursor_pointer()
        .font_family(crate::theme::mono_font(cx))
        .child(sha[..sha.len().min(10)].to_string())
        .child(Icon::new(IconName::Copy).size(px(11.)))
        .tooltip(|window, cx| {
            gpui_kit::component::tooltip::Tooltip::new("Copy SHA").build(window, cx)
        })
        .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(full.clone())))
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that brings in GPUI's `test` macro.
    use super::{Place, reflow};
    use crate::git::Commit;

    /// A list of commits, one for each letter.
    fn list(shas: &str) -> Vec<Commit> {
        shas.chars()
            .map(|c| Commit {
                sha: c.to_string(),
                parents: vec![],
                author: String::new(),
                time: 0,
                subject: String::new(),
                refs: vec![],
                path: None,
            })
            .collect()
    }

    #[test]
    fn a_list_that_loads_again_keeps_its_rows() {
        let (old, new) = (list("abcdef"), list("xyabcdef"));
        let place = Place::new(&old, &new);
        assert_eq!(place.of(2), Some(4));
        // Two new commits at the top move the rows down by two.
        assert_eq!(place.top(3.5), 5.5);
        // At the top, the new commits show.
        assert_eq!(place.top(0.), 0.);
    }

    #[test]
    fn a_list_without_its_top_row_keeps_the_next_one() {
        let (old, new) = (list("abcdef"), list("ade"));
        let place = Place::new(&old, &new);
        assert_eq!(place.of(1), None);
        // "b" and "c" are gone: "d" stays two rows below the top.
        assert_eq!(place.top(1.), 0.);
        assert_eq!(place.top(3.), 1.);
        assert_eq!(Place::new(&old, &[]).top(3.), 3.);
    }

    #[test]
    fn reflow_joins_wrapped_prose() {
        let body = "The workspace embedded the tab. So each render of\nthe window also rendered the tab.\n\nThe tab is now cached.";
        assert_eq!(
            reflow(body),
            "The workspace embedded the tab. So each render of the window also rendered the tab.\n\nThe tab is now cached."
        );
    }

    #[test]
    fn reflow_keeps_lists_code_and_trailers() {
        let body = "Changes:\n- one item that is\n  wrapped\n- two\n1. three\n\n    let x = 1;\n    let y = 2;\n\n```\na\nb\n```\n\nRefs: #12\nSigned-off-by: A <a@b.c>";
        assert_eq!(
            reflow(body),
            "Changes:\n- one item that is wrapped\n- two\n1. three\n\n    let x = 1;\n    let y = 2;\n\n```\na\nb\n```\n\nRefs: #12\nSigned-off-by: A <a@b.c>"
        );
    }

    #[test]
    fn reflow_keeps_a_colon_in_prose() {
        assert_eq!(
            reflow("Note: the old\nkey stays."),
            "Note: the old key stays."
        );
    }
}
