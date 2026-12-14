use super::*;
use crate::batch::{self, Operation, Request, Summary};
use std::sync::atomic::AtomicBool;

#[derive(Clone, Copy, Debug)]
pub(super) enum Board {
    Toggle,
    Load,
    Save,
    All,
    Failed,
    Select(usize),
    Details(usize),
    Run(Operation),
}

#[derive(Default)]
pub(super) struct Dashboard {
    pub open: bool,
    pub checked: BTreeSet<PathBuf>,
    pub summaries: HashMap<PathBuf, Result<Summary, String>>,
    pub results: HashMap<PathBuf, (bool, String)>,
    pub stop: Option<Arc<AtomicBool>>,
    pub progress: String,
    pub message: String,
}

impl Dashboard {
    fn begin(&mut self) {
        self.message.clear();
        self.results.retain(|path, _| !self.checked.contains(path));
    }

    fn finish(&mut self) -> [usize; 3] {
        let mut counts = [0; 3];
        self.checked.retain(|p| {
            let index = match self.results.get(p) {
                Some((false, _)) => 0,
                Some((true, _)) => 1,
                None => 2,
            };
            counts[index] += 1;
            index != 0
        });
        counts
    }
}

async fn worker<T: Send + 'static>(work: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    let (tx, rx) = async_channel::bounded(1);
    CPU.spawn(move || {
        let _ = tx.send_blocking(work());
    });
    rx.recv().await?
}

fn brief(err: anyhow::Error) -> String {
    format!("{err:#}").chars().take(2048).collect()
}

fn review(request: &Request, text: String) -> bool {
    panel::show(json!({
        "kind":"preview","title":request.op.title(),"detail":msg!(ws_confirm),
        "value":text,"label":msg!(ws_review),"ok":request.op.title()
    }))
    .is_some()
}

impl View {
    pub(super) fn board(&mut self, action: Board, cx: &mut Context<Self>) {
        match action {
            Board::Toggle => {
                self.board.open = !self.board.open;
                if self.board.open {
                    self.board.message.clear();
                    self.scan_board(cx);
                }
            }
            Board::Load | Board::Save => {
                let save = matches!(action, Board::Save);
                self.pick_path(
                    cx,
                    if save {
                        crate::platform::Picker::Save
                    } else {
                        crate::platform::Picker::Workspace
                    },
                    move |s, file, cx| s.config(file, save, cx),
                );
            }
            Board::Select(i) => {
                if let Some(repo) = self.tabs.get(i).filter(|r| r.layout.is_some())
                    && !self.board.checked.remove(&repo.root)
                {
                    self.board.checked.insert(repo.root.clone());
                }
            }
            Board::All | Board::Failed => {
                let failed = matches!(action, Board::Failed);
                let mut next = self
                    .tabs
                    .iter()
                    .filter(|r| r.layout.is_some() && (!failed || self.board.results.get(&r.root).is_some_and(|v| v.0)))
                    .map(|r| r.root.clone())
                    .collect::<BTreeSet<_>>();
                if !failed && next == self.board.checked {
                    next.clear()
                }
                self.board.checked = next;
            }
            Board::Details(i) => {
                let path = &self.tabs[i].root;
                let mut value = label(path);
                if let Some(entry) = self.board.summaries.get(path) {
                    match entry {
                        Ok(s) => value.push_str(&format!(
                            "\n{}  {}\n{}\n{}",
                            s.position.branch, s.position.head, s.upstream, s.operation
                        )),
                        Err(e) => value.push_str(&format!("\n{e}")),
                    }
                }
                if let Some((_, text)) = self.board.results.get(path) {
                    value.push_str(&format!("\n\n{text}"))
                }
                self.dialog(
                    cx,
                    move || panel::show(json!({"kind":"notice","title":msg!(ws_details),"value":value})),
                    |_, _, _| {},
                );
            }
            Board::Run(op) => {
                if self.board.checked.is_empty() {
                    self.board.message = msg!(ws_empty).into();
                    return;
                }
                self.dialog(
                    cx,
                    move || match op {
                        Operation::Commit(_) => panel::input(op.title(), msg!(ws_message), "", false, msg!(ws_preview)),
                        Operation::Switch | Operation::Create => {
                            panel::input(op.title(), msg!(ws_clean), "", true, msg!(ws_preview)).map(|s| s.trim().into())
                        }
                        _ => Some(String::new()),
                    },
                    move |s, value, cx| s.start_batch(Request { op, value }, cx),
                );
            }
        }
    }

