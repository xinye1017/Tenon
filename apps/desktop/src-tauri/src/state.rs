use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, atomic::AtomicBool},
    time::{SystemTime, UNIX_EPOCH},
};

use notify::RecommendedWatcher;
use serde::Serialize;
use tenon_ai::{
    AgentProvider, Session,
    conversation::{Conversation, Transcript},
};
use tenon_core::{
    editor,
    file_tree::FileTree,
    finder,
    jobs::{self, Job},
    organize::{
        InboxSuggestion, Index, Judgments, Plan, Policy, Records, Scope, Store as OrganizeStore,
        Survey, SuspectedRename, moves::Ledger,
    },
    settings::{self, Settings},
    theme::{DEFAULT_THEME, SYSTEM_THEME, Theme, ThemeStore},
    watcher::WorkspaceWatcher,
    workspace::Workspace,
};

#[derive(Clone)]
pub struct SharedState(pub Arc<Mutex<AppState>>);

impl SharedState {
    pub fn new(startup_path: Option<PathBuf>) -> Self {
        let data_dir = settings::data_directory();
        let settings = Settings::load(&data_dir).unwrap_or_default();
        let theme_store = ThemeStore::new(&data_dir);
        let initial_id = if settings.theme == SYSTEM_THEME {
            DEFAULT_THEME.to_owned()
        } else {
            settings.theme.clone()
        };
        let (current_theme_id, current_theme, theme_error) = match theme_store.load(&initial_id) {
            Ok(theme) => (initial_id, theme, None),
            Err(err) => (
                DEFAULT_THEME.to_owned(),
                theme_store
                    .load(DEFAULT_THEME)
                    .unwrap_or_else(|_| Theme::default()),
                Some(err.to_string()),
            ),
        };
        let capture_store = jobs::Store::open(&data_dir).ok().map(Arc::new);
        let capture_jobs = capture_store
            .as_ref()
            .and_then(|s| s.load().ok())
            .map(|(j, _)| j)
            .unwrap_or_default();

        Self(Arc::new(Mutex::new(AppState {
            data_dir,
            settings,
            workspace: None,
            file_tree: None,
            watcher: None,
            theme_store,
            _theme_watcher: None,
            theme_error,
            current_theme_id,
            current_theme,
            allowed_images: HashMap::new(),
            open_targets: HashMap::new(),
            finder_cache: Vec::new(),
            capture_store,
            capture_jobs,
            capture_cancels: HashMap::new(),
            capture_suggestions: HashMap::new(),
            active_captures: 0,
            organize: OrganizeRuntime::default(),
            ai: AiRuntime::default(),
            startup_path,
        })))
    }
}

pub struct AppState {
    pub data_dir: PathBuf,
    pub settings: Settings,
    pub workspace: Option<Workspace>,
    pub file_tree: Option<FileTree>,
    pub watcher: Option<WorkspaceWatcher>,
    pub theme_store: ThemeStore,
    pub _theme_watcher: Option<RecommendedWatcher>,
    pub theme_error: Option<String>,
    pub current_theme_id: String,
    pub current_theme: Theme,
    /// 仅保存已打开文档经 `tenon-core` 校验通过的本地图片路径，防止前端越界读文件。
    pub allowed_images: HashMap<String, PathBuf>,
    /// 已打开用于编辑的文件快照（包含 FileIdentity 与 Revision）。
    pub open_targets: HashMap<PathBuf, editor::Target>,
    pub finder_cache: Vec<finder::File>,
    pub capture_store: Option<Arc<jobs::Store>>,
    pub capture_jobs: Vec<Job>,
    pub capture_cancels: HashMap<String, Arc<AtomicBool>>,
    pub capture_suggestions: HashMap<String, InboxSuggestion>,
    pub active_captures: usize,
    pub organize: OrganizeRuntime,
    pub ai: AiRuntime,
    pub startup_path: Option<PathBuf>,
}

#[derive(Default)]
pub struct OrganizeRuntime {
    pub store: Option<OrganizeStore>,
    pub scope: Scope,
    pub records: Records,
    pub policy: Policy,
    pub index: Index,
    pub judgments: Judgments,
    pub suspected_renames: Vec<SuspectedRename>,
    pub skipped: Vec<tenon_core::organize::Skipped>,
    pub survey: Option<Survey>,
    pub plan: Option<Plan>,
    pub ledger: Ledger,
    pub last_error: Option<String>,
    pub batch_cancel: Arc<AtomicBool>,
    pub batch_running: bool,
    pub batch_progress: Option<BatchProgress>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BatchProgress {
    pub done: usize,
    pub total: usize,
    pub current: Option<String>,
    pub stopped: Option<String>,
    pub is_undo: bool,
}

#[derive(Default)]
pub struct AiRuntime {
    pub provider_id: String,
    pub provider_name: String,
    pub session: Option<Arc<Session>>,
    pub conversation: Option<Conversation>,
    pub transcript: Option<Transcript>,
    pub history_id: Option<String>,
    pub history_read_only: bool,
    pub workspace_access: bool,
    pub active_model: Option<String>,
    pub status_label: Option<String>,
}

impl AppState {
    pub fn providers(&self) -> Vec<Arc<dyn AgentProvider>> {
        tenon_ai::providers::all(&self.settings.executables)
    }

    pub fn save_settings(&self) -> Result<(), String> {
        self.settings
            .save(&self.data_dir)
            .map_err(|e| e.to_string())
    }

    pub fn resolve_theme_id(&self, prefers_dark: bool) -> String {
        if self.settings.theme == SYSTEM_THEME {
            if prefers_dark {
                "dark".to_owned()
            } else {
                "light".to_owned()
            }
        } else {
            self.settings.theme.clone()
        }
    }

    pub fn reload_theme(&mut self, id: &str) -> Result<Theme, String> {
        match self.theme_store.load(id) {
            Ok(theme) => {
                self.current_theme_id = id.to_owned();
                self.current_theme = theme.clone();
                self.theme_error = None;
                Ok(theme)
            }
            Err(err) => {
                let message = err.to_string();
                self.theme_error = Some(message.clone());
                Err(message)
            }
        }
    }

    pub fn touch_recent_workspace(&mut self, root: &Path) {
        self.settings.add_recent(root);
        let _ = self.save_settings();
    }
}

pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

pub fn path_str(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}
