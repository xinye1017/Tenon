//! 整批移动与撤销。它不是一个原子操作：逐篇移动，出错就停下，已移动的不会自动搬回。
//!
//! 开始前写下整批清单，之后每一步追加一行。中断后按清单与磁盘现状核对，不重放。

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write as _},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use serde::{Deserialize, Serialize};

use super::{
    MoveRecord, Plan, Records, Store, Survey,
    identity::FileIdentity,
    moves::{Failure, Ledger, Observed, disk, new_id, observe, refuse, transfer, workspace_id},
    plan::{Item, Problem, Repairs},
};
use crate::{Error, Result, workspace::Workspace};

const JOURNAL: &str = "batch.jsonl";
const MAX_BATCHES: usize = 20;

/// 可以撤销的一批移动。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchRecord {
    pub id: String,
    /// 本批新建的文件夹，上级在前。
    pub folders: Vec<(PathBuf, FileIdentity)>,
    pub moves: Vec<MoveRecord>,
    /// 中途停下。接着移动的笔记并入这一批，因为它们之间可能有链接，只能一起撤销。
    open: bool,
}

/// 清单中的一行。
#[derive(Debug, Clone, Serialize, Deserialize)]
enum Entry {
    Begin {
        id: String,
        /// 所撤销的一批。
        undoes: Option<String>,
        workspace: String,
        steps: Vec<(PathBuf, PathBuf)>,
    },
    Created(PathBuf, FileIdentity),
    /// 即将移动；下一行说明结果。
    Moving(Box<MoveRecord>),
    Moved,
    NotMoved,
    Removed(PathBuf),
    Ended {
        stopped: Option<String>,
    },
}

/// 一批移动的结果，等待登记。丢弃时保留清单。
#[derive(Debug)]
pub struct Settled {
    /// 这一批实际完成的移动与新建的文件夹。
    pub record: BatchRecord,
    undoes: Option<String>,
    /// 没有移动的旧路径与新路径。
    pub remaining: Vec<(PathBuf, PathBuf)>,
    /// 提前停下的原因。
    pub stopped: Option<String>,
    /// 撤销时已删除的空文件夹。
    pub removed: Vec<PathBuf>,
    ended: bool,
    _lock: File,
}

#[derive(Debug)]
pub enum BatchRecovery {
    Nothing,
    Settled(Box<Settled>),
    /// 保留现场，由用户处理。
    Hold {
        paths: Option<(PathBuf, PathBuf)>,
        reason: String,
    },
}

impl Settled {
    pub fn is_undo(&self) -> bool {
        self.undoes.is_some()
    }
}

impl BatchRecord {
    /// 已经登记过 `other`，包括并入之后。
    fn includes(&self, other: &Self) -> bool {
        self.id == other.id
            || other
                .moves
                .first()
                .is_some_and(|moved| self.moves.iter().any(|own| own.plan_id == moved.plan_id))
            || other
                .folders
                .first()
                .is_some_and(|folder| self.folders.contains(folder))
    }

    /// 撤销这一批的计划：按相反顺序，附带不能撤销的原因。只读。
    pub fn undo_plan(&self, workspace: &Workspace, survey: &Survey) -> Plan {
        self.reversed(workspace, survey, Repairs::Any)
    }

    fn reversed(&self, workspace: &Workspace, survey: &Survey, repairs: Repairs) -> Plan {
        let candidates = self
            .moves
            .iter()
            .rev()
            .map(|record| record.undo_candidate(workspace, survey))
            .collect();
        Plan::of(workspace, survey, candidates, Vec::new(), repairs)
    }

    /// 移动后再次检查链接；返回现在已经失效的引用。
    pub fn broken_links(&self, workspace: &Workspace, survey: &Survey) -> Vec<Problem> {
        self.reversed(workspace, survey, Repairs::None)
            .items
            .into_iter()
            .flat_map(|item| item.problems)
            .filter(|problem| problem.already)
            .collect()
    }
}

struct Journal {
    file: File,
    path: PathBuf,
    entries: Vec<Entry>,
}

