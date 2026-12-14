use super::*;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Kind {
    Working,
    Local,
    Success,
    Cancelled,
    Warning,
    Failure,
}

pub(super) struct Notice {
    pub kind: Kind,
    pub title: String,
    pub detail: String,
    pub open: bool,
    timer: Option<Task<()>>,
}

impl View {
    pub(super) fn notify_git(&mut self, kind: Kind, title: impl Into<String>, detail: impl Into<String>, cx: &mut Context<Self>) {
        let title = title.into();
        let detail = detail.into();
        let timer = matches!(kind, Kind::Local | Kind::Success | Kind::Cancelled).then(|| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_secs(9)).await;
                let _ = this.update(cx, |s, cx| {
                    if let Some(notice) = &mut s.notice {
                        notice.open = false;
                        cx.notify();
                    }
                });
            })
        });
        self.notice = Some(Notice {
            kind,
            title,
            detail,
            open: true,
            timer,
        });
        cx.notify();
    }

    pub(super) fn toggle_notice(&mut self) {
        if let Some(notice) = &mut self.notice {
            notice.timer = None;
            notice.open = !notice.open;
        }
    }

    pub(super) fn notice_details(&self, cx: &mut Context<Self>) {
        let Some(notice) = &self.notice else { return };
        let spec = json!({"kind":"notice","title":notice.title,"detail":notice.detail});
        self.dialog(cx, move || panel::show(spec), |_, _, _| {});
    }
}
