//! 编辑事务只接受明确选择的 Markdown。文件身份和原始字节共同构成保存前提。
use std::{
    fs,
    io::{self, Write},
    path::{Component, Path, PathBuf},
};

use crate::{
    anchor::Revision,
    inbox,
    organize::identity::{FileIdentity, file_identity},
    workspace::is_markdown,
};

const LIMIT: u64 = 16 * 1024 * 1024;
const CONFLICT: &str = "磁盘文件已改变。草稿已保留，请重新打开或另存为。";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    path: PathBuf,
    original: Option<(FileIdentity, Revision)>,
}

fn check(path: &Path) -> Result<(), String> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("文件名无效")?;
    if !path.is_absolute()
        || !is_markdown(path)
        || name.contains(':')
        || path.components().any(|c| c == Component::ParentDir)
    {
        return Err("请选择普通 Markdown 文件".into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        for ancestor in path.ancestors() {
            if fs::symlink_metadata(ancestor)
                .is_ok_and(|m| m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0)
            {
                return Err("拒绝通过链接或重解析点编辑".into());
            }
        }
    }
    inbox::check(path.parent().ok_or("缺少父目录")?).map_err(|e| e.to_string())
}

fn read(path: &Path) -> Result<String, String> {
    check(path)?;
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.is_symlink() || meta.len() > LIMIT {
        return Err("仅支持不超过 16 MiB 的普通文件".into());
    }
    fs::read_to_string(path).map_err(|e| e.to_string())
}

impl Target {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn open(path: PathBuf) -> Result<(Self, String), String> {
        let raw = read(&path)?;
        let id = file_identity(&path).ok_or("无法核对文件身份")?;
        let text = raw.strip_prefix('\u{feff}').unwrap_or(&raw).to_owned();
        Ok((
            Self {
                path,
                original: Some((id, Revision::of(&raw))),
            },
            text,
        ))
    }

    pub fn new_file(path: PathBuf) -> Result<Self, String> {
        check(&path)?;
        if path.try_exists().map_err(|e| e.to_string())? {
            return Err("同名文件已存在，请换一个名称".into());
        }
        Ok(Self {
            path,
            original: None,
        })
    }

    /// Agent 不能指定授权目录之外的目标。既有文件也必须从此处取得快照。
    pub fn in_folder(root: &Path, relative: &Path) -> Result<(Self, String), String> {
        if relative
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
            || relative.to_string_lossy().contains(':')
        {
            return Err("只能指定授权目录内的相对路径".into());
        }
        if relative.components().any(|c| {
            let part = c.as_os_str().to_string_lossy();
            let device = part
                .split('.')
                .next()
                .unwrap_or_default()
                .trim()
                .to_ascii_uppercase();
            part.ends_with([' ', '.'])
                || matches!(
                    device.as_str(),
                    "CON" | "AUX" | "PRN" | "NUL" | "CONIN$" | "CONOUT$"
                )
                || (device.starts_with("COM") || device.starts_with("LPT"))
                    && device.chars().count() == 4
        }) {
            return Err("目标包含不安全的路径组件".into());
        }
        let path = root.join(relative);
        check(&path)?;
        if path.try_exists().map_err(|e| e.to_string())? {
            #[cfg(windows)]
            {
                use std::os::windows::io::AsRawHandle;
                use windows_sys::Win32::Storage::FileSystem::{
                    BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
                };
                let file = fs::File::open(&path).map_err(|e| e.to_string())?;
                let mut info = BY_HANDLE_FILE_INFORMATION::default();
                // SAFETY: 文件在调用期间保持打开，info 是可写的固定大小输出。
                if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0
                    || info.nNumberOfLinks != 1
                {
                    return Err("无法确认目标是单一普通文件".into());
                }
            }
            Self::open(path)
        } else {
            Ok((Self::new_file(path)?, String::new()))
        }
    }

    fn backup(&self, data: &Path, after: Revision) -> PathBuf {
        let key = String::from(Revision::of(&self.path.to_string_lossy().to_lowercase()));
        data.join("document-history")
            .join(key)
            .join(format!("{}.md", String::from(after)))
    }

    pub fn previous(&self, data: &Path) -> Result<String, String> {
        let (_, revision) = self.original.ok_or("尚无保存版本")?;
        crate::document::read_document(&self.backup(data, revision))
            .map_err(|_| "没有可恢复的上一个版本".into())
    }

