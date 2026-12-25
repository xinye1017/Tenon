use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError, sync_channel},
    },
    thread,
    time::{Duration, Instant},
};

use async_channel::Sender;
use notify::{
    Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher,
    event::{ModifyKind, RenameMode},
};

use crate::{Error, Result};

const QUIET: Duration = Duration::from_millis(120);
const MAX_DELAY: Duration = Duration::from_millis(600);
const RAW_CAPACITY: usize = 4096;
const BATCH_CAPACITY: usize = 16;

/// 一段时间内合并后的外部变化。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changes {
    /// 内容或直接子项可能发生变化的路径。
    pub paths: BTreeSet<PathBuf>,
    /// `paths` 中可能被新建、删除或重命名的部分；其余只是内容或子项改变。
    pub entries: BTreeSet<PathBuf>,
    /// 能够确认的重命名，按发生顺序排列。
    pub renames: Vec<(PathBuf, PathBuf)>,
    /// 事件丢失，必须重新扫描已加载的目录。
    pub rescan: bool,
}

/// 递归监听工作区；释放后停止监听并关闭输出通道。
pub struct WorkspaceWatcher {
    _watcher: RecommendedWatcher,
}

impl WorkspaceWatcher {
    pub fn start(root: &Path) -> Result<(Self, async_channel::Receiver<Changes>)> {
        let (raw_sender, raw_receiver) = sync_channel(RAW_CAPACITY);
        let (batch_sender, batch_receiver) = async_channel::bounded(BATCH_CAPACITY);
        let overflowed = Arc::new(AtomicBool::new(false));

        let watch_error = |error: notify::Error| Error::Watch {
            path: root.to_owned(),
            message: error.to_string(),
        };
        let overflow_flag = overflowed.clone();
        let mut watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
            let delivered = event.is_ok_and(|event| raw_sender.try_send(event).is_ok());
            if !delivered {
                overflow_flag.store(true, Ordering::Release);
            }
        })
        .map_err(watch_error)?;
        watcher
            .watch(root, RecursiveMode::Recursive)
            .map_err(watch_error)?;
        thread::spawn(move || forward_batches(&raw_receiver, &overflowed, &batch_sender));
        Ok((Self { _watcher: watcher }, batch_receiver))
    }
}

fn forward_batches(raw: &Receiver<Event>, overflowed: &AtomicBool, output: &Sender<Changes>) {
    while let Ok(event) = raw.recv() {
        let mut batch = Batch::default();
        batch.add(event);
        let deadline = Instant::now() + MAX_DELAY;
        while !batch.is_complete(deadline) {
            match raw.recv_timeout(QUIET) {
                Ok(event) => batch.add(event),
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        batch.changes.rescan |= overflowed.swap(false, Ordering::AcqRel);
        if output.send_blocking(batch.changes).is_err() {
            return;
        }
    }
}

#[derive(Default)]
struct Batch {
    changes: Changes,
    renamed_from: Option<PathBuf>,
}

impl Batch {
    /// 不在一次重命名的两个事件之间截断。
    fn is_complete(&self, deadline: Instant) -> bool {
        self.renamed_from.is_none() && Instant::now() >= deadline
    }

    fn add(&mut self, event: Event) {
        self.changes.rescan |= event.need_rescan();
        if event.kind.is_access() {
            return;
        }
        let renamed_from = self.renamed_from.take();
        match (event.kind, event.paths.as_slice()) {
            (EventKind::Modify(ModifyKind::Name(RenameMode::Both)), [from, to]) => {
                self.changes.renames.push((from.clone(), to.clone()));
            }
            // Windows 把一次重命名报告为相邻的两个事件；不相邻的属于不同操作。
            (EventKind::Modify(ModifyKind::Name(RenameMode::From)), [from]) => {
                self.renamed_from = Some(from.clone());
            }
            (EventKind::Modify(ModifyKind::Name(RenameMode::To)), [to]) => {
                if let Some(from) = renamed_from {
                    self.changes.renames.push((from, to.clone()));
                }
            }
            _ => {}
        }
        let modified = matches!(
            event.kind,
            EventKind::Modify(ModifyKind::Any | ModifyKind::Data(_) | ModifyKind::Metadata(_))
        );
        if !modified {
            self.changes.entries.extend(event.paths.iter().cloned());
        }
        self.changes.paths.extend(event.paths);
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn collect(
        receiver: &async_channel::Receiver<Changes>,
        done: impl Fn(&Changes) -> bool,
    ) -> Changes {
        let mut all = Changes::default();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done(&all) && Instant::now() < deadline {
            if let Ok(changes) = receiver.try_recv() {
                all.paths.extend(changes.paths);
                all.entries.extend(changes.entries);
                all.renames.extend(changes.renames);
                all.rescan |= changes.rescan;
            } else {
                thread::sleep(Duration::from_millis(10));
            }
        }
        assert!(done(&all), "{all:?}");
        all
    }

    #[test]
    fn reports_create_modify_rename_and_delete() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let (watcher, receiver) = WorkspaceWatcher::start(root).unwrap();
        let (old, new) = (root.join("旧 名.md"), root.join("新 名.md"));

        fs::write(&old, "a").unwrap();
        collect(&receiver, |all| all.entries.contains(&old));
        // 写入新文件的内容可能随后单独报告。
        thread::sleep(QUIET * 3);
        while receiver.try_recv().is_ok() {}
        fs::write(&old, "b").unwrap();
        let changes = collect(&receiver, |all| all.paths.contains(&old));
        assert!(changes.entries.is_empty(), "{changes:?}");
        fs::rename(&old, &new).unwrap();
        collect(&receiver, |all| {
            all.renames.contains(&(old.clone(), new.clone()))
        });
        fs::remove_file(&new).unwrap();
        collect(&receiver, |all| all.entries.contains(&new));

        drop(watcher);
        let deadline = Instant::now() + Duration::from_secs(5);
        while !receiver.is_closed() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(receiver.is_closed());
    }

    #[test]
    fn reports_atomic_replacement_of_the_target() {
        let directory = tempfile::tempdir().unwrap();
        let target = directory.path().join("note.md");
        fs::write(&target, "old").unwrap();
        let (_watcher, receiver) = WorkspaceWatcher::start(directory.path()).unwrap();
        let temporary = directory.path().join("note.tmp");
        fs::write(&temporary, "new").unwrap();
        fs::rename(&temporary, &target).unwrap();
        collect(&receiver, |all| all.paths.contains(&target));
    }

    fn renamed(mode: RenameMode, path: &str) -> Event {
        Event::new(EventKind::Modify(ModifyKind::Name(mode))).add_path(path.into())
    }

    #[test]
    fn pairs_only_adjacent_rename_events() {
        let mut batch = Batch::default();
        // `甲` 没有对应的新名称，`乙` 没有对应的旧名称。
        batch.add(renamed(RenameMode::From, "甲.md"));
        batch.add(Event::new(EventKind::Any).add_path("其他.md".into()));
        batch.add(renamed(RenameMode::To, "乙.md"));
        assert_eq!(batch.changes.renames, []);
        assert_eq!(batch.changes.paths.len(), 3);

        let passed = Instant::now();
        batch.add(renamed(RenameMode::From, "丙.md"));
        assert!(!batch.is_complete(passed));
        batch.add(renamed(RenameMode::To, "丁.md"));
        assert_eq!(
            batch.changes.renames,
            [(PathBuf::from("丙.md"), PathBuf::from("丁.md"))]
        );
        assert!(batch.is_complete(passed));
    }
}
