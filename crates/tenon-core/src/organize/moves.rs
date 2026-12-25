//! 移动一篇笔记，或撤销移动。边界见 `docs/adr/0008-controlled-moves.md`。
//!
//! 移动之前先写下待核对的记录；登记完成后才清除。中断后只按两个位置的现状判断，不重放。

use std::{
    fs::{self, File},
    path::{Component, Path, PathBuf},
    time::SystemTime,
};

use serde::{Deserialize, Serialize};

use super::{
    BatchRecord, Decision, Records, Store, Survey,
    identity::{FileIdentity, file_identity},
    plan::{Candidate, Item, Problem, Repairs},
    store::digest,
};
use crate::{
    Error, Result,
    anchor::Revision,
    document::read_document,
    inbox::hash,
    workspace::{Workspace, is_markdown},
};

const PENDING: &str = "pending_move.json";
const LEDGER: &str = "moves.json";
const MAX_DONE: usize = 100;
const MISSING: &str = "没有读到移动后的笔记，它可能已被移走、删除或未获允许读取";

/// 一次移动或撤销。路径相对工作区根目录。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoveRecord {
    pub plan_id: String,
    /// 所撤销的移动的 `plan_id`。
    pub(super) undoes: Option<String>,
    workspace: String,
    pub from: PathBuf,
    pub to: PathBuf,
    identity: FileIdentity,
    sha256: String,
    revision: Revision,
    from_directory: FileIdentity,
    to_directory: FileIdentity,
    /// 移动前的归类，撤销时恢复。
    pub(super) decision: Option<Decision>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ledger {
    /// 用户是否允许在这个工作区移动笔记。
    pub enabled: bool,
    /// 可以撤销的移动，最近的在最后。
    pub done: Vec<MoveRecord>,
    /// 可以撤销的整批移动，最近的在最后。
    pub batches: Vec<BatchRecord>,
}

/// 文件已经移动，还没有登记。丢弃时保留待核对的记录。
#[derive(Debug)]
pub struct Completed {
    pub record: MoveRecord,
    _lock: File,
}

/// 上次中断的移动，按两个位置的现状得出的处理方式。
#[derive(Debug)]
pub enum Recovery {
    Nothing,
    /// 文件仍在原处，记录已清除。
    NotMoved,
    /// 文件已在新位置，等待登记。
    Moved(Box<Completed>),
    /// 保留现场，由用户处理。
    Hold {
        paths: Option<(PathBuf, PathBuf)>,
        reason: String,
    },
}

pub(super) fn refuse<T>(message: impl Into<String>) -> Result<T> {
    Err(Error::Move(message.into()))
}

pub(super) fn workspace_id(workspace: &Workspace) -> String {
    workspace.root().to_string_lossy().to_lowercase()
}

impl MoveRecord {
    pub fn is_undo(&self) -> bool {
        self.undoes.is_some()
    }

    /// 记录来自磁盘，使用前重新检查边界。
    pub(super) fn is_sound(&self, workspace: &Workspace) -> bool {
        let inside = |path: &Path| {
            is_markdown(path)
                && path
                    .components()
                    .all(|component| matches!(component, Component::Normal(_)))
                && workspace
                    .ensure_inside(&workspace.root().join(path))
                    .is_ok()
        };
        self.workspace == workspace_id(workspace)
            && self.from.file_name() == self.to.file_name()
            && inside(&self.from)
            && inside(&self.to)
    }

    /// 撤销这次移动的计划，附带不能撤销的原因。只读。
    pub fn undo_item(&self, workspace: &Workspace, survey: &Survey) -> Result<Item> {
        if !self.is_sound(workspace) {
            return refuse("移动记录与当前工作区不符");
        }
        let Some(revision) = survey.revision(&self.to) else {
            return refuse(MISSING);
        };
        let mut item = Item::alone(
            workspace,
            survey,
            &self.to,
            &self.from,
            revision,
            &Repairs::Any,
        );
        item.problems
            .extend(self.changed(workspace).map(|message| Problem {
                place: None,
                message: message.into(),
                already: false,
            }));
        Ok(item)
    }

