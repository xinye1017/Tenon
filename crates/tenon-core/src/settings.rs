use std::{
    collections::BTreeMap,
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{Error, Result, theme::DEFAULT_THEME};

const MAX_RECENT: usize = 8;

/// 保存在应用数据目录中的设置，不写入用户工作区。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub recent_workspaces: Vec<PathBuf>,
    pub excluded_names: Vec<String>,
    pub theme: String,
    pub tree_visible: bool,
    pub tree_width: f32,
    pub assistant_visible: bool,
    pub assistant_width: f32,
    /// 把 `tenon-ui` 围栏显示为可操作的演示，否则显示为代码块。
    pub interactive_blocks: bool,
    /// 所选 AI 提供方；空值表示第一个。
    pub provider: String,
    /// 按提供方 id 手动指定的可执行文件。
    pub executables: BTreeMap<String, PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            recent_workspaces: Vec::new(),
            excluded_names: vec!["node_modules".into()],
            theme: DEFAULT_THEME.into(),
            tree_visible: true,
            tree_width: 260.,
            assistant_visible: true,
            assistant_width: 340.,
            interactive_blocks: true,
            provider: String::new(),
            executables: BTreeMap::new(),
        }
    }
}

impl Settings {
    pub fn load(directory: &Path) -> Result<Self> {
        let path = settings_path(directory);
        let source = match fs::read_to_string(&path) {
            Ok(source) => source,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(source) => return Err(Error::Read { path, source }),
        };
        toml::from_str(&source).map_err(|error| Error::InvalidSettings {
            path,
            message: error.to_string(),
        })
    }

    pub fn save(&self, directory: &Path) -> Result<()> {
        let path = settings_path(directory);
        let source = toml::to_string_pretty(self).map_err(|error| Error::InvalidSettings {
            path: path.clone(),
            message: error.to_string(),
        })?;
        write_atomically(&path, source.as_bytes())
    }

    pub fn add_recent(&mut self, workspace: &Path) {
        self.recent_workspaces.retain(|recent| recent != workspace);
        self.recent_workspaces.insert(0, workspace.to_owned());
        self.recent_workspaces.truncate(MAX_RECENT);
    }
}

/// `TENON_DATA_DIR` 优先，否则为 `%APPDATA%\Tenon`。
pub fn data_directory() -> PathBuf {
    if let Some(directory) = env::var_os("TENON_DATA_DIR") {
        return directory.into();
    }
    let base = if cfg!(windows) {
        env::var_os("APPDATA").map(PathBuf::from)
    } else {
        env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| Some(env::home_dir()?.join(".config")))
    };
    base.unwrap_or_else(env::temp_dir).join("Tenon")
}

/// 先写入同目录的临时文件再替换，中途失败不会留下半个文件。
pub fn write_atomically(path: &Path, contents: &[u8]) -> Result<()> {
    let directory = path.parent().unwrap_or(Path::new("."));
    let write = || -> io::Result<()> {
        fs::create_dir_all(directory)?;
        let mut file = tempfile::NamedTempFile::new_in(directory)?;
        file.write_all(contents)?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    };
    write().map_err(|source| Error::Write {
        path: path.to_owned(),
        source,
    })
}

fn settings_path(directory: &Path) -> PathBuf {
    directory.join("settings.toml")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_defaults_missing_fields() {
        let directory = tempfile::tempdir().unwrap();
        assert_eq!(
            Settings::load(directory.path()).unwrap(),
            Settings::default()
        );
        let mut settings = Settings::default();
        settings.add_recent(Path::new("C:\\笔记 库"));
        settings
            .executables
            .insert("codex".into(), "C:\\codex.cmd".into());
        settings.save(directory.path()).unwrap();
        assert_eq!(Settings::load(directory.path()).unwrap(), settings);

        fs::write(settings_path(directory.path()), "tree_width = 300.0").unwrap();
        let settings = Settings::load(directory.path()).unwrap();
        assert_eq!(settings.tree_width, 300.);
        assert!(settings.tree_visible);
    }

    #[test]
    fn reports_invalid_files() {
        let directory = tempfile::tempdir().unwrap();
        fs::write(settings_path(directory.path()), "tree_width = \"宽\"").unwrap();
        assert!(matches!(
            Settings::load(directory.path()),
            Err(Error::InvalidSettings { .. })
        ));
    }

    #[test]
    fn recent_workspaces_are_unique_and_bounded() {
        let mut settings = Settings::default();
        for index in 0..20 {
            settings.add_recent(Path::new(&index.to_string()));
        }
        settings.add_recent(Path::new("15"));
        assert_eq!(settings.recent_workspaces.len(), MAX_RECENT);
        assert_eq!(settings.recent_workspaces[0], Path::new("15"));
        assert_eq!(settings.recent_workspaces[1], Path::new("19"));
    }
}