impl Journal {
    /// 落盘之后才算写下。
    fn append(&mut self, entry: Entry) -> Result<()> {
        let mut line = serde_json::to_vec(&entry).map_err(io::Error::other);
        if let Ok(line) = &mut line {
            line.push(b'\n');
        }
        line.and_then(|line| {
            self.file.write_all(&line)?;
            self.file.sync_data()
        })
        .map_err(|source| Error::Write {
            path: self.path.clone(),
            source,
        })?;
        self.entries.push(entry);
        Ok(())
    }
}

impl Store {
    pub(super) fn has_batch(&self) -> bool {
        fs::symlink_metadata(self.journal_path()).is_ok()
    }

    fn journal_path(&self) -> PathBuf {
        self.directory().join(JOURNAL)
    }

    /// 执行用户确认过的整份计划，或撤销一批。`survey` 是确认之后重新检查的结果，
    /// 与确认时有任何不同就不开始。`cancelled` 变为真时，不再开始下一篇。
    /// 每完成一篇调用一次 `progress`。
    #[expect(clippy::too_many_arguments)]
    pub fn move_batch(
        &self,
        workspace: &Workspace,
        confirmed: &Plan,
        undoes: Option<&BatchRecord>,
        records: &Records,
        survey: &Survey,
        cancelled: &AtomicBool,
        mut progress: impl FnMut(usize),
    ) -> Result<Settled> {
        let lock = self.lock_moves()?;
        if !self.ledger()?.enabled {
            return refuse("还没有允许在这个工作区移动笔记");
        }
        if self.has_pending_move() {
            return refuse("有移动等待核对，暂时不能移动");
        }
        let current = match undoes {
            None => confirmed.again(workspace, survey),
            Some(batch) => batch.undo_plan(workspace, survey),
        };
        if !current.movable().eq(confirmed.movable()) || current.folders != confirmed.folders {
            let reason = current
                .items
                .iter()
                .find_map(|item| Some((item, item.problems.first()?)))
                .map_or_else(String::new, |(item, problem)| {
                    format!("：{}，{}", item.from.display(), problem.message)
                });
            return refuse(format!(
                "确认之后情况有变，没有移动任何笔记{reason}。请重新生成计划"
            ));
        }
        let steps: Vec<_> = confirmed.movable().collect();
        if steps.is_empty() && undoes.is_none_or(|batch| batch.folders.is_empty()) {
            return refuse("没有可以移动的笔记");
        }

        let path = self.journal_path();
        let file = OpenOptions::new()
            .append(true)
            .create_new(true)
            .open(&path)
            .map_err(|source| Error::Write {
                path: path.clone(),
                source,
            })?;
        let mut journal = Journal {
            file,
            path,
            entries: Vec::new(),
        };
        let id = new_id("batch");
        let begin = journal.append(Entry::Begin {
            id,
            undoes: undoes.map(|batch| batch.id.clone()),
            workspace: workspace_id(workspace),
            steps: steps
                .iter()
                .map(|item| (item.from.clone(), item.to.clone()))
                .collect(),
        });
        if let Err(error) = begin {
            drop(journal);
            let _ = fs::remove_file(self.journal_path());
            return Err(error);
        }
        let stopped = run(
            workspace,
            confirmed,
            &steps,
            undoes,
            records,
            cancelled,
            &mut journal,
            &mut progress,
        )?;
        journal.append(Entry::Ended { stopped })?;
        match replay(workspace, journal.entries, false, lock) {
            BatchRecovery::Settled(settled) => Ok(*settled),
            BatchRecovery::Nothing | BatchRecovery::Hold { .. } => {
                refuse("移动后的核对没有通过，已保留现场，请在“计划”中查看")
            }
        }
    }

