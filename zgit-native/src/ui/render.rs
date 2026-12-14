mod changes;
mod dashboard;
mod history;
mod workspace;
use super::*;
const BG: u32 = 0x1e1f22;
const SIDE: u32 = 0x2b2d30;
const BORDER: u32 = 0x393b40;
const SUB: u32 = 0xa8adbd;
const TEXT: u32 = 0xdfe1e5;
const ACCENT: u32 = 0x3574f0;
const SELECT: u32 = 0x2e436e;
const BLUE: u32 = 0x85bcff;
const WARN: u32 = 0xffbc7d;
fn row() -> Div {
    div().flex().flex_row().items_center().gap_2()
}
fn col() -> Div {
    div().flex().flex_col().min_h_0().min_w_0()
}
fn caption(s: impl Into<String>) -> Div {
    div().text_color(rgb(SUB)).text_size(px(12.)).child(s.into())
}
fn btn(cx: &mut Context<View>, label: impl Into<String>, a: Act, active: bool) -> impl IntoElement {
    let label = label.into();
    row()
        .id(format!("{a:?} {label}"))
        .h(px(28.))
        .px_3()
        .flex_none()
        .rounded_md()
        .cursor_pointer()
        .bg(rgb(if active { ACCENT } else { BORDER }))
        .text_color(rgb(if active { 0xffffff } else { TEXT }))
        .hover(move |e| e.bg(rgb(if active { 0x4682fa } else { 0x494b50 })))
        .child(label)
        .on_click(cx.listener(move |s, _, _, cx| s.act(a, cx)))
}
impl Render for View {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let visible = !self.board.open && self.workspace.blame.is_none() && !self.tabs.is_empty();
        let history = visible && self.mode == Mode::History;
        panel::sync_editors!(
            self.history.search.view,
            history,
            self.review.editor.view,
            visible && self.in_commit()
        );
        col()
            .track_focus(&self.focus)
            .when(history, |root| {
                root.key_context("History")
                    .on_action(cx.listener(|s, _: &HistoryUp, _, cx| s.move_revision(-1, cx)))
                    .on_action(cx.listener(|s, _: &HistoryDown, _, cx| s.move_revision(1, cx)))
                    .on_action(cx.listener(|s, _: &HistoryCopy, _, cx| s.act(Act::CopyHash, cx)))
                    .on_action(cx.listener(|s, _: &HistoryEnter, w, cx| {
                        if s.history.search.view.focus_handle(cx).is_focused(w) {
                            w.focus(&s.focus, cx);
                            s.act(Act::Find, cx)
                        } else {
                            s.open_history_file(s.history.selected_file, cx)
                        }
                    }))
            })
            .size_full()
            .bg(rgb(BG))
            .text_color(rgb(TEXT))
            .text_size(px(13.))
            .on_action(cx.listener(|s, _: &ShowBoard, w, cx| {
                w.focus(&s.focus, cx);
                s.act(Act::Board(Board::Toggle), cx)
            }))
            .on_action(cx.listener(|s, _: &Open, _, cx| s.act(Act::Open, cx)))
            .on_action(cx.listener(|s, _: &Close, w, cx| {
                if s.tabs.is_empty() {
                    w.remove_window()
                } else {
                    s.act(Act::Close, cx)
                }
            }))
            .on_action(cx.listener(|s, _: &Refresh, _, cx| s.act(Act::Refresh, cx)))
            .on_action(cx.listener(|s, _: &Search, w, cx| {
                if !s.board.open && s.mode == Mode::History && !s.tabs.is_empty() {
                    w.focus(&s.history.search.view.focus_handle(cx), cx);
                    s.history.search.focus();
                }
            }))
            .on_action(cx.listener(|s, _: &CommitIndex, _, cx| s.act(Act::Review, cx)))
            .on_action(cx.listener(|s, _: &Submit, _, cx| s.act(Act::Submit(false), cx)))
            .on_action(cx.listener(|s, _: &SubmitPush, _, cx| {
                if s.in_commit() {
                    s.act(Act::Submit(true), cx)
                } else {
                    s.act(Act::Review, cx)
                }
            }))
            .on_action(cx.listener(|s, _: &ShowPush, _, cx| s.act(Act::Preview, cx)))
            .on_action(cx.listener(|s, _: &Back, _, cx| s.act(Act::Back, cx)))
            .on_action(cx.listener(|s, _: &NextChange, _, cx| s.act(Act::Seek(1), cx)))
            .on_action(cx.listener(|s, _: &PrevChange, _, cx| s.act(Act::Seek(-1), cx)))
            .on_action(cx.listener(|s, _: &ShowDiff, _, cx| {
                if s.board.open {
                    return;
                }
                if s.mode == Mode::History {
                    s.open_history_file(s.history.selected_file, cx)
                } else if s.file.is_some() {
                    s.act(Act::Full, cx)
                }
            }))
            .on_action(cx.listener(|s, _: &ShowHistory, w, cx| {
                w.focus(&s.focus, cx);
                s.act(Act::Mode(Mode::History), cx)
            }))
            .when(self.tabs.is_empty(), |root| {
                root.child(
                    col()
                        .size_full()
                        .items_center()
                        .justify_center()
                        .gap_4()
                        .child(
                            div()
                                .text_size(px(42.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(BLUE))
                                .child("ZGit"),
                        )
                        .child(div().text_size(px(23.)).child(msg!(open_a_git_repository)))
                        .child(caption(msg!(welcome_hint)))
                        .child(row().mt_3().child(btn(cx, msg!(open_repository_o), Act::Open, true)).child(btn(
                            cx,
                            msg!(git_path),
                            Act::Git,
                            false,
                        )))
                        .child(btn(cx, msg!(ws_load), Act::Board(Board::Load), false))
                        .child(caption(label(&self.git))),
                )
            })
            .when(!self.tabs.is_empty(), |root| {
                if self.board.open {
                    return root.child(self.dashboard(cx));
                }
                let r = self.repo();
                let trusted = self.trusted();
                let mut top = row()
                    .h(px(52.))
                    .px_4()
                    .flex_none()
                    .bg(rgb(SIDE))
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .child(
                        div()
                            .text_size(px(18.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(BLUE))
                            .mr_2()
                            .child("ZGit"),
                    );
                let mut tabs = row().id("tabs").flex_1().overflow_x_scroll();
                for (i, t) in self.tabs.iter().enumerate() {
                    let name = t.root.file_name().map_or_else(|| t.root.to_string_lossy(), |v| v.to_string_lossy());
                    tabs = tabs.child(btn(cx, name, Act::Tab(i), self.active == i));
                }
                top = top
                    .child(btn(cx, msg!(ws_title), Act::Board(Board::Toggle), false))
                    .child(tabs)
                    .child(btn(cx, "×", Act::Close, false))
                    .child(btn(cx, msg!(open), Act::Open, false))
                    .child(btn(cx, msg!(refresh), Act::Refresh, false))
                    .child(if trusted {
                        btn(cx, msg!(actions_menu), Act::Action(Action::Menu), false)
                    } else {
                        btn(cx, msg!(git_path), Act::Git, false)
                    });
                if trusted {
                    top = top
                        .child(btn(cx, msg!(branch_list), Act::Tool(Tool::Branches), self.workspace.open))
                        .child(btn(cx, msg!(commit), Act::Review, self.in_commit()))
                        .child(btn(cx, msg!(history), Act::Mode(Mode::History), self.mode == Mode::History))
                        .child(btn(cx, msg!(push_action), Act::Preview, self.mode == Mode::Push));
                    if !self.state.conflicts.is_empty() {
                        top = top.child(btn(
                            cx,
                            format!("{} ({})", msg!(conflicts), self.state.conflicts.len()),
                            Act::Mode(Mode::Conflict),
                            false,
                        ))
                    }
                }
                if !trusted && self.mode == Mode::History && !self.history.tools {
                    top = top.child(btn(cx, msg!(trust_repository), Act::Trust, false))
                }
                if self.busy {
                    top = top.child(btn(cx, msg!(stop), Act::Cancel, false))
                }
                let mut body = row().items_start().gap_0().flex_1().min_h_0();
                let mut side = col()
                    .w(px(226.))
                    .flex_none()
                    .h_full()
                    .bg(rgb(SIDE))
                    .border_r_1()
                    .border_color(rgb(BORDER))
                    .p_3()
                    .gap_2();
                if trusted {
                    side = side
                        .child(caption(msg!(heading_current_branch)))
                        .child(
                            div()
                                .text_size(px(16.))
                                .text_color(rgb(BLUE))
                                .truncate()
                                .child(format!("⑂  {}", self.state.branch)),
                        )
                        .child(
                            caption(if self.state.upstream.is_empty() {
                                msg!(no_upstream).into()
                            } else {
                                self.state.upstream.clone()
                            })
                            .truncate(),
                        );
                } else {
                    side = side
                        .child(caption(msg!(heading_restricted_mode)))
                        .child(div().text_color(rgb(SUB)).child(msg!(zgit_reads_the_head_history_without)))
                        .child(btn(cx, msg!(trust_repository), Act::Trust, true));
                }
                let mut nav = col().mt_2().gap_1();
                for (mode, title) in [
                    (Mode::History, msg!(history)),
                    (Mode::Index, msg!(commit)),
                    (Mode::Conflict, msg!(conflicts)),
                ] {
                    if mode != Mode::History && !trusted {
                        continue;
                    }
                    let active = self.mode == mode;
                    nav = nav.child(
                        row()
                            .h(px(32.))
                            .px_2()
                            .rounded_md()
                            .id(title)
                            .cursor_pointer()
                            .bg(rgb(if active { SELECT } else { SIDE }))
                            .hover(|e| e.bg(rgb(BORDER)))
                            .child(div().flex_1().child(title))
                            .child(caption(if mode == Mode::History {
                                msg!(shortcut_history).into()
                            } else if mode == Mode::Index {
                                msg!(shortcut_commit).into()
                            } else {
                                self.list(mode).len().to_string()
                            }))
                            .on_click(
                                cx.listener(move |s, _, _, cx| s.act(if mode == Mode::Index { Act::Review } else { Act::Mode(mode) }, cx)),
                            ),
                    );
                }
                side = side.child(nav);
                if trusted {
                    let mut ops = col().id("operations").flex_1().overflow_y_scroll().gap_2().mt_1();
                    if !self.state.operation.is_empty() && self.state.operation != msg!(rebase) {
                        ops = ops.child(
                            div()
                                .text_color(rgb(WARN))
                                .child(format!("{}  {}", self.state.operation, self.state.progress)),
                        );
                        ops = ops.child(row().child(btn(cx, msg!(continue), Act::Run(msg!(continue)), false)).child(btn(
                            cx,
                            msg!(abort),
                            Act::Run(msg!(abort)),
                            false,
                        )));
                    }
                    for (title, pairs) in [
                        (
                            msg!(heading_branch),
                            vec![(msg!(switch), msg!(new_branch)), (msg!(merge), msg!(rebase))],
                        ),
                        (msg!(heading_stash), vec![(msg!(stash), msg!(stash_list))]),
                        (msg!(heading_remote), vec![(msg!(fetch), msg!(pull)), (msg!(push), "")]),
                    ] {
                        ops = ops.child(caption(title).mt_2());
                        for (a, b) in pairs {
                            let mut pair = row().child(btn(cx, a, Act::Run(a), false));
                            if !b.is_empty() {
                                pair = pair.child(btn(cx, b, Act::Run(b), false))
                            }
                            ops = ops.child(pair)
                        }
                    }
                    side = side.child(ops);
                }
                if self.workspace.open && self.workspace.blame.is_none() {
                    body = body.child(self.branches_panel(cx))
                }
                if self.workspace.blame.is_some() {
                    body = body.child(self.blame_panel(cx))
                } else if self.in_commit() {
                    body = body.child(self.commit_tool(cx)).child(self.comparison(cx))
                } else if self.mode == Mode::Push {
                    body = body.child(self.push_panel(cx)).child(self.comparison(cx))
                } else if self.mode == Mode::Revision {
                    body = body.child(self.revision_panel(cx)).child(self.comparison(cx))
                } else {
                    let tools = self.history.tools;
                    if self.mode != Mode::History || tools {
                        body = body.child(side)
                    }
                    body = body.child(if self.mode == Mode::History {
                        self.history(window, cx)
                    } else {
                        self.detail(cx)
                    })
                }
                let line = if self.message.is_empty() {
                    label(&r.root)
                } else {
                    self.message.clone()
                };
                let mut footer = row()
                    .flex_none()
                    .h(px(34.))
                    .bg(rgb(SIDE))
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .px_3()
                    .child(
                        div()
                            .id("message")
                            .cursor_pointer()
                            .truncate()
                            .flex_1()
                            .text_color(rgb(if self.error { WARN } else { SUB }))
                            .child(line)
                            .on_click(cx.listener(|s, _, _, cx| s.act(Act::Detail, cx))),
                    );
                if let Some(res) = &self.retry {
                    footer = footer.child(btn(cx, format!(msg!(retry_staging), label(&res.path)), Act::Retry, true))
                }
                if self.loading || self.reading || self.history.loading || self.history.pending {
                    footer = footer.child(caption(msg!(loading)))
                }
                if let Some(notice) = &self.notice {
                    let (icon, color) = notice.style();
                    footer = footer.child(
                        row()
                            .id("git-notice-toggle")
                            .cursor_pointer()
                            .px_2()
                            .rounded_md()
                            .hover(|d| d.bg(rgb(BORDER)))
                            .text_color(rgb(color))
                            .child(format!("{icon}  {}", notice.title))
                            .on_click(cx.listener(|s, _, _, cx| s.act(Act::ToggleNotice, cx))),
                    );
                }
                footer = footer.child(caption(r.layout.map_or_else(|| msg!(restricted).to_string(), |l| l.version)));
                let mut root = root.child(top);
                if trusted && self.state.operation == msg!(rebase) && !self.busy {
                    let mut bar = row()
                        .h(px(41.))
                        .flex_none()
                        .px_3()
                        .bg(rgb(SIDE))
                        .border_b_1()
                        .border_color(rgb(BORDER))
                        .child(
                            div()
                                .text_color(rgb(WARN))
                                .child(format!("{}  {}", msg!(plan_paused), self.state.progress)),
                        )
                        .child(div().flex_1());
                    if self.state.conflicts.is_empty() {
                        bar = bar.child(btn(cx, msg!(continue), Act::Run(msg!(continue)), true));
                    } else {
                        bar = bar.child(caption(msg!(plan_conflicts)));
                    }
                    if self.state.can_edit_plan {
                        bar = bar.child(btn(cx, msg!(plan_edit), Act::Run(msg!(plan_edit)), false));
                    }
                    for action in [msg!(skip), msg!(abort), msg!(quit)] {
                        bar = bar.child(btn(cx, action, Act::Run(action), false));
                    }
                    root = root.child(bar);
                }
                root.child(body)
                    .child(footer)
                    .when_some(self.notice.as_ref().filter(|n| n.open), |root, notice| {
                        root.child(notice.card(self.mode, cx))
                    })
            })
    }
}
impl Notice {
    fn style(&self) -> (&'static str, u32) {
        match self.kind {
            Kind::Working => ("…", BLUE),
            Kind::Local | Kind::Success => ("✓", 0x73c991),
            Kind::Cancelled => ("–", SUB),
            Kind::Warning => ("!", WARN),
            Kind::Failure => ("!", 0xff8585),
        }
    }

