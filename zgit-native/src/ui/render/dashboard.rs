use super::*;
use crate::batch::Operation;

fn cell(text: impl Into<String>, width: f32) -> Div {
    div().w(px(width)).min_w_0().flex_none().truncate().child(text.into())
}

impl View {
    pub(super) fn dashboard(&self, cx: &mut Context<Self>) -> Div {
        let b = &self.board;
        let total = self.tabs.iter().filter(|r| r.layout.is_some()).count();
        let mut bar = row()
            .h(px(54.))
            .px_4()
            .bg(rgb(SIDE))
            .flex_none()
            .child(div().text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).child(msg!(ws_title)))
            .child(caption(format!(msg!(ws_count), b.checked.len(), self.tabs.len())))
            .child(div().flex_1());
        if b.stop.is_some() {
            bar = bar.child(caption(b.progress.clone())).child(btn(
                cx,
                if self.busy { msg!(ws_stop) } else { msg!(stop) },
                Act::Cancel,
                false,
            ));
        } else if !self.busy {
            bar = bar
                .child(btn(cx, msg!(open), Act::Open, false))
                .child(btn(cx, msg!(ws_load), Act::Board(Board::Load), false))
                .child(btn(cx, msg!(ws_save), Act::Board(Board::Save), false))
                .child(btn(cx, msg!(refresh), Act::Refresh, false));
        }
        if !self.busy {
            bar = bar.child(btn(cx, msg!(close), Act::Back, false))
        }
        let mut actions = row().px_4().h(px(50.)).flex_none();
        if b.stop.is_none() && !self.busy {
            actions = actions.child(btn(
                cx,
                if total > 0 && total == b.checked.len() {
                    msg!(ws_clear)
                } else {
                    msg!(ws_select)
                },
                Act::Board(Board::All),
                false,
            ));
            if b.results.values().any(|v| v.0) {
                actions = actions.child(btn(cx, msg!(ws_failed), Act::Board(Board::Failed), false));
            }
            actions = actions.child(div().flex_1());
            for op in [
                Operation::Fetch,
                Operation::Create,
                Operation::Switch,
                Operation::Commit(false),
                Operation::Commit(true),
                Operation::Push,
            ] {
                actions = actions.child(btn(
                    cx,
                    op.title(),
                    Act::Board(Board::Run(op)),
                    !b.checked.is_empty() && op == Operation::Commit(false),
                ));
            }
        } else {
            actions = actions.child(caption(msg!(ws_hint)))
        }
        let header = row()
            .px_4()
            .h(px(32.))
            .flex_none()
            .bg(rgb(SIDE))
            .text_size(px(12.))
            .text_color(rgb(SUB))
            .child(cell("", 36.))
            .child(div().flex_1().child(msg!(ws_column)))
            .child(cell(msg!(ws_branch), 170.))
            .child(cell(msg!(ws_changes), 189.))
            .child(cell(msg!(ws_sync), 100.))
            .child(cell(msg!(ws_result), 175.));
        col()
            .size_full()
            .child(bar)
            .child(actions)
            .child(header)
            .child(
                uniform_list(
                    "workspace-roots",
                    self.tabs.len(),
                    cx.processor(|s, range: std::ops::Range<usize>, _, cx| range.map(|i| s.dashboard_row(i, cx)).collect()),
                )
                .flex_1()
                .min_h_0(),
            )
            .child(
                col()
                    .flex_none()
                    .px_4()
                    .py_3()
                    .gap_1()
                    .bg(rgb(SIDE))
                    .when(!b.message.is_empty(), |v| {
                        v.child(div().text_color(rgb(BLUE)).child(b.message.clone()))
                    })
                    .child(caption(msg!(ws_hint))),
            )
    }

    fn dashboard_row(&self, i: usize, cx: &mut Context<Self>) -> Div {
        let repo = &self.tabs[i];
        let root = &repo.root;
        let b = &self.board;
        let status = b.summaries.get(root);
        let checked = b.checked.contains(root);
        let trusted = repo.layout.is_some();
        let mut line = row()
            .w_full()
            .h(px(64.))
            .px_4()
            .border_b_1()
            .border_color(rgb(BORDER))
            .bg(rgb(if checked { SELECT } else { BG }));
        if trusted {
            line = line.child(
                div()
                    .w(px(36.))
                    .child(btn(cx, if checked { "✓" } else { "□" }, Act::Board(Board::Select(i)), checked)),
            );
        } else {
            line = line.child(cell("—", 36.))
        }
        line = line.child(
            col()
                .flex_1()
                .gap_1()
                .id(("workspace-repo", i))
                .cursor_pointer()
                .child(
                    div()
                        .truncate()
                        .text_color(rgb(BLUE))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(label(root.file_name().map(std::path::Path::new).unwrap_or(root))),
                )
                .child(caption(label(root)).truncate())
                .on_click(cx.listener(move |s, _, _, cx| s.act(Act::Tab(i), cx))),
        );
        match status {
            Some(Ok(summary)) => {
                let [staged, work, conflicts] = summary.counts;
                let info = if !summary.operation.is_empty() {
                    summary.operation.clone()
                } else if summary.upstream.is_empty() {
                    msg!(ws_tracking).into()
                } else {
                    summary.upstream.clone()
                };
                let tracking = summary.tracking.map_or_else(|| "—".to_owned(), |(a, d)| format!("↑ {a}   ↓ {d}"));
                line = line
                    .child(
                        col()
                            .w(px(170.))
                            .gap_1()
                            .child(div().truncate().child(summary.position.branch.clone()))
                            .child(caption(info).truncate()),
                    )
                    .child(
                        cell(format!("{staged}   /   {work}   /   {conflicts}"), 189.).text_color(rgb(if conflicts > 0 {
                            WARN
                        } else {
                            TEXT
                        })),
                    )
                    .child(cell(tracking, 100.));
            }
            _ => {
                let text = match status {
                    Some(Err(e)) => e.as_str(),
                    _ if !trusted => msg!(restricted),
                    _ if b.stop.is_some() => msg!(loading),
                    _ => "—",
                };
                line = line.child(cell(text, 475.).text_color(rgb(if trusted { WARN } else { SUB })));
            }
        }
        let (error, result) = b.results.get(root).map_or((false, "—"), |(failed, msg)| (*failed, msg.as_str()));
        line.child(
            row()
                .w(px(175.))
                .id(("workspace-details", i))
                .cursor_pointer()
                .text_color(rgb(if error { WARN } else { 0x86d6a3 }))
                .child(div().truncate().flex_1().child(result.to_owned()))
                .child(caption("•••"))
                .on_click(cx.listener(move |s, _, _, cx| s.act(Act::Board(Board::Details(i)), cx))),
        )
    }
}