    /// 作为整批撤销中的一项。
    pub(super) fn undo_candidate(&self, workspace: &Workspace, survey: &Survey) -> Candidate {
        let revision = survey.revision(&self.to);
        let problem = if !self.is_sound(workspace) {
            Some("移动记录与当前工作区不符")
        } else if revision.is_none() {
            Some(MISSING)
        } else {
            self.changed(workspace)
        };
        Candidate {
            from: self.to.clone(),
            to: self.from.clone(),
            revision: revision.unwrap_or(self.revision),
            problems: problem.map(Into::into).into_iter().collect(),
        }
    }

    /// 移动之后，这个位置上的文件有什么改变。
    fn changed(&self, workspace: &Workspace) -> Option<&'static str> {
        let path = workspace.root().join(&self.to);
        if file_identity(&path) != Some(self.identity) {
            Some("这里已经是另一个文件")
        } else {
            match hash(&path) {
                Ok(sha256) if sha256 == self.sha256 => None,
                Ok(_) => Some("移动之后已被编辑"),
                Err(_) => Some("无法读取"),
            }
        }
    }

    /// 移动后再次检查链接；返回现在已经失效的引用。
    pub fn broken_links(&self, workspace: &Workspace, survey: &Survey) -> Vec<Problem> {
        let Some(revision) = survey.revision(&self.to) else {
            return Vec::new();
        };
        Item::alone(
            workspace,
            survey,
            &self.to,
            &self.from,
            revision,
            &Repairs::None,
        )
        .problems
        .into_iter()
        .filter(|problem| problem.already)
        .collect()
    }
}

impl Store {
    pub fn ledger(&self) -> Result<Ledger> {
        self.load(LEDGER)
    }

    /// 允许或禁止在这个工作区移动笔记。
    pub fn allow_moves(&self, enabled: bool) -> Result<Ledger> {
        let _lock = self.lock_moves()?;
        let mut ledger = self.ledger()?;
        ledger.enabled = enabled;
        self.save(LEDGER, &ledger)?;
        Ok(ledger)
    }

    /// 有没有登记的单篇或整批移动。
    pub fn has_pending_move(&self) -> bool {
        fs::symlink_metadata(self.pending_path()).is_ok() || self.has_batch()
    }

    /// 用户自行处理之后丢弃待核对的记录，不改变任何笔记。
    pub fn forget_pending_move(&self) -> Result<()> {
        let _lock = self.lock_moves()?;
        self.clear_pending()
    }

    /// 执行用户确认过的一项。`survey` 是确认之后重新检查的结果；与确认时有任何不同都不移动。
    /// `undoes` 是所撤销的移动。
    pub fn move_note(
        &self,
        workspace: &Workspace,
        confirmed: &Item,
        undoes: Option<&MoveRecord>,
        records: &Records,
        survey: &Survey,
    ) -> Result<Completed> {
        let lock = self.lock_moves()?;
        if !self.ledger()?.enabled {
            return refuse("还没有允许在这个工作区移动笔记");
        }
        if self.has_pending_move() {
            return refuse("有一次移动等待核对，暂时不能移动");
        }
        let current = match undoes {
            None => confirmed.again(workspace, survey),
            Some(record) => record.undo_item(workspace, survey)?,
        };
        if !confirmed.is_movable() || current != *confirmed {
            let reason = current
                .problems
                .first()
                .map_or("文件已改变", |problem| problem.message.as_str());
            return refuse(format!("确认之后情况有变，没有移动：{reason}"));
        }
        let decision = match undoes {
            None => records.decisions.get(&confirmed.from).cloned(),
            Some(record) => record.decision.clone(),
        };
        let write = |record: &MoveRecord| self.save(PENDING, record);
        match transfer(workspace, confirmed, undoes, decision, write) {
            Ok(record) => Ok(Completed {
                record,
                _lock: lock,
            }),
            Err(Failure::NotMoved(error)) => {
                // 清除失败时，下次按现状核对会得到相同的结论。
                let _ = self.clear_pending();
                Err(error)
            }
            Err(Failure::Unclear(error)) => Err(error),
        }
    }

