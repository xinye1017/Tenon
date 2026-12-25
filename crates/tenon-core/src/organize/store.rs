use std::{
    fs, io,
    path::{Path, PathBuf},
};

use serde::{Serialize, de::DeserializeOwned};
use sha2::{Digest as _, Sha256};

use super::{Index, Policy, Records, Scope};
use crate::{Error, Result, settings::write_atomically, workspace::Workspace};

const VERSION: u64 = 1;

/// 一个工作区的整理数据，位于应用数据目录。
#[derive(Debug, Clone)]
pub struct Store {
    directory: PathBuf,
}

#[derive(serde::Deserialize, Serialize)]
struct Versioned<T> {
    version: u64,
    data: T,
}

impl Store {
    pub fn new(data_directory: &Path, workspace: &Workspace) -> Self {
        // Windows 路径不区分大小写。
        let root = workspace.root().to_string_lossy().to_lowercase();
        Self {
            directory: data_directory.join("organize").join(digest(&root, 16)),
        }
    }

    pub fn directory(&self) -> &Path {
        &self.directory
    }

    pub fn scope(&self) -> Result<Scope> {
        self.load("scope.json")
    }

    pub fn save_scope(&self, scope: &Scope) -> Result<()> {
        self.save("scope.json", scope)
    }

    pub fn records(&self) -> Result<Records> {
        self.load("records.json")
    }

    pub fn save_records(&self, records: &Records) -> Result<()> {
        self.save("records.json", records)
    }

    pub fn policy(&self) -> Result<Policy> {
        let policy: Policy = self.load("policy.json")?;
        policy
            .rules
            .current()
            .check()
            .map_err(|message| Error::InvalidRecords {
                path: self.directory.join("policy.json"),
                message,
            })?;
        Ok(policy)
    }

    pub fn save_policy(&self, policy: &Policy) -> Result<()> {
        self.save("policy.json", policy)
    }

    /// 索引可以重建，损坏时当作不存在。
    pub fn index(&self) -> Index {
        self.load("index.json").unwrap_or_default()
    }

    pub fn save_index(&self, index: &Index) -> Result<()> {
        self.save("index.json", index)
    }

    /// 决定、集合、规则与范围，不含索引。
    pub fn export(&self) -> Result<String> {
        let data = serde_json::json!({
            "version": VERSION,
            "scope": self.scope()?,
            "records": self.records()?,
            "policy": self.policy()?,
        });
        Ok(format!("{data:#}\n"))
    }

    /// 清除本工作区的全部整理数据，不影响笔记。有待核对的移动时拒绝。
    pub fn clear(&self) -> Result<()> {
        let _lock = self.lock_moves()?;
        if self.has_pending_move() {
            return Err(Error::Move("有一次移动等待核对，请先在“计划”中处理".into()));
        }
        match fs::remove_dir_all(&self.directory) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(Error::Write {
                path: self.directory.clone(),
                source: error,
            }),
            _ => Ok(()),
        }
    }

    pub(super) fn load<T: DeserializeOwned + Default>(&self, name: &str) -> Result<T> {
        let path = self.directory.join(name);
        let source = match fs::read_to_string(&path) {
            Ok(source) => source,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(T::default()),
            Err(source) => return Err(Error::Read { path, source }),
        };
        match serde_json::from_str::<Versioned<T>>(&source) {
            Ok(stored) if stored.version == VERSION => Ok(stored.data),
            Ok(stored) => Err(Error::InvalidRecords {
                path,
                message: format!("不支持版本 {}", stored.version),
            }),
            Err(error) => Err(Error::InvalidRecords {
                path,
                message: error.to_string(),
            }),
        }
    }

    pub(super) fn save(&self, name: &str, data: &impl Serialize) -> Result<()> {
        let path = self.directory.join(name);
        let source = serde_json::to_vec_pretty(&Versioned {
            version: VERSION,
            data,
        })
        .map_err(|error| Error::InvalidRecords {
            path: path.clone(),
            message: error.to_string(),
        })?;
        write_atomically(&path, &source)
    }
}

/// 摘要的前 `bytes` 个字节，十六进制。
pub(super) fn digest(text: &str, bytes: usize) -> String {
    Sha256::digest(text)
        .iter()
        .take(bytes)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
