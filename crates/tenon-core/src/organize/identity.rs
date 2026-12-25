//! 文件在磁盘上的身份，用于核验重命名事件；与路径和内容无关。

use std::path::Path;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FileIdentity {
    pub(super) volume: u64,
    file: [u8; 16],
}

#[cfg(windows)]
pub fn file_identity(path: &Path) -> Option<FileIdentity> {
    use std::{fs::OpenOptions, os::windows::fs::OpenOptionsExt as _};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    };

    // 只查询属性，不请求读取内容，也不跟随链接。
    let file = OpenOptions::new()
        .access_mode(0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)
        .ok()?;
    handle_identity(&file)
}

#[cfg(windows)]
pub(super) fn handle_identity(file: &std::fs::File) -> Option<FileIdentity> {
    use std::os::windows::io::AsRawHandle as _;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ID_INFO, FileIdInfo, GetFileInformationByHandleEx,
    };

    let mut info = FILE_ID_INFO::default();
    // SAFETY: 句柄在调用期间有效；指针与长度描述同一个有效结构。
    let found = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileIdInfo,
            (&raw mut info).cast(),
            size_of::<FILE_ID_INFO>() as u32,
        )
    };
    (found != 0).then_some(FileIdentity {
        volume: info.VolumeSerialNumber,
        file: info.FileId.Identifier,
    })
}

#[cfg(unix)]
pub fn file_identity(path: &Path) -> Option<FileIdentity> {
    use std::os::unix::fs::MetadataExt as _;

    let metadata = std::fs::symlink_metadata(path).ok()?;
    let mut file = [0; 16];
    file[..8].copy_from_slice(&metadata.ino().to_le_bytes());
    Some(FileIdentity {
        volume: metadata.dev(),
        file,
    })
}