    /// 核对上次中断的移动。没有允许移动时不读取任何笔记。
    pub fn recover_move(&self, workspace: &Workspace) -> Result<Recovery> {
        if fs::symlink_metadata(self.pending_path()).is_err() {
            return Ok(Recovery::Nothing);
        }
        let lock = self.lock_moves()?;
        let hold = |record: Option<&MoveRecord>, reason: String| {
            Ok(Recovery::Hold {
                paths: record.map(|record| (record.from.clone(), record.to.clone())),
                reason,
            })
        };
        let record = match self.load::<Option<MoveRecord>>(PENDING) {
            Ok(Some(record)) => record,
            // 取得锁之前，另一个窗口已经处理完。
            Ok(None) if fs::symlink_metadata(self.pending_path()).is_err() => {
                return Ok(Recovery::Nothing);
            }
            Ok(None) => return hold(None, "移动记录是空的".into()),
            Err(error) => return hold(None, error.to_string()),
        };
        if !self.ledger()?.enabled {
            return hold(Some(&record), "需要先允许移动笔记，才能核对".into());
        }
        if !record.is_sound(workspace) {
            return hold(Some(&record), "记录与当前工作区不符，或经过了链接".into());
        }
        match observe(workspace, &record) {
            Observed::NotMoved => {
                self.clear_pending()?;
                Ok(Recovery::NotMoved)
            }
            Observed::Moved => Ok(Recovery::Moved(Box::new(Completed {
                record,
                _lock: lock,
            }))),
            Observed::Other(reason) => hold(Some(&record), reason.into()),
        }
    }

    /// 归类等本地记录保存之后调用：写下撤销凭据，再清除待核对的记录。重复调用没有影响。
    pub fn finish_move(&self, completed: Completed) -> Result<Ledger> {
        let record = &completed.record;
        let mut ledger = self.ledger()?;
        match &record.undoes {
            Some(undone) => ledger.done.retain(|done| done.plan_id != *undone),
            None if ledger
                .done
                .iter()
                .any(|done| done.plan_id == record.plan_id) => {}
            None => ledger.done.push(record.clone()),
        }
        let extra = ledger.done.len().saturating_sub(MAX_DONE);
        ledger.done.drain(..extra);
        self.save(LEDGER, &ledger)?;
        self.clear_pending()?;
        Ok(ledger)
    }

    pub(super) fn save_ledger(&self, ledger: &Ledger) -> Result<()> {
        self.save(LEDGER, ledger)
    }

    fn pending_path(&self) -> PathBuf {
        self.directory().join(PENDING)
    }

    fn clear_pending(&self) -> Result<()> {
        let path = self.pending_path();
        match fs::remove_file(&path) {
            Err(source) if source.kind() != std::io::ErrorKind::NotFound => {
                Err(Error::Write { path, source })
            }
            _ => Ok(()),
        }
    }

    /// 跨窗口与进程互斥；进程结束时由系统释放。锁文件在整理数据之外，清除数据不影响它。
    pub(super) fn lock_moves(&self) -> Result<File> {
        let path = self.directory().with_extension("lock");
        let open = || {
            fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
            File::options()
                .create(true)
                .truncate(false)
                .write(true)
                .open(&path)
        };
        let file = open().map_err(|source| Error::Write {
            path: path.clone(),
            source,
        })?;
        match file.try_lock() {
            Ok(()) => Ok(file),
            Err(fs::TryLockError::WouldBlock) => refuse("另一个窗口正在移动笔记，请稍后再试"),
            Err(fs::TryLockError::Error(source)) => Err(Error::Write { path, source }),
        }
    }
}

