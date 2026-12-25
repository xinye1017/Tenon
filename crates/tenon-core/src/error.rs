use std::{io, path::PathBuf};

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("无法读取 {}：{source}", path.display())]
    Read { path: PathBuf, source: io::Error },
    #[error("无法写入 {}：{source}", path.display())]
    Write { path: PathBuf, source: io::Error },
    #[error("{} 不是文件夹", .0.display())]
    NotADirectory(PathBuf),
    #[error("{} 是符号链接或目录联接，不能作为收件箱", .0.display())]
    LinkedInbox(PathBuf),
    #[error("{0}")]
    Capture(String),
    #[error("{0}")]
    Move(String),
    #[error("{} 不在当前工作区内", .0.display())]
    OutsideWorkspace(PathBuf),
    #[error("{} 不是 UTF-8 文本，Tenon 没有转换或修改它", .0.display())]
    UnsupportedEncoding(PathBuf),
    #[error("{} 超过 {limit_mib} MiB，未打开", path.display())]
    TooLarge { path: PathBuf, limit_mib: u64 },
    #[error("无法监听 {}：{message}", path.display())]
    Watch { path: PathBuf, message: String },
    #[error("设置文件 {} 无效：{message}", path.display())]
    InvalidSettings { path: PathBuf, message: String },
    #[error("整理数据 {} 无法读取：{message}。Tenon 没有覆盖它", path.display())]
    InvalidRecords { path: PathBuf, message: String },
    #[error("主题 {} 无效：{message}", path.display())]
    InvalidTheme { path: PathBuf, message: String },
}