    fn card(&self, mode: Mode, cx: &mut Context<View>) -> impl IntoElement {
        let (icon, color) = self.style();
        let mut heading = row()
            .child(
                div()
                    .text_size(px(17.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(color))
                    .child(icon),
            )
            .child(
                div()
                    .flex_1()
                    .truncate()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.title.clone()),
            );
        if self.kind != Kind::Working {
            heading = heading.child(btn(cx, "×", Act::ToggleNotice, false));
        }
        let mut card = col()
            .id("git-notice")
            .occlude()
            .absolute()
            .bottom(px(48.))
            .right(px(16.))
            .w(px(384.))
            .p_3()
            .gap_2()
            .bg(rgb(0x303237))
            .border_1()
            .border_color(rgb(0x52555e))
            .rounded_lg()
            .shadow_lg()
            .child(heading);
        for line in self.detail.lines().take(2) {
            card = card.child(div().truncate().child(line.to_string()));
        }
        if self.kind != Kind::Working {
            let mut actions = row().child(btn(cx, msg!(log_details), Act::NoticeDetails, false));
            if self.kind == Kind::Local && mode != Mode::Push {
                actions = actions.child(btn(cx, msg!(push_action), Act::Preview, true));
            } else if self.kind == Kind::Success && mode != Mode::History {
                actions = actions.child(btn(cx, msg!(history), Act::Mode(Mode::History), false));
            }
            card = card.child(actions);
        }
        card
    }
}
impl View {
    fn detail(&self, cx: &mut Context<Self>) -> Div {
        let mode = self.mode;
        let mut header = row()
            .h(px(50.))
            .px_3()
            .flex_none()
            .border_b_1()
            .border_color(rgb(BORDER))
            .child(div().flex_1().child(msg!(conflicts)));
        if self.file.is_some() {
            header = header
                .child(btn(cx, msg!(resolve), Act::Resolve, true))
                .child(btn(cx, msg!(stage_file), Act::Stage, false))
        }
        let list = self.list(mode);
        let pane = col()
            .w(px(246.))
            .h_full()
            .flex_none()
            .border_r_1()
            .border_color(rgb(BORDER))
            .child(caption(format!(msg!(heading_files), list.len())).p_3())
            .child(
                uniform_list(
                    "files",
                    list.len(),
                    cx.processor(|s, range: std::ops::Range<usize>, _, cx| {
                        range
                            .map(|i| {
                                let f = &s.list(s.mode)[i];
                                let selected = s.file.as_ref() == Some(f);
                                let group = s.workspace.lists.group(&f.path);
                                col()
                                    .w_full()
                                    .h(px(46.))
                                    .px_3()
                                    .justify_center()
                                    .id(("file", i))
                                    .cursor_pointer()
                                    .bg(rgb(if selected { SELECT } else { BG }))
                                    .hover(|e| e.bg(rgb(BORDER)))
                                    .child(
                                        row()
                                            .child(div().text_color(rgb(if f.kind == "D" { WARN } else { BLUE })).child(f.kind.clone()))
                                            .child(
                                                div()
                                                    .truncate()
                                                    .flex_1()
                                                    .child(label(f.path.file_name().unwrap_or_default().as_ref())),
                                            ),
                                    )
                                    .child(
                                        caption(format!("{}  {}", group, label(f.path.parent().unwrap_or(std::path::Path::new("")))))
                                            .truncate(),
                                    )
                                    .on_click(cx.listener(move |s, _, _, cx| s.act(Act::File(i), cx)))
                            })
                            .collect()
                    }),
                )
                .flex_1()
                .min_h_0(),
            );
        let mut content = col().h_full().flex_1();
        if let Some(file) = &self.file {
            content = content.child(caption(label(&file.path)).truncate().p_3())
        }
        content = content.child(caption(msg!(conflict_hint)).p_4());
        col()
            .flex_1()
            .h_full()
            .child(header)
            .child(row().gap_0().flex_1().min_h_0().child(pane).child(content))
    }
}