pub(super) enum Failure {
    /// 文件仍在原处。
    NotMoved(Error),
    /// 已写下记录，但不能确定结果。
    Unclear(Error),
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self::NotMoved(error)
    }
}

/// 移动一篇。`write` 在改名之前保存记录，失败就不移动。调用者已经检查过链接并取得锁。
pub(super) fn transfer(
    workspace: &Workspace,
    item: &Item,
    undoes: Option<&MoveRecord>,
    decision: Option<Decision>,
    write: impl FnOnce(&MoveRecord) -> Result<()>,
) -> std::result::Result<MoveRecord, Failure> {
    let refused = |message: &str| Err(Failure::NotMoved(Error::Move(message.into())));
    let opened = disk::Opened::new(workspace, &item.from, &item.to)?;
    let source = workspace.root().join(&item.from);
    // 句柄禁止其他程序修改，此后按路径读到的就是同一份内容。
    if item.identity != Some(opened.identity) || file_identity(&source) != item.identity {
        return refused("原文件已被替换，没有移动");
    }
    let sha256 = hash(&source)?;
    if Revision::of(&read_document(&source)?) != item.revision
        || undoes.is_some_and(|record| record.sha256 != sha256)
    {
        return refused("笔记内容已改变，没有移动");
    }
    let record = MoveRecord {
        plan_id: new_id(&format!("{item:?}")),
        undoes: undoes.map(|record| record.plan_id.clone()),
        workspace: workspace_id(workspace),
        from: item.from.clone(),
        to: item.to.clone(),
        identity: opened.identity,
        sha256,
        revision: item.revision,
        from_directory: opened.from_directory,
        to_directory: opened.to_directory,
        decision,
    };
    write(&record)?;
    opened.rename()?;
    drop(opened);
    match observe(workspace, &record) {
        Observed::Moved => Ok(record),
        Observed::NotMoved | Observed::Other(_) => Err(Failure::Unclear(Error::Move(
            "移动后的核对没有通过，已保留现场，请在“计划”中查看".into(),
        ))),
    }
}

/// 不重复的编号。
pub(super) fn new_id(text: &str) -> String {
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    digest(&format!("{now} {} {text}", std::process::id()), 16)
}

pub(super) enum Observed {
    NotMoved,
    Moved,
    Other(&'static str),
}

/// 只查看两个位置，不改变任何文件。
pub(super) fn observe(workspace: &Workspace, record: &MoveRecord) -> Observed {
    #[derive(PartialEq)]
    enum Place {
        Empty,
        Original,
        Edited,
        Other,
    }
    let look = |path: &Path, directory: FileIdentity| {
        let path = workspace.root().join(path);
        if workspace.ensure_inside(&path).is_err()
            || path.parent().and_then(file_identity) != Some(directory)
        {
            return Place::Other;
        }
        match fs::symlink_metadata(&path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Place::Empty,
            Ok(_) if file_identity(&path) == Some(record.identity) => match hash(&path) {
                Ok(sha256) if sha256 == record.sha256 => Place::Original,
                Ok(_) => Place::Edited,
                Err(_) => Place::Other,
            },
            _ => Place::Other,
        }
    };
    match (
        look(&record.from, record.from_directory),
        look(&record.to, record.to_directory),
    ) {
        (Place::Original, Place::Empty) => Observed::NotMoved,
        (Place::Empty, Place::Original) => Observed::Moved,
        (Place::Empty, Place::Empty) => Observed::Other("两个位置都没有这篇笔记"),
        (Place::Edited, _) | (_, Place::Edited) => Observed::Other("笔记的内容已改变"),
        (Place::Original, _) | (_, Place::Original) => Observed::Other("两个位置都有文件"),
        _ => Observed::Other("文件或文件夹已被替换，或无法读取"),
    }
}

/// 工作区不在本机 NTFS 磁盘上时，说明不能移动的原因。
pub fn unsupported(workspace: &Workspace) -> Option<String> {
    disk::check_volume(workspace.root())
        .err()
        .map(|error| error.to_string())
}

#[cfg(all(test, windows))]
pub(super) fn open_for_test(workspace: &Workspace, from: &Path, to: &Path) -> Result<disk::Opened> {
    disk::Opened::new(workspace, from, to)
}

#[cfg(windows)]
pub(super) mod disk {
    use std::{
        fs::{File, OpenOptions},
        io,
        os::windows::{ffi::OsStrExt as _, fs::OpenOptionsExt as _, io::AsRawHandle as _},
        path::Path,
        ptr,
    };

