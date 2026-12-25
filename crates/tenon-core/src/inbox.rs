//! 用户选定的收件箱。边界见 `docs/adr/0006-inbox-writes.md`。

use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::SystemTime,
};

use sha2::{Digest as _, Sha256};
use tempfile::NamedTempFile;

use crate::{Error, Result, capture::Source};

const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const MAX_CONFLICTS: usize = 1000;
/// 浏览器下载的文件带有的来源标记，Windows 据此提示风险。
#[cfg(windows)]
const ZONE_STREAM: &str = ":Zone.Identifier";

/// 收件箱及其每一级父目录都必须是普通文件夹，不能是符号链接或目录联接。只读取，不写入。
pub fn check(directory: &Path) -> Result<()> {
    if !directory.is_absolute() {
        return Err(Error::NotADirectory(directory.to_owned()));
    }
    for ancestor in directory.ancestors() {
        let metadata = fs::symlink_metadata(ancestor).map_err(|source| Error::Read {
            path: ancestor.to_owned(),
            source,
        })?;
        if metadata.file_type().is_symlink() {
            return Err(Error::LinkedInbox(ancestor.to_owned()));
        }
        if !metadata.is_dir() {
            return Err(Error::NotADirectory(ancestor.to_owned()));
        }
    }
    Ok(())
}

/// 已写入收件箱、但还没有正式名称的内容。丢弃时删除临时文件。
#[derive(Debug)]
pub struct Staged {
    file: NamedTempFile,
    directory: PathBuf,
    pub sha256: String,
}

impl Staged {
    /// 复制到收件箱的临时文件，落盘后重新读取并核对。`cancelled` 变为真时停止。
    /// `id` 决定临时文件的名称，中断后可以据此清理。
    pub fn write(
        directory: &Path,
        id: &str,
        source: &Source,
        cancelled: &AtomicBool,
    ) -> Result<Self> {
        check(directory)?;
        let mut file = tempfile::Builder::new()
            .prefix(&temporary_name(id))
            .rand_bytes(0)
            .tempfile_in(directory)
            .map_err(|source| write_error(directory, source))?;
        let sha256 = match source {
            Source::File(path) => copy_file(path, &mut file, cancelled)?,
            Source::Bytes(bytes) => copy(&mut bytes.as_slice(), &mut file, cancelled)
                .map_err(|error| error.at(directory, directory))?,
            Source::Url(url) => copy(
                &mut format!(
                    "<{url}>
"
                )
                .as_bytes(),
                &mut file,
                cancelled,
            )
            .map_err(|error| error.at(directory, directory))?,
        };
        file.as_file()
            .sync_all()
            .map_err(|source| write_error(directory, source))?;
        if hash(file.path())? != sha256 {
            return Err(Error::Capture("写入的内容与来源不一致，没有保存".into()));
        }
        Ok(Self {
            file,
            directory: directory.to_owned(),
            sha256,
        })
    }

    #[cfg(test)]
    pub(crate) fn leak(self) -> PathBuf {
        self.file.keep().unwrap().1
    }

    /// 改为正式名称。同名时依次尝试“名称 (2)”，由操作系统保证不覆盖。
    /// 每次改名之前调用 `planned`，供崩溃后判断是否已经保存。
    pub fn commit(
        self,
        name: &str,
        mut planned: impl FnMut(&Path, &str) -> Result<()>,
    ) -> Result<PathBuf> {
        let mut file = self.file;
        for number in 1..=MAX_CONFLICTS {
            let target = self.directory.join(numbered(name, number));
            if fs::symlink_metadata(&target).is_ok() {
                continue;
            }
            planned(&target, &self.sha256)?;
            check(&self.directory)?;
            file = match file.persist_noclobber(&target) {
                Ok(_) => return Ok(target),
                Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => error.file,
                Err(error) => return Err(write_error(&target, error.error)),
            };
        }
        Err(Error::Capture(format!("“{name}”的同名文件过多，没有保存")))
    }
}

/// 文件树不显示以点开头的文件。
fn temporary_name(id: &str) -> String {
    format!(".tenon-{id}.tmp")
}

/// 删除 `id` 上次中断时留下的临时文件。
pub fn discard(directory: &Path, id: &str) -> Result<()> {
    let path = directory.join(temporary_name(id));
    match fs::remove_file(&path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(write_error(&path, error)),
        _ => Ok(()),
    }
}

