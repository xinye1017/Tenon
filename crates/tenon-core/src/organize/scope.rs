use std::{
    io,
    path::{Component, Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::workspace::Workspace;

/// 用户选择的整理范围。路径都相对工作区根目录。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    /// 每次修改递增；依赖旧范围的建议随之失效。
    pub revision: u64,
    pub sources: Vec<Source>,
    pub targets: Vec<Target>,
    pub excluded: Vec<PathBuf>,
}

/// 来源是一个文件夹，或单独选择的一篇笔记。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub path: PathBuf,
    /// 包含子文件夹。
    pub recursive: bool,
}

/// 目标文件夹。规则与模型只能使用 `id`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub id: String,
    pub path: PathBuf,
    pub name: String,
    /// 用户要求新建的文件夹；移动笔记时才建立。
    #[serde(default)]
    pub new: bool,
}

impl Scope {
    pub fn is_ready(&self) -> bool {
        !self.sources.is_empty() && !self.targets.is_empty()
    }

    pub fn target(&self, id: &str) -> Option<&Target> {
        self.targets.iter().find(|target| target.id == id)
    }

    pub fn set_source(&mut self, path: &Path, recursive: bool) {
        match self.sources.iter_mut().find(|source| source.path == path) {
            Some(source) => source.recursive = recursive,
            None => self.sources.push(Source {
                path: path.to_owned(),
                recursive,
            }),
        }
        self.revision += 1;
    }

    pub fn remove_source(&mut self, path: &Path) {
        self.sources.retain(|source| source.path != path);
        self.revision += 1;
    }

    /// 增加目标并分配 ID；同一文件夹再次加入时沿用原来的 ID。
    pub fn add_target(&mut self, path: &Path) -> String {
        if let Some(target) = self.targets.iter().find(|target| target.path == path) {
            return target.id.clone();
        }
        // ID 由路径得出，移除后重新加入仍指向同一个文件夹。
        let id = format!("t{}", super::store::digest(&relative_text(path), 4));
        self.targets.push(Target {
            id: id.clone(),
            path: path.to_owned(),
            name: path.file_name().map_or_else(
                || path.display().to_string(),
                |name| name.to_string_lossy().into_owned(),
            ),
            new: false,
        });
        self.revision += 1;
        id
    }

    /// 把用户填写的位置作为目标，不存在的文件夹在移动时新建。这里不写入工作区。
    pub fn add_new_target(&mut self, workspace: &Workspace, text: &str) -> Result<(), String> {
        let names: Vec<_> = text.trim().split(['/', '\\']).map(str::trim).collect();
        if names.contains(&"") {
            return Err("请填写工作区内的文件夹，例如“算法/动态规划”".into());
        }
        let path: PathBuf = names.into_iter().collect();
        if missing_folders(workspace, &path)?.is_empty() {
            return Err("这个文件夹已经存在，请在列表中选择".into());
        }
        let text = relative_text(&path).to_lowercase();
        if let Some(same) = self
            .targets
            .iter()
            .find(|target| relative_text(&target.path).to_lowercase() == text)
        {
            return Err(format!("“{}”已在目标中", relative_text(&same.path)));
        }
        let id = self.add_target(&path);
        for target in &mut self.targets {
            target.new |= target.id == id;
        }
        Ok(())
    }

    pub fn remove_target(&mut self, id: &str) {
        self.targets.retain(|target| target.id != id);
        self.revision += 1;
    }

    /// 排除或重新包含来源中的一个文件夹。
    pub fn set_excluded(&mut self, path: &Path, excluded: bool) {
        self.excluded.retain(|closed| closed != path);
        if excluded {
            self.excluded.push(path.to_owned());
        }
        self.revision += 1;
    }

    /// 是否可以读取这篇笔记。目标文件夹不作为来源，避免反复整理。
    pub fn allows(&self, note: &Path) -> bool {
        is_plain(note)
            && self.sources.iter().any(|source| source.covers(note))
            && !self.is_closed(note)
    }

    /// 是否需要进入这个文件夹寻找笔记。
    pub(super) fn enters(&self, directory: &Path) -> bool {
        is_plain(directory)
            && !self.is_closed(directory)
            && self.sources.iter().any(|source| {
                source.path == directory || source.recursive && directory.starts_with(&source.path)
            })
    }

    /// 路径本身是来源，或包含某个来源。
    pub(super) fn holds_source(&self, path: &Path) -> bool {
        self.sources
            .iter()
            .any(|source| source.path.starts_with(path))
    }

    /// 从某个来源逐级列出时能否到达这篇笔记或文件夹。
    pub(super) fn reaches(&self, workspace: &Workspace, path: &Path) -> io::Result<bool> {
        for source in self.sources.iter().filter(|source| source.covers(path)) {
            let relative = path.strip_prefix(&source.path).unwrap_or(path);
            if workspace.lists(&workspace.root().join(&source.path), relative)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn is_closed(&self, path: &Path) -> bool {
        self.excluded.iter().any(|closed| path.starts_with(closed))
            || self
                .targets
                .iter()
                .any(|target| path.starts_with(&target.path))
    }
}

impl Source {
    fn covers(&self, note: &Path) -> bool {
        note == self.path
            || note.parent() == Some(&self.path)
            || self.recursive && note.starts_with(&self.path)
    }
}

/// `path` 中还不存在的各级文件夹，上级在前。名称不可用、经过链接或只有大小写不同时说明原因。
pub(super) fn missing_folders(workspace: &Workspace, path: &Path) -> Result<Vec<PathBuf>, String> {
    if !is_plain(path) || path.as_os_str().is_empty() {
        return Err("请填写工作区内的文件夹，例如“算法/动态规划”".into());
    }
    let mut missing = Vec::new();
    let mut parent = PathBuf::new();
    for component in path.components() {
        let name = component.as_os_str().to_string_lossy();
        let current = parent.join(component);
        if missing.is_empty() {
            let entries = std::fs::read_dir(workspace.root().join(&parent))
                .map_err(|error| format!("无法读取 {}：{error}", parent.display()))?;
            let lower = name.to_lowercase();
            let same = entries
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .find(|entry| entry.to_lowercase() == lower);
            match same {
                Some(same) if same != name => {
                    return Err(format!("已有只是大小写不同的“{same}”"));
                }
                Some(_) => {
                    let absolute = workspace.root().join(&current);
                    if workspace.ensure_inside(&absolute).is_err() || !absolute.is_dir() {
                        return Err(format!("“{name}”是链接或文件，不能作为文件夹"));
                    }
                }
                None => missing.push(current.clone()),
            }
        } else {
            missing.push(current.clone());
        }
        if !missing.is_empty() && !workspace.accepts_folder(&name) {
            return Err(format!("“{name}”不能用作文件夹名称"));
        }
        parent = current;
    }
    Ok(missing)
}

/// 只含普通名称的相对路径。
fn is_plain(path: &Path) -> bool {
    path.components()
        .all(|component| matches!(component, Component::Normal(_)))
}

/// 与平台无关的相对路径写法。
pub fn relative_text(path: &Path) -> String {
    path.components()
        .map(|component| component.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}