    use windows_sys::Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS, ERROR_SHARING_VIOLATION},
        Storage::FileSystem::{
            DELETE, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_TAG_INFO, FILE_DISPOSITION_INFO,
            FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_READ,
            FILE_INFO_BY_HANDLE_CLASS, FILE_NAME_NORMALIZED, FILE_REMOTE_PROTOCOL_INFO,
            FILE_RENAME_INFO, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_STANDARD_INFO,
            FileAttributeTagInfo, FileDispositionInfo, FileRemoteProtocolInfo, FileRenameInfo,
            FileStandardInfo, GetFileInformationByHandleEx, GetFinalPathNameByHandleW,
            GetVolumeInformationByHandleW, SetFileInformationByHandle,
        },
    };

    use super::super::identity::{FileIdentity, handle_identity};
    use super::refuse;
    use crate::{Error, Result, workspace::Workspace};

    /// 移动所用的句柄。存在期间，源文件不能被修改或替换，相关文件夹不能被重命名或删除。
    pub struct Opened {
        source: File,
        _directories: [Vec<File>; 2],
        /// 由目标文件夹的句柄得到的完整路径，加上文件名。
        target: Vec<u16>,
        pub identity: FileIdentity,
        pub from_directory: FileIdentity,
        pub to_directory: FileIdentity,
    }

    impl Opened {
        pub fn new(workspace: &Workspace, from: &Path, to: &Path) -> Result<Self> {
            let root = workspace.root();
            check_volume(root)?;
            let source_directories = directories(root, from.parent())?;
            let target = directories(root, to.parent())?;
            let path = root.join(from);
            let source = OpenOptions::new()
                .access_mode(FILE_GENERIC_READ | DELETE)
                .share_mode(FILE_SHARE_READ)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                .open(&path)
                .map_err(|error| match error.raw_os_error().map(|code| code as u32) {
                    Some(ERROR_SHARING_VIOLATION) => {
                        Error::Move("笔记正被其他程序使用，没有移动".into())
                    }
                    _ => Error::Read {
                        path: path.clone(),
                        source: error,
                    },
                })?;
            let read_error = |source| Error::Read {
                path: path.clone(),
                source,
            };
            if is_link(&source).map_err(read_error)? {
                return refuse("笔记是链接或云端占位文件，没有移动");
            }
            let standard: FILE_STANDARD_INFO =
                query(&source, FileStandardInfo).map_err(read_error)?;
            if standard.Directory || standard.NumberOfLinks != 1 {
                return refuse("笔记有多个硬链接，没有移动");
            }
            let identity = |file: Option<&File>| {
                file.and_then(handle_identity)
                    .map_or_else(|| refuse("无法核对文件身份，没有移动"), Ok)
            };
            let Some(directory) = target.last() else {
                return refuse("没有目标文件夹，没有移动");
            };
            let mut path = final_path(directory)?;
            path.push(u16::from(b'\\'));
            path.extend(to.file_name().unwrap_or_default().encode_wide());
            let opened = Self {
                identity: identity(Some(&source))?,
                from_directory: identity(source_directories.last())?,
                to_directory: identity(target.last())?,
                source,
                _directories: [source_directories, target],
                target: path,
            };
            if opened.identity.volume != opened.to_directory.volume {
                return refuse("目标文件夹在另一个磁盘上，没有移动");
            }
            Ok(opened)
        }

        /// 由系统保证不覆盖。目标文件夹已由句柄固定，这里的路径仍指向核验过的那一个。
        pub fn rename(&self) -> Result<()> {
            let header = std::mem::offset_of!(FILE_RENAME_INFO, FileName);
            // 系统按以零结尾的字符串读取文件名，因此多留一个字符。
            let bytes = (header + (self.target.len() + 1) * 2).max(size_of::<FILE_RENAME_INFO>());
            // `u64` 保证结构所需的对齐；内容为零，因此 `ReplaceIfExists` 是 FALSE。
            let mut buffer = vec![0_u64; bytes.div_ceil(8)];
            let info: *mut FILE_RENAME_INFO = buffer.as_mut_ptr().cast();
            // SAFETY: 缓冲区对齐且足以容纳结构与文件名；句柄在调用期间有效。
            let renamed = unsafe {
                (*info).FileNameLength = (self.target.len() * 2) as u32;
                ptr::copy_nonoverlapping(
                    self.target.as_ptr(),
                    (&raw mut (*info).FileName).cast(),
                    self.target.len(),
                );
                SetFileInformationByHandle(
                    self.source.as_raw_handle(),
                    FileRenameInfo,
                    info.cast(),
                    bytes as u32,
                )
            };
            if renamed != 0 {
                return Ok(());
            }
            let error = io::Error::last_os_error();
            match error.raw_os_error().map(|code| code as u32) {
                Some(ERROR_ALREADY_EXISTS | ERROR_FILE_EXISTS) => {
                    refuse("目标已存在，原文件未移动")
                }
                _ => refuse(format!("系统拒绝移动，原文件未移动：{error}")),
            }
        }
    }

    /// 新建一个文件夹，已有同名的文件或文件夹时失败。返回它的身份。
    pub fn create_folder(workspace: &Workspace, relative: &Path) -> Result<FileIdentity> {
        let path = workspace.root().join(relative);
        let _parents = directories(workspace.root(), relative.parent())?;
        std::fs::create_dir(&path).map_err(|source| Error::Write {
            path: path.clone(),
            source,
        })?;
        match handle_identity(&directory(&path)?) {
            Some(identity) => Ok(identity),
            None => refuse("无法核对新建的文件夹"),
        }
    }

    /// 删除本批新建的文件夹。身份不同或不是空的时返回 `false`，不删除其中的内容。
    pub fn remove_folder(
        workspace: &Workspace,
        relative: &Path,
        identity: FileIdentity,
    ) -> Result<bool> {
        let path = workspace.root().join(relative);
        let _parents = directories(workspace.root(), relative.parent())?;
        let folder = OpenOptions::new()
            .access_mode(FILE_GENERIC_READ | DELETE)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
            .open(&path);
        let Ok(folder) = folder else {
            return Ok(false);
        };
        if is_link(&folder).unwrap_or(true) || handle_identity(&folder) != Some(identity) {
            return Ok(false);
        }
        let info = FILE_DISPOSITION_INFO { DeleteFile: true };
        // SAFETY: 句柄有效；指针与长度描述同一个有效结构。文件夹不是空的时，系统拒绝删除。
        let removed = unsafe {
            SetFileInformationByHandle(
                folder.as_raw_handle(),
                FileDispositionInfo,
                (&raw const info).cast(),
                size_of::<FILE_DISPOSITION_INFO>() as u32,
            )
        };
        Ok(removed != 0)
    }

    /// 打开 `root` 到 `relative` 的每一级文件夹；任何一级是链接时拒绝。
    fn directories(root: &Path, relative: Option<&Path>) -> Result<Vec<File>> {
        let mut path = root.to_owned();
        let mut opened = vec![directory(&path)?];
        for component in relative.unwrap_or(Path::new("")).components() {
            path.push(component);
            opened.push(directory(&path)?);
        }
        Ok(opened)
    }

    fn directory(path: &Path) -> Result<File> {
        let read_error = |source| Error::Read {
            path: path.to_owned(),
            source,
        };
        // 请求列出内容而不只是属性，共享限制才会生效。
        let file = OpenOptions::new()
            .access_mode(FILE_GENERIC_READ)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
            .open(path)
            .map_err(read_error)?;
        if is_link(&file).map_err(read_error)? {
            return refuse(format!("{} 是链接，没有移动", path.display()));
        }
        if !file.metadata().map_err(read_error)?.is_dir() {
            return Err(Error::NotADirectory(path.to_owned()));
        }
        Ok(file)
    }

    pub fn check_volume(root: &Path) -> Result<()> {
        let directory = directory(root)?;
        if query::<FILE_REMOTE_PROTOCOL_INFO>(&directory, FileRemoteProtocolInfo).is_ok() {
            return refuse("工作区在网络位置上，只能移动本机磁盘中的笔记");
        }
        let mut name = [0_u16; 32];
        // SAFETY: 句柄有效；不需要的输出为空指针，名称缓冲区与长度一致。
        let found = unsafe {
            GetVolumeInformationByHandleW(
                directory.as_raw_handle(),
                ptr::null_mut(),
                0,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                name.as_mut_ptr(),
                name.len() as u32,
            )
        };
        let length = name.iter().position(|unit| *unit == 0).unwrap_or(0);
        if found == 0 || String::from_utf16_lossy(&name[..length]) != "NTFS" {
            return refuse("工作区不在 NTFS 磁盘上，不能移动笔记");
        }
        Ok(())
    }

    fn final_path(directory: &File) -> Result<Vec<u16>> {
        let mut path = vec![0_u16; 32 * 1024];
        // SAFETY: 句柄有效；缓冲区与长度一致。
        let length = unsafe {
            GetFinalPathNameByHandleW(
                directory.as_raw_handle(),
                path.as_mut_ptr(),
                path.len() as u32,
                FILE_NAME_NORMALIZED,
            )
        } as usize;
        if length == 0 || length >= path.len() {
            return refuse("无法确定目标文件夹的位置，没有移动");
        }
        path.truncate(length);
        Ok(path)
    }

    fn is_link(file: &File) -> io::Result<bool> {
        let info: FILE_ATTRIBUTE_TAG_INFO = query(file, FileAttributeTagInfo)?;
        Ok(info.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0)
    }

    /// `T` 必须是 `class` 对应的固定大小的结构。
    fn query<T: Default>(file: &File, class: FILE_INFO_BY_HANDLE_CLASS) -> io::Result<T> {
        let mut info = T::default();
        // SAFETY: 句柄有效；指针与长度描述同一个有效结构。
        let found = unsafe {
            GetFileInformationByHandleEx(
                file.as_raw_handle(),
                class,
                (&raw mut info).cast(),
                size_of::<T>() as u32,
            )
        };
        if found == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(info)
    }
}

#[cfg(not(windows))]
pub(super) mod disk {
    use std::path::Path;

    use super::super::identity::FileIdentity;
    use super::refuse;
    use crate::{Result, workspace::Workspace};

    pub struct Opened {
        pub identity: FileIdentity,
        pub from_directory: FileIdentity,
        pub to_directory: FileIdentity,
    }

    impl Opened {
        pub fn new(_: &Workspace, _: &Path, _: &Path) -> Result<Self> {
            refuse("只支持在 Windows 上移动笔记")
        }

        pub fn rename(&self) -> Result<()> {
            refuse("只支持在 Windows 上移动笔记")
        }
    }

    pub fn create_folder(_: &Workspace, _: &Path) -> Result<FileIdentity> {
        refuse("只支持在 Windows 上移动笔记")
    }

    pub fn remove_folder(_: &Workspace, _: &Path, _: FileIdentity) -> Result<bool> {
        refuse("只支持在 Windows 上移动笔记")
    }

    pub fn check_volume(_: &Path) -> Result<()> {
        refuse("只支持在 Windows 上移动笔记")
    }
}
