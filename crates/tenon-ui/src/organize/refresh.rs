use std::{
    path::Path,
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

use gpui_kit::*;
use tenon_core::{
    organize::{Index, Progress},
    watcher::Changes,
};

use super::Organizer;

/// 连续修改时合并索引的写入；索引只是缓存。
const SAVE_DELAY: Duration = Duration::from_secs(2);

impl Organizer {
    /// 文件的外部变化。只重新读取受影响的笔记；文件夹变化或事件丢失时重新枚举授权范围。
    pub fn apply_changes(&mut self, changes: &Changes, cx: &mut Context<Self>) {
        if self.broken.is_some() || !self.scope.is_ready() {
            return;
        }
        // 任何文件变化都可能影响链接。
        let paths = changes.paths.iter().map(AsRef::as_ref);
        if changes.rescan || !self.moves.is_own(paths) {
            self.plan.expire();
        }
        let root = self.workspace.root().to_owned();
        let relative = |path: &Path| path.strip_prefix(&root).ok().map(Path::to_owned);
        let mut followed = false;
        for (from, to) in &changes.renames {
            if let (Some(from), Some(to)) = (relative(from), relative(to))
                && self.scope.allows(&from)
                && self.scope.allows(&to)
            {
                followed |= self
                    .records
                    .follow_rename(&self.workspace, &self.index, &from, &to);
            }
        }
        if followed {
            self.save_records(cx);
        }
        if changes.rescan {
            return self.scan(cx);
        }
        for path in &changes.paths {
            let Some(relative) = relative(path) else {
                continue;
            };
            let affected = self.scope.allows(&relative)
                || self.scope.sources.iter().any(|source| {
                    relative.starts_with(&source.path) || source.path.starts_with(&relative)
                });
            if affected {
                *self.touched.entry(relative).or_default() |= changes.entries.contains(path);
            }
        }
        self.update_touched(cx);
    }

    /// 核对积累的变化。扫描或上一批核对结束后会再次调用。
    fn update_touched(&mut self, cx: &mut Context<Self>) {
        if self.touched.is_empty() || self.progress.is_some() || self.updating.is_some() {
            return;
        }
        let touched: Vec<_> = std::mem::take(&mut self.touched)
            .into_iter()
            .map(|(path, entry)| self.index.touch(&path, entry))
            .collect();
        let (workspace, scope) = (self.workspace.clone(), self.scope.clone());
        let read = cx.background_spawn(async move {
            touched
                .into_iter()
                .map(|touched| Some((touched.read(&workspace, &scope)?, touched.path)))
                .collect::<Option<Vec<_>>>()
        });
        self.updating = Some(cx.spawn(async move |this, cx| {
            let found = read.await;
            let _ = this.update(cx, |this, cx| {
                this.updating = None;
                let Some(found) = found else {
                    return this.scan(cx);
                };
                let mut changed = false;
                for (found, path) in found {
                    if this.index.apply(&path, found) {
                        this.judgments.update(&this.index, &this.scope, &path);
                        changed = true;
                    }
                }
                if changed {
                    this.index_changed(cx);
                    this.save_index(SAVE_DELAY, cx);
                }
                this.update_touched(cx);
            });
        }));
    }

    pub(super) fn scan(&mut self, cx: &mut Context<Self>) {
        self.stop_scanning();
        if self.broken.is_some() || !self.scope.is_ready() {
            return;
        }
        self.progress = Some(Progress::default());
        let (workspace, scope) = (self.workspace.clone(), self.scope.clone());
        let (previous, cancelled) = (self.index.clone(), self.cancelled.clone());
        let (rules, mut judgments) = (self.policy.rules.current().clone(), self.judgments.clone());
        let (sender, receiver) = async_channel::bounded(1);
        let scan = cx.background_spawn(async move {
            let index = Index::scan(&workspace, &scope, &previous, &cancelled, |progress| {
                // 界面来不及显示的中间进度可以丢弃。
                let _ = sender.try_send(progress);
            })?;
            judgments.refresh(&index, &rules, &scope);
            Some((index, judgments))
        });
        self.scanning = cx.spawn(async move |this, cx| {
            while let Ok(progress) = receiver.recv().await {
                let _ = this.update(cx, |this, cx| {
                    this.progress = Some(progress);
                    cx.notify();
                });
            }
            let scanned = scan.await;
            let _ = this.update(cx, |this, cx| {
                this.progress = None;
                if let Some((index, judgments)) = scanned {
                    this.index = index;
                    this.judgments = judgments;
                    this.index_changed(cx);
                    this.save_index(Duration::ZERO, cx);
                }
                // 扫描期间的变化可能晚于对该文件的读取。
                this.update_touched(cx);
                cx.notify();
            });
        });
        cx.notify();
    }

    /// 停止扫描与核对，丢弃它们的结果和尚未写入的索引。
    pub(super) fn stop_scanning(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
        self.cancelled = Arc::default();
        self.scanning = Task::ready(());
        self.updating = None;
        self.touched.clear();
        self.saving_index = Task::ready(());
        self.progress = None;
    }

    pub(super) fn cancel_scan(&mut self, cx: &mut Context<Self>) {
        self.cancelled.store(true, Ordering::Relaxed);
        cx.notify();
    }

    fn index_changed(&mut self, cx: &mut Context<Self>) {
        self.metrics = super::metrics::State::default();
        self.candidates
            .retain(|path, candidate| candidate.is_current(&self.index, &self.scope, path));
        self.find_renames(cx);
        self.refresh_question();
        self.refresh_review();
        cx.notify();
    }

    /// 更新疑似重命名的列表。旧路径是否还在需要访问磁盘，放在后台核对。
    pub(super) fn find_renames(&mut self, cx: &mut Context<Self>) {
        let mut suspected = self.records.suspected_renames(&self.index);
        let known = self.suspected.len();
        self.suspected.retain(|item| {
            // 两者都按旧路径排序。
            suspected
                .binary_search_by(|other| other.from.cmp(&item.from))
                .is_ok_and(|index| suspected[index] == *item)
        });
        if self.suspected.len() != known {
            self.refresh_question();
        }
        if suspected == self.suspected {
            self.checking_renames = Task::ready(());
            return;
        }
        let root = self.workspace.root().to_owned();
        let check = cx.background_spawn(async move {
            suspected.retain(|item| !root.join(&item.from).exists());
            suspected
        });
        self.checking_renames = cx.spawn(async move |this, cx| {
            let suspected = check.await;
            let _ = this.update(cx, |this, cx| {
                this.suspected = suspected;
                this.refresh_question();
                cx.notify();
            });
        });
    }

    /// 写入失败时下次重新扫描。
    fn save_index(&mut self, delay: Duration, cx: &mut Context<Self>) {
        self.saving_index = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, |this, cx| {
                let (store, index) = (this.store.clone(), this.index.clone());
                this.write(
                    move || {
                        let _ = store.save_index(&index);
                        Ok(())
                    },
                    cx,
                );
            });
        });
    }
}