    /// 同目录暂存，先同步内容和旧版副本。新建绝不覆盖，替换前再次检查外部变化。
    pub fn save(&self, text: &str, data: &Path) -> Result<Self, String> {
        check(&self.path)?;
        if fs::symlink_metadata(&self.path).is_ok_and(|m| m.permissions().readonly()) {
            return Err("目标为只读文件".into());
        }
        let old = if let Some((id, revision)) = self.original {
            let raw = read(&self.path).map_err(|_| CONFLICT)?;
            if file_identity(&self.path) != Some(id) || Revision::of(&raw) != revision {
                return Err(CONFLICT.into());
            }
            Some(raw)
        } else {
            None
        };
        let mut next = text.to_owned();
        if let Some(raw) = &old {
            if raw.contains("\r\n") && !raw.replace("\r\n", "").contains('\n') {
                next = next.replace("\r\n", "\n").replace('\n', "\r\n");
            }
            if raw.starts_with('\u{feff}') {
                next.insert(0, '\u{feff}');
            }
            if raw == &next {
                return Ok(self.clone());
            }
        }
        if next.len() as u64 > LIMIT {
            return Err("保存内容超过 16 MiB".into());
        }
        let io_err = |err: io::Error| err.to_string();
        let mut temp = tempfile::NamedTempFile::new_in(self.path.parent().ok_or("缺少目录")?)
            .map_err(io_err)?;
        temp.write_all(next.as_bytes()).map_err(io_err)?;
        temp.as_file().sync_all().map_err(io_err)?;
        let revision = Revision::of(&next);
        let id = file_identity(temp.path()).ok_or("无法核对暂存文件身份")?;
        if let Some(raw) = old {
            crate::settings::write_atomically(&self.backup(data, revision), raw.as_bytes())
                .map_err(|e| e.to_string())?;
            if Self::open(self.path.clone()).map_err(|_| CONFLICT)?.0 != *self {
                return Err(CONFLICT.into());
            }
            temp.persist(&self.path).map_err(|e| e.to_string())?;
        } else {
            check(&self.path)?;
            temp.persist_noclobber(&self.path)
                .map_err(|e| e.to_string())?;
        }
        Ok(Self {
            path: self.path.clone(),
            original: Some((id, revision)),
        })
    }
}

/// 只允许编辑已有的字符串和数字，版本与类型由协议控制。
pub fn properties(code: &str) -> Result<Vec<(String, String)>, String> {
    use serde_json::Value;
    fn collect(value: &Value, path: String, out: &mut Vec<(String, String)>) {
        match value {
            Value::Array(list) => {
                for (i, child) in list.iter().enumerate() {
                    collect(child, format!("{path}/{i}"), out);
                }
            }
            Value::Object(fields) => {
                for (key, child) in fields {
                    if path.is_empty() && matches!(key.as_str(), "type" | "version") {
                        continue;
                    }
                    let key = key.replace('~', "~0").replace('/', "~1");
                    collect(child, format!("{path}/{key}"), out);
                }
            }
            Value::String(text) if !text.contains(['\r', '\n']) => out.push((path, text.clone())),
            Value::Number(n) => out.push((path, n.to_string())),
            _ => {}
        }
    }
    crate::interactive::parse(code).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    collect(
        &serde_json::from_str(code).map_err(|e| e.to_string())?,
        String::new(),
        &mut out,
    );
    out.sort_by_key(|(name, _)| name != "/title");
    Ok(out)
}

/// 只重写选中的标准围栏。嵌套引用或列表前缀不自动重排。
pub fn edit_property(
    source: &str,
    cursor: usize,
    field: &str,
    text: &str,
) -> Result<String, String> {
    let block = crate::interactive::fences(source)
        .into_iter()
        .find(|b| b.range.start <= cursor && cursor <= b.range.end)
        .ok_or("请先把光标放进要修改的组件")?;
    let raw = &source[block.range.clone()];
    if !crate::interactive::is_closed(raw)
        || !raw.contains(&block.code)
        || !source[..block.range.start]
            .rsplit('\n')
            .next()
            .unwrap_or_default()
            .is_empty()
    {
        return Err("嵌套或未闭合的围栏请直接编辑源码".into());
    }
    crate::interactive::parse(&block.code).map_err(|e| e.to_string())?;
    let mut value: serde_json::Value =
        serde_json::from_str(&block.code).map_err(|e| e.to_string())?;
    if matches!(field, "/type" | "/version") {
        return Err("不能更改组件协议".into());
    }
    let slot = value.pointer_mut(field).ok_or("属性不存在")?;
    *slot = match slot {
        serde_json::Value::Number(_) => {
            serde_json::Value::Number(text.trim().parse().map_err(|_| "需要有效数字")?)
        }
        serde_json::Value::String(_) => text.to_owned().into(),
        _ => return Err("只能修改文本与数字".into()),
    };
    let code = serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?;
    let replacement = crate::interactive::wrap(&code).ok_or("请检查属性值与组件格式")?;
    let mut result = source.to_owned();
    result.replace_range(block.range, replacement.trim_end());
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saves_without_clobbering_and_restores_previous_content() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let path = dir.path().join("note.md");
        let first = Target::new_file(path.clone()).unwrap();
        let saved = first.save("A", &data).unwrap();
        assert!(first.save("X", &data).is_err());
        let changed = saved.save("B", &data).unwrap();
        assert_eq!(changed.previous(&data).unwrap(), "A");
        fs::write(&path, "external").unwrap();
        assert!(changed.save("C", &data).is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), "external");
        for name in ["../outside.md", "x.exe", "a:stream.md"] {
            assert!(Target::in_folder(dir.path(), Path::new(name)).is_err());
        }
    }
}