/// 在收件箱中新建一个文件夹，同名时换用其他名称，不合并到已有的文件夹。
pub fn create_folder(inbox: &Path, name: &str) -> Result<PathBuf> {
    check(inbox)?;
    for number in 1..=MAX_CONFLICTS {
        let target = inbox.join(numbered(name, number));
        match fs::create_dir(&target) {
            Ok(()) => return Ok(target),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(source) => return Err(write_error(&target, source)),
        }
    }
    Err(Error::Capture(format!(
        "“{name}”的同名文件夹过多，没有保存"
    )))
}

pub fn hash(path: &Path) -> Result<String> {
    let read = || -> io::Result<String> {
        let mut hasher = Sha256::new();
        let mut file = File::open(path)?;
        let mut buffer = vec![0; 256 * 1024];
        loop {
            match file.read(&mut buffer)? {
                0 => return Ok(hex(hasher)),
                count => hasher.update(&buffer[..count]),
            }
        }
    };
    read().map_err(|source| Error::Read {
        path: path.to_owned(),
        source,
    })
}
enum CopyError {
    Read(io::Error),
    Write(io::Error),
    TooLarge,
    Cancelled,
}

impl CopyError {
    fn at(self, source: &Path, directory: &Path) -> Error {
        match self {
            Self::Read(error) => Error::Read {
                path: source.to_owned(),
                source: error,
            },
            Self::Write(error) => write_error(directory, error),
            Self::TooLarge => Error::Capture(format!("{} 超过 2 GiB，没有保存", source.display())),
            Self::Cancelled => Error::Capture("已取消，没有保存".into()),
        }
    }
}

fn copy_file(path: &Path, target: &mut NamedTempFile, cancelled: &AtomicBool) -> Result<String> {
    let read_error = |source| Error::Read {
        path: path.to_owned(),
        source,
    };
    let state = || -> io::Result<(u64, SystemTime)> {
        let metadata = fs::symlink_metadata(path)?;
        if !metadata.is_file() {
            return Err(io::Error::other("不是普通文件"));
        }
        Ok((metadata.len(), metadata.modified()?))
    };
    let before = state().map_err(read_error)?;
    let mut source = File::open(path).map_err(read_error)?;
    let directory = target.path().to_owned();
    let sha256 =
        copy(&mut source, target, cancelled).map_err(|error| error.at(path, &directory))?;
    if state().map_err(read_error)? != before {
        return Err(Error::Capture(format!(
            "{} 在复制过程中发生变化，没有保存",
            path.display()
        )));
    }
    copy_zone(path, target.path()).map_err(|source| write_error(&directory, source))?;
    Ok(sha256)
}

fn copy(
    source: &mut dyn Read,
    target: &mut NamedTempFile,
    cancelled: &AtomicBool,
) -> std::result::Result<String, CopyError> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 256 * 1024];
    let mut total = 0;
    loop {
        if cancelled.load(Ordering::Relaxed) {
            return Err(CopyError::Cancelled);
        }
        let count = match source.read(&mut buffer) {
            Ok(0) => return Ok(hex(hasher)),
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(CopyError::Read(error)),
        };
        total += count as u64;
        if total > MAX_FILE_BYTES {
            return Err(CopyError::TooLarge);
        }
        hasher.update(&buffer[..count]);
        target
            .write_all(&buffer[..count])
            .map_err(CopyError::Write)?;
    }
}

/// 来源标记不是正文；丢掉它会让 Windows 不再提示下载文件的风险。
#[cfg(windows)]
fn copy_zone(source: &Path, target: &Path) -> io::Result<()> {
    let stream = |path: &Path| {
        let mut path = path.as_os_str().to_owned();
        path.push(ZONE_STREAM);
        PathBuf::from(path)
    };
    // 不支持数据流的磁盘上没有标记可以复制。
    let Ok(zone) = File::open(stream(source)) else {
        return Ok(());
    };
    let mut content = Vec::new();
    zone.take(64 * 1024).read_to_end(&mut content)?;
    fs::write(stream(target), content)
}

#[cfg(not(windows))]
fn copy_zone(_: &Path, _: &Path) -> io::Result<()> {
    Ok(())
}

fn numbered(name: &str, number: usize) -> String {
    if number == 1 {
        return name.to_owned();
    }
    match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => format!("{stem} ({number}).{extension}"),
        _ => format!("{name} ({number})"),
    }
}