    /// 核对上次中断的整批移动。没有允许移动时不查看任何笔记。
    /// `give_up` 表示用户已自行处理不能判断的那一篇，只登记已经确定的部分。
    pub fn recover_batch(&self, workspace: &Workspace, give_up: bool) -> Result<BatchRecovery> {
        if !self.has_batch() {
            return Ok(BatchRecovery::Nothing);
        }
        let lock = self.lock_moves()?;
        let hold = |reason: String| {
            Ok(BatchRecovery::Hold {
                paths: None,
                reason,
            })
        };
        let path = self.journal_path();
        let source = match fs::read_to_string(&path) {
            Ok(source) => source,
            // 取得锁之前，另一个窗口已经处理完。
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(BatchRecovery::Nothing);
            }
            Err(error) => return hold(format!("无法读取整批清单：{error}")),
        };
        // 最后一行没有换行符，说明写到一半，对应的步骤没有开始。
        let complete = source.rfind('\n').map_or("", |end| &source[..end]);
        let entries: std::result::Result<Vec<Entry>, _> =
            complete.lines().map(serde_json::from_str).collect();
        let sound = match entries {
            _ if complete.is_empty() => {
                // 清单还没有写完，因此没有移动任何笔记。
                self.clear_journal()?;
                return Ok(BatchRecovery::Nothing);
            }
            Ok(entries) if is_sound(workspace, &entries) => entries,
            _ if give_up => {
                self.clear_journal()?;
                return Ok(BatchRecovery::Nothing);
            }
            _ => return hold("整批清单已损坏，或与当前工作区不符".into()),
        };
        if !self.ledger()?.enabled {
            return hold("需要先允许移动笔记，才能核对".into());
        }
        Ok(replay(workspace, sound, give_up, lock))
    }

    /// 归类等本地记录保存之后调用：写下撤销凭据，再清除清单。重复调用没有影响。
    pub fn finish_batch(&self, settled: Settled) -> Result<Ledger> {
        let mut ledger = self.ledger()?;
        let record = &settled.record;
        match &settled.undoes {
            Some(undone) => {
                for batch in ledger
                    .batches
                    .iter_mut()
                    .filter(|batch| batch.id == *undone)
                {
                    batch.moves.retain(|earlier| {
                        !record
                            .moves
                            .iter()
                            .any(|moved| moved.undoes.as_ref() == Some(&earlier.plan_id))
                    });
                    batch
                        .folders
                        .retain(|(path, _)| !settled.removed.contains(path));
                }
                // 正常结束后仍留下的文件夹里有其他内容，不再由 Tenon 处理。
                ledger.batches.retain(|batch| {
                    batch.id != *undone
                        || !batch.moves.is_empty()
                        || !settled.ended && !batch.folders.is_empty()
                });
            }
            None if ledger.batches.iter().any(|batch| batch.includes(record)) => {}
            None if record.moves.is_empty() && record.folders.is_empty() => {}
            None => match ledger.batches.last_mut().filter(|batch| batch.open) {
                Some(batch) => {
                    batch.moves.extend(record.moves.iter().cloned());
                    batch.folders.extend(record.folders.iter().cloned());
                    batch.open = record.open;
                }
                None => ledger.batches.push(record.clone()),
            },
        }
        let extra = ledger.batches.len().saturating_sub(MAX_BATCHES);
        ledger.batches.drain(..extra);
        self.save_ledger(&ledger)?;
        self.clear_journal()?;
        Ok(ledger)
    }

    fn clear_journal(&self) -> Result<()> {
        let path = self.journal_path();
        match fs::remove_file(&path) {
            Err(source) if source.kind() != io::ErrorKind::NotFound => {
                Err(Error::Write { path, source })
            }
            _ => Ok(()),
        }
    }
}

