use std::{
    collections::BTreeMap,
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{Error, Result, theme::DEFAULT_THEME};

const MAX_RECENT: usize = 6;
const MAX_RECENT_FILES: usize = 5;

/// 主页中可以隐藏与排序的部分。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HomeModule {
    Captures,
    Workspaces,
    Files,
}

impl HomeModule {
    pub const ALL: [Self; 3] = [Self::Captures, Self::Workspaces, Self::Files];

    pub fn name(self) -> &'static str {
        match self {
            Self::Captures => "收藏",
            Self::Workspaces => "最近工作区",
            Self::Files => "最近阅读",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentFile {
    pub workspace: PathBuf,
    /// 相对工作区的路径。
    pub path: PathBuf,
    /// 打开时间，Unix 秒。
    pub opened: u64,
}

impl RecentFile {
    pub fn absolute(&self) -> PathBuf {
        self.workspace.join(&self.path)
    }
}

/// 保存在应用数据目录中的设置，不写入用户工作区。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub recent_workspaces: Vec<PathBuf>,
    /// 用户选定的收件箱；没有选定时不写入任何位置。
    pub inbox: Option<PathBuf>,
    /// 按显示顺序排列，不含隐藏的部分。
    pub home_note: Option<PathBuf>,
    pub home_modules: Vec<HomeModule>,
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
    pub recent_files: Vec<RecentFile>,
    /// 关闭窗口后留在托盘。
    pub background: bool,
    /// 用全局快捷键打开收藏小窗。
    pub hotkey: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            recent_workspaces: Vec::new(),
            inbox: None,
            home_note: None,
            home_modules: HomeModule::ALL.into(),
            excluded_names: vec!["node_modules".into()],
            theme: DEFAULT_THEME.into(),
            tree_visible: true,
            tree_width: 260.,
            assistant_visible: true,
            assistant_width: 340.,
            interactive_blocks: true,
            provider: String::new(),
            executables: BTreeMap::new(),
            recent_files: Vec::new(),
            background: false,
            hotkey: false,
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

    pub fn add_recent_file(&mut self, file: RecentFile) {
        self.recent_files
            .retain(|recent| recent.absolute() != file.absolute());
        self.recent_files.insert(0, file);
        self.recent_files.truncate(MAX_RECENT_FILES);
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
        settings.inbox = Some("C:\\收件箱".into());
        settings.home_modules.reverse();
        for index in 0..7 {
            settings.add_recent_file(RecentFile {
                workspace: "C:\\笔记 库".into(),
                path: format!("{}.md", index % 6).into(),
                opened: index,
            });
        }
        assert_eq!(settings.recent_files.len(), MAX_RECENT_FILES);
        assert_eq!(settings.recent_files[0].opened, 6);
        assert!(settings.recent_files.iter().all(|file| file.opened != 0));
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