    fn config(&mut self, file: PathBuf, save: bool, cx: &mut Context<Self>) {
        let roots: Vec<_> = self.tabs.iter().map(|r| r.root.clone()).collect();
        self.busy = true;
        cx.spawn(async move |this, cx| {
            let result = worker(move || {
                if save {
                    batch::save(&file, &roots)?;
                    Ok(Vec::new())
                } else {
                    let mut extra = batch::load(&file)?;
                    extra.retain(|p| !roots.contains(p));
                    ensure!(roots.len() + extra.len() <= batch::MAX_ROOTS, msg!(ws_invalid));
                    Ok(extra)
                }
            })
            .await;
            let _ = this.update(cx, |s, cx| {
                s.busy = false;
                match result {
                    Err(e) => {
                        let message = brief(e);
                        s.board.message = message.clone();
                        s.status(message.clone(), true, cx);
                        if s.tabs.is_empty() {
                            s.dialog(
                                cx,
                                move || panel::show(json!({"kind":"notice","title":msg!(ws_load),"detail":message})),
                                |_, _, _| {},
                            );
                        }
                    }
                    Ok(_) if save => s.board.message = msg!(ws_saved).into(),
                    Ok(extra) => {
                        let empty = s.tabs.is_empty();
                        for root in extra {
                            s.tabs.push(Repo::restricted(root, s.git.clone()));
                        }
                        if empty {
                            s.activate(0, cx)
                        }
                        s.board.checked.clear();
                        s.board.message = msg!(ws_loaded).into();
                        s.board.open = true;
                        s.scan_board(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn scan_board(&mut self, cx: &mut Context<Self>) {
        self.board.summaries.clear();
        let mut repos = self.tabs.iter().filter(|r| r.layout.is_some()).cloned().collect::<Vec<_>>();
        if repos.is_empty() {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        self.board.stop = Some(stop.clone());
        self.board.progress = msg!(loading).into();
        let total = repos.len();
        cx.spawn(async move |this, cx| {
            for (i, mut repo) in repos.drain(..).enumerate() {
                if stop.load(Ordering::Acquire) {
                    break;
                }
                let path = repo.root.clone();
                repo.cancel = stop.clone();
                let result = worker(move || memory::read(|| Ok(Summary::from(&repo.status()?))))
                    .await
                    .map_err(brief);
                if stop.load(Ordering::Acquire) {
                    break;
                }
                if this
                    .update(cx, |s, cx| {
                        s.board.summaries.insert(path, result);
                        s.board.progress = format!(msg!(ws_progress), msg!(refresh), i + 1, total);
                        cx.notify();
                    })
                    .is_err()
                {
                    return;
                }
            }
            let _ = this.update(cx, |s, cx| {
                if s.board.stop.as_ref().is_some_and(|v| Arc::ptr_eq(v, &stop)) {
                    s.board.stop = None;
                    s.board.progress.clear();
                    cx.notify()
                }
            });
        })
        .detach();
    }

    fn start_batch(&mut self, mut request: Request, cx: &mut Context<Self>) {
        static BATCH: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
        let Ok(permit) = BATCH.try_acquire() else {
            self.board.message = msg!(ws_busy).into();
            return;
        };
        let mut jobs = self
            .tabs
            .iter()
            .filter(|r| r.layout.is_some() && self.board.checked.contains(&r.root))
            .cloned()
            .map(|r| (r, None::<String>))
            .collect::<Vec<_>>();
        if request.value.len() > batch::PREVIEW_LIMIT {
            self.board.message = msg!(ws_limit).into();
            return;
        }
        if jobs.is_empty() || jobs.len() != self.board.checked.len() {
            self.board.message = msg!(ws_changed).into();
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        self.board.stop = Some(stop.clone());
        self.board.begin();
        self.busy = true;
        let prompts = Self::prompts(crate::rebase::Editor::Start, cx);
        cx.spawn(async move |this, cx| {
            let _permit = permit;
            let mut cancelled = false;
            let mut changed = false;
            let mut pending_push = false;
            loop {
                let chained = changed && request.op == Operation::Push;
                let req = Arc::new(request);
                let mut text = String::new();
                if matches!(req.op, Operation::Commit(_)) {
                    text.push_str(&req.value);
                    text.push_str("\n\n");
                }
                let mut plans = Vec::new();
                let count = jobs.len();
                for (i, (repo, expected)) in jobs.into_iter().enumerate() {
                    if stop.load(Ordering::Acquire) {
                        break;
                    }
                    if this
                        .update(cx, |s, cx| {
                            s.board.progress = format!(msg!(ws_progress), msg!(ws_review), i + 1, count);
                            cx.notify();
                        })
                        .is_err()
                    {
                        return;
                    }
                    let r = repo.clone();
                    let action = req.clone();
                    let result = worker(move || memory::read(|| action.prepare(&r, expected.as_deref()))).await;
                    match result {
                        Ok(plan) => {
                            text.push_str(&plan.text);
                            text.push('\n');
                            plans.push((repo, plan));
                        }
                        Err(e) => {
                            let mut reason = brief(e);
                            if chained {
                                reason = format!(msg!(ws_push_failed), reason)
                            }
                            text.push_str(&format!("{} · {}\n{}\n\n", msg!(ws_partial), label(&repo.root), reason));
                            let _ = this.update(cx, |s, cx| {
                                s.board.results.insert(repo.root, (true, reason));
                                cx.notify();
                            });
                        }
                    }
                    if text.len() > batch::PREVIEW_LIMIT {
                        let _ = this.update(cx, |s, _| {
                            s.board.message = if chained {
                                format!(msg!(ws_push_failed), msg!(ws_limit))
                            } else {
                                msg!(ws_limit).into()
                            }
                        });
                        plans.clear();
                        break;
                    }
                }
                if plans.is_empty() || stop.load(Ordering::Acquire) {
                    break;
                }
                if this.read_with(cx, |_, _| ()).is_err() {
                    return;
                }
                if !review(&req, text) {
                    cancelled = true;
                    break;
                }
                let mut commits = Vec::new();
                let count = plans.len();
                for (i, (repo, plan)) in plans.into_iter().enumerate() {
                    if stop.load(Ordering::Acquire) {
                        break;
                    }
                    if this
                        .update(cx, |s, cx| {
                            s.board.progress = format!(msg!(ws_progress), req.op.title(), i + 1, count);
                            cx.notify();
                        })
                        .is_err()
                    {
                        return;
                    }
                    let action = req.clone();
                    let r = repo.clone();
                    let tx = prompts.clone();
                    let cancelled = stop.clone();
                    changed = true;
                    let result = worker(move || {
                        ensure!(!cancelled.load(Ordering::Acquire), msg!(cancelled));
                        action.apply(&r, &plan, tx)
                    })
                    .await;
                    let outcome = match result {
                        Ok(outcome) => {
                            if let Some(id) = outcome.commit {
                                commits.push((repo.clone(), Some(id)));
                            }
                            (false, outcome.message)
                        }
                        Err(e) => {
                            let reason = brief(e);
                            (true, if chained { format!(msg!(ws_push_failed), reason) } else { reason })
                        }
                    };
                    if this
                        .update(cx, |s, cx| {
                            s.board.results.insert(repo.root, outcome);
                            cx.notify();
                        })
                        .is_err()
                    {
                        return;
                    }
                }
                if req.op != Operation::Commit(true) || commits.is_empty() || stop.load(Ordering::Acquire) {
                    break;
                }
                pending_push = true;
                request = Request {
                    op: Operation::Push,
                    value: String::new(),
                };
                jobs = commits;
            }
            let _ = this.update(cx, |s, cx| {
                s.busy = false;
                s.board.stop = None;
                s.board.progress.clear();
                let [succeeded, failed, skipped] = s.board.finish();
                if s.board.message.is_empty() {
                    s.board.message = format!(msg!(ws_done), succeeded, failed, skipped);
                    if stop.load(Ordering::Acquire) {
                        s.board.message.push_str(&format!(" · {}", msg!(ws_cancelled)))
                    } else if cancelled {
                        s.board.message.push_str(&format!(" · {}", msg!(cancelled)))
                    }
                }
                if pending_push && (cancelled || stop.load(Ordering::Acquire)) {
                    s.board.message.push_str(&format!(" · {}", msg!(ws_push_stopped)));
                }
                if changed {
                    s.refresh(cx);
                    s.scan_board(cx);
                } else if s.dirty {
                    s.refresh(cx)
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests;