fn hex(hasher: Sha256) -> String {
    let digest = hasher.finalize();
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn write_error(path: &Path, source: io::Error) -> Error {
    Error::Write {
        path: path.to_owned(),
        source,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_plain_directories() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let inbox = root.join("收件箱");
        assert!(matches!(check(&inbox), Err(Error::Read { .. })));
        fs::create_dir(&inbox).unwrap();
        check(&inbox).unwrap();
        fs::write(root.join("file"), "").unwrap();
        assert!(matches!(
            check(&root.join("file")),
            Err(Error::NotADirectory(_))
        ));
        assert!(check(Path::new("收件箱")).is_err());
        assert_eq!(fs::read_dir(&inbox).unwrap().count(), 0);
    }

    #[cfg(windows)]
    #[test]
    fn rejects_a_junction_at_any_level() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        fs::create_dir_all(root.join("real").join("inbox")).unwrap();
        let link = root.join("link");
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J", "link", "real"])
            .current_dir(directory.path())
            .output()
            .unwrap();
        assert!(status.status.success());
        assert!(matches!(check(&link), Err(Error::LinkedInbox(_))));
        assert!(matches!(
            check(&link.join("inbox")),
            Err(Error::LinkedInbox(_))
        ));
    }

    fn stage(inbox: &Path, source: Source) -> Result<Staged> {
        Staged::write(inbox, "0", &source, &AtomicBool::new(false))
    }

    fn entries(directory: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn copies_without_touching_the_source_or_existing_files() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let (inbox, source) = (root.join("收件箱"), root.join("笔记.md"));
        fs::create_dir(&inbox).unwrap();
        fs::write(&source, "新内容").unwrap();
        fs::write(inbox.join("笔记.md"), "已有").unwrap();
        #[cfg(windows)]
        fs::write(root.join("笔记.md:Zone.Identifier"), "[ZoneTransfer]").unwrap();
        let before = (hash(&source).unwrap(), fs::metadata(&source).unwrap());

        let mut planned = Vec::new();
        let saved = stage(&inbox, Source::File(source.clone()))
            .unwrap()
            .commit("笔记.md", |target, _| {
                planned.push(target.to_owned());
                // 另一个程序抢先占用了计划的名称。
                if planned.len() == 1 {
                    fs::write(target, "抢先").unwrap();
                }
                Ok(())
            })
            .unwrap();
        assert_eq!(saved, inbox.join("笔记 (3).md"));
        assert_eq!(planned.len(), 2);
        assert_eq!(hash(&saved).unwrap(), before.0);
        assert_eq!(fs::read_to_string(inbox.join("笔记.md")).unwrap(), "已有");
        assert_eq!(
            fs::read_to_string(inbox.join("笔记 (2).md")).unwrap(),
            "抢先"
        );
        let after = fs::metadata(&source).unwrap();
        assert_eq!(hash(&source).unwrap(), before.0);
        assert_eq!(after.modified().unwrap(), before.1.modified().unwrap());
        #[cfg(windows)]
        assert!(File::open(inbox.join("笔记 (3).md:Zone.Identifier")).is_ok());
        assert_eq!(entries(&inbox).len(), 3);
    }

    #[test]
    fn failures_leave_nothing_behind() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let inbox = root.join("收件箱");
        let bytes = || Source::Bytes(b"text".into());
        assert!(stage(&inbox, bytes()).is_err());
        assert!(!inbox.exists());
        fs::create_dir(&inbox).unwrap();
        assert!(stage(&inbox, Source::File(root.join("missing"))).is_err());
        assert!(stage(&inbox, Source::File(root.clone())).is_err());
        assert!(Staged::write(&inbox, "0", &bytes(), &AtomicBool::new(true)).is_err());
        let refused = stage(&inbox, bytes())
            .unwrap()
            .commit("a.md", |_, _| Err(Error::Capture("记录失败".into())));
        assert!(refused.is_err());
        assert_eq!(entries(&inbox), [""; 0]);
    }

    #[test]
    fn folders_never_merge() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let first = create_folder(&root, "资料").unwrap();
        let second = create_folder(&root, "资料").unwrap();
        assert_eq!((first, second), (root.join("资料"), root.join("资料 (2)")));
    }
}