/// 逐步执行。返回提前停下的原因；不能确定结果时返回错误，保留清单。
#[expect(clippy::too_many_arguments)]
fn run(
    workspace: &Workspace,
    confirmed: &Plan,
    steps: &[&Item],
    undoes: Option<&BatchRecord>,
    records: &Records,
    cancelled: &AtomicBool,
    journal: &mut Journal,
    progress: &mut impl FnMut(usize),
) -> Result<Option<String>> {
    for folder in &confirmed.folders {
        match disk::create_folder(workspace, folder) {
            Ok(identity) => journal.append(Entry::Created(folder.clone(), identity))?,
            Err(error) => return Ok(Some(error.to_string())),
        }
    }
    for (done, item) in steps.iter().enumerate() {
        if cancelled.load(Ordering::Relaxed) {
            return Ok(Some("已按你的要求停止".into()));
        }
        let earlier = undoes.and_then(|batch| {
            batch
                .moves
                .iter()
                .find(|record| record.to == item.from && record.from == item.to)
        });
        let decision = match earlier {
            None => records.decisions.get(&item.from).cloned(),
            Some(record) => record.decision.clone(),
        };
        let mut written = false;
        let write = |record: &MoveRecord| {
            journal.append(Entry::Moving(Box::new(record.clone())))?;
            written = true;
            Ok(())
        };
        match transfer(workspace, item, earlier, decision, write) {
            Ok(_) => journal.append(Entry::Moved)?,
            Err(Failure::NotMoved(error)) => {
                if written {
                    journal.append(Entry::NotMoved)?;
                }
                return Ok(Some(format!("{}：{error}", item.from.display())));
            }
            Err(Failure::Unclear(error)) => return Err(error),
        }
        progress(done + 1);
    }
    for (folder, identity) in undoes
        .into_iter()
        .flat_map(|batch| batch.folders.iter().rev())
    {
        if disk::remove_folder(workspace, folder, *identity).unwrap_or(false) {
            journal.append(Entry::Removed(folder.clone()))?;
        }
    }
    Ok(None)
}

fn is_sound(workspace: &Workspace, entries: &[Entry]) -> bool {
    matches!(entries.first(), Some(Entry::Begin { workspace: id, .. }) if *id == workspace_id(workspace))
        && entries[1..].iter().all(|entry| match entry {
            Entry::Begin { .. } => false,
            Entry::Moving(record) => record.is_sound(workspace),
            _ => true,
        })
}

/// 由清单得出结果。只有最后一篇可能没有写下结果，按磁盘现状判断。
fn replay(workspace: &Workspace, entries: Vec<Entry>, give_up: bool, lock: File) -> BatchRecovery {
    let mut entries = entries.into_iter();
    let Some(Entry::Begin {
        id, undoes, steps, ..
    }) = entries.next()
    else {
        return BatchRecovery::Nothing;
    };
    let mut settled = Settled {
        record: BatchRecord {
            id,
            folders: Vec::new(),
            moves: Vec::new(),
            open: true,
        },
        undoes,
        remaining: Vec::new(),
        stopped: Some("上次移动到一半时中断".into()),
        removed: Vec::new(),
        ended: false,
        _lock: lock,
    };
    let mut moving = None;
    for entry in entries {
        match entry {
            Entry::Begin { .. } => {}
            Entry::Created(path, identity) => settled.record.folders.push((path, identity)),
            Entry::Moving(record) => moving = Some(*record),
            Entry::Moved => settled.record.moves.extend(moving.take()),
            Entry::NotMoved => moving = None,
            Entry::Removed(path) => settled.removed.push(path),
            Entry::Ended { stopped } => {
                settled.ended = stopped.is_none();
                settled.record.open = stopped.is_some();
                settled.stopped = stopped;
            }
        }
    }
    if let Some(record) = moving {
        match observe(workspace, &record) {
            Observed::Moved => settled.record.moves.push(record),
            Observed::NotMoved => {}
            Observed::Other(_) if give_up => {}
            Observed::Other(reason) => {
                return BatchRecovery::Hold {
                    paths: Some((record.from, record.to)),
                    reason: reason.into(),
                };
            }
        }
    }
    let done: std::collections::HashSet<&Path> = settled
        .record
        .moves
        .iter()
        .map(|record| record.from.as_path())
        .collect();
    settled.remaining = steps
        .into_iter()
        .filter(|(from, _)| !done.contains(from.as_path()))
        .collect();
    BatchRecovery::Settled(Box::new(settled))
}

#[cfg(test)]
impl Store {
    /// 只保留清单的前 `lines` 行，模拟在那之后中断。
    pub(super) fn cut_journal(&self, lines: usize) {
        let path = self.journal_path();
        let source = fs::read_to_string(&path).unwrap();
        let kept: String = source.split_inclusive('\n').take(lines).collect();
        fs::write(path, kept).unwrap();
    }
}
