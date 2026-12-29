use std::{
    fs,
    path::{Path, PathBuf},
    thread,
};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_opener::OpenerExt;
use tenon_core::{
    file_tree::FileTree,
    finder,
    settings::{HomeModule, RecentFile, Settings},
    theme::{SYSTEM_THEME, Theme, ThemeEntry},
    watcher::WorkspaceWatcher,
    workspace::{EntryKind, Workspace},
};

use crate::state::{SharedState, now_unix, path_str};

#[derive(Debug, Clone, Serialize)]
pub struct BootstrapDto {
    pub version: String,
    pub settings: Settings,
    pub theme_id: String,
    pub theme: Theme,
    pub theme_error: Option<String>,
    pub themes: Vec<ThemeEntry>,
    pub workspace: Option<WorkspaceDto>,
    pub startup_path: Option<String>,
    pub data_dir: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct WorkspaceDto {
    pub root: String,
    pub name: String,
    pub rows: Vec<TreeRowDto>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TreeRowDto {
    pub path: String,
    pub relative: String,
    pub name: String,
    pub kind: &'static str,
    pub depth: usize,
    pub expanded: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct QuickOpenResultDto {
    pub path: String,
    pub relative: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct FsChangedEvent {
    pub paths: Vec<String>,
    pub entries: Vec<String>,
    pub renames: Vec<(String, String)>,
    pub rescan: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct RecentStatusDto {
    pub missing: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SettingsPatch {
    pub home_modules: Option<Vec<HomeModule>>,
    #[serde(default, deserialize_with = "home_note_patch")]
    pub home_note: Option<Option<String>>,
    pub excluded_names: Option<Vec<String>>,
    pub theme: Option<String>,
    pub tree_visible: Option<bool>,
    pub tree_width: Option<f32>,
    pub assistant_visible: Option<bool>,
    pub assistant_width: Option<f32>,
    pub interactive_blocks: Option<bool>,
    pub provider: Option<String>,
    pub background: Option<bool>,
    pub hotkey: Option<bool>,
}

// An omitted key keeps the pin. An explicit JSON null removes it.
fn home_note_patch<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(d).map(Some)
}

pub fn kind_name(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::Directory => "directory",
        EntryKind::Markdown => "markdown",
        EntryKind::File => "file",
        EntryKind::Link => "link",
    }
}

pub fn tree_rows_dto(root: &Path, tree: &FileTree) -> Vec<TreeRowDto> {
    tree.rows()
        .iter()
        .map(|row| {
            let relative = row
                .entry
                .path
                .strip_prefix(root)
                .unwrap_or(&row.entry.path)
                .to_string_lossy()
                .replace('\\', "/");
            TreeRowDto {
                path: path_str(&row.entry.path),
                relative,
                name: row.entry.name.clone(),
                kind: kind_name(row.entry.kind),
                depth: row.depth,
                expanded: row.expanded,
            }
        })
        .collect()
}

#[tauri::command]
pub fn get_bootstrap(
    state: State<'_, SharedState>,
    prefers_dark: Option<bool>,
) -> Result<BootstrapDto, String> {
    let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
    if let Some(dark) = prefers_dark
        && guard.settings.theme == SYSTEM_THEME
    {
        let resolved = guard.resolve_theme_id(dark);
        let _ = guard.reload_theme(&resolved);
    }
    let workspace = guard
        .workspace
        .as_ref()
        .zip(guard.file_tree.as_ref())
        .map(|(ws, tree)| WorkspaceDto {
            root: path_str(ws.root()),
            name: ws.name(),
            rows: tree_rows_dto(ws.root(), tree),
        });
    Ok(BootstrapDto {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        settings: guard.settings.clone(),
        theme_id: guard.current_theme_id.clone(),
        theme: guard.current_theme.clone(),
        theme_error: guard.theme_error.clone(),
        themes: guard.theme_store.list(),
        workspace,
        startup_path: guard.startup_path.as_deref().map(path_str),
        data_dir: path_str(&guard.data_dir),
    })
}

#[tauri::command]
pub fn open_workspace(
    app: AppHandle,
    state: State<'_, SharedState>,
    path: String,
) -> Result<WorkspaceDto, String> {
    let target = PathBuf::from(&path);
    let excluded = {
        let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        guard.settings.excluded_names.clone()
    };
    let workspace = Workspace::open(&target, excluded).map_err(|e| e.to_string())?;
    let root = workspace.root().to_owned();
    let entries = workspace.list(&root).map_err(|e| e.to_string())?;
    let mut tree = FileTree::new(root.clone());
    tree.set_listing(&root, entries);

    let watcher_pair = WorkspaceWatcher::start(&root).ok();
    let dto = WorkspaceDto {
        root: path_str(&root),
        name: workspace.name(),
        rows: tree_rows_dto(&root, &tree),
    };

    {
        let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        guard.allowed_images.clear();
        guard.finder_cache.clear();
        guard.fulltext_index = None;
        guard.workspace = Some(workspace);
        guard.file_tree = Some(tree);
        guard.watcher = None;
        guard.touch_recent_workspace(&root);
    }

    if let Some((watcher, rx)) = watcher_pair {
        if let Ok(mut guard) = state.0.lock() {
            guard.watcher = Some(watcher);
        }
        let shared = state.inner().clone();
        let app_clone = app.clone();
        thread::spawn(move || {
            while let Ok(changes) = rx.recv_blocking() {
                let mut touched_dirs = Vec::new();
                let mut rescan_all = changes.rescan;
                if let Ok(guard) = shared.0.lock()
                    && let Some(ws) = &guard.workspace
                {
                    if rescan_all {
                        touched_dirs.push(ws.root().to_owned());
                    } else {
                        for p in &changes.entries {
                            if let Some(parent) = p.parent() {
                                touched_dirs.push(parent.to_owned());
                            }
                        }
                        for (from, to) in &changes.renames {
                            if let Some(parent) = from.parent() {
                                touched_dirs.push(parent.to_owned());
                            }
                            if let Some(parent) = to.parent() {
                                touched_dirs.push(parent.to_owned());
                            }
                        }
                    }
                    let _ = &mut rescan_all;
                }
                touched_dirs.sort();
                touched_dirs.dedup();
                if !touched_dirs.is_empty()
                    && let Ok(mut guard) = shared.0.lock()
                    && let Some(ws) = guard.workspace.clone()
                    && let Some(tree) = guard.file_tree.as_mut()
                {
                    for dir in touched_dirs {
                        if let Ok(entries) = ws.list(&dir) {
                            tree.set_listing(&dir, entries);
                        }
                    }
                    for (from, to) in &changes.renames {
                        let moved = tree.rename_directory(from, to);
                        for dir in moved {
                            if let Ok(entries) = ws.list(&dir) {
                                tree.set_listing(&dir, entries);
                            }
                        }
                    }
                }
                let payload = FsChangedEvent {
                    paths: changes.paths.iter().map(|p| path_str(p)).collect(),
                    entries: changes.entries.iter().map(|p| path_str(p)).collect(),
                    renames: changes
                        .renames
                        .iter()
                        .map(|(a, b)| (path_str(a), path_str(b)))
                        .collect(),
                    rescan: changes.rescan,
                };
                let _ = app_clone.emit("tenon:fs-changed", payload);
            }
        });
    }

    Ok(dto)
}

#[tauri::command]
pub fn close_workspace(state: State<'_, SharedState>) -> Result<(), String> {
    let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
    guard.watcher = None;
    guard.workspace = None;
    guard.file_tree = None;
    guard.allowed_images.clear();
    guard.finder_cache.clear();
    guard.fulltext_index = None;
    Ok(())
}

#[tauri::command]
pub fn list_tree(state: State<'_, SharedState>) -> Result<Vec<TreeRowDto>, String> {
    let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
    let (Some(ws), Some(tree)) = (&guard.workspace, &guard.file_tree) else {
        return Ok(Vec::new());
    };
    Ok(tree_rows_dto(ws.root(), tree))
}

#[tauri::command]
pub fn expand_directory(
    state: State<'_, SharedState>,
    path: String,
) -> Result<Vec<TreeRowDto>, String> {
    let dir = PathBuf::from(&path);
    let (ws, needs_load) = {
        let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        let ws = guard.workspace.clone().ok_or("尚未打开工作区")?;
        ws.ensure_inside(&dir).map_err(|e| e.to_string())?;
        let needs_load = guard
            .file_tree
            .as_mut()
            .ok_or("文件树未初始化")?
            .expand(&dir);
        (ws, needs_load)
    };
    let entries = if needs_load {
        Some(ws.list(&dir).map_err(|e| e.to_string())?)
    } else {
        None
    };
    let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
    let tree = guard.file_tree.as_mut().ok_or("文件树未初始化")?;
    if let Some(entries) = entries {
        tree.set_listing(&dir, entries);
    }
    Ok(tree_rows_dto(ws.root(), tree))
}

#[tauri::command]
pub fn collapse_directory(
    state: State<'_, SharedState>,
    path: String,
) -> Result<Vec<TreeRowDto>, String> {
    let dir = PathBuf::from(&path);
    let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
    let root = guard
        .workspace
        .as_ref()
        .ok_or("尚未打开工作区")?
        .root()
        .to_owned();
    let tree = guard.file_tree.as_mut().ok_or("文件树未初始化")?;
    tree.collapse(&dir);
    Ok(tree_rows_dto(&root, tree))
}

#[tauri::command]
pub fn record_recent_file(
    state: State<'_, SharedState>,
    workspace: String,
    path: String,
) -> Result<Settings, String> {
    let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
    let ws_root = PathBuf::from(&workspace);
    let abs = PathBuf::from(&path);
    let relative = abs.strip_prefix(&ws_root).unwrap_or(&abs).to_owned();
    guard.settings.add_recent_file(RecentFile {
        workspace: ws_root,
        path: relative,
        opened: now_unix(),
    });
    guard.save_settings()?;
    Ok(guard.settings.clone())
}

#[tauri::command]
pub fn quick_open_scan(state: State<'_, SharedState>) -> Result<usize, String> {
    let ws = {
        let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        guard.workspace.clone().ok_or("尚未打开工作区")?
    };
    let files = finder::scan(&ws);
    let count = files.len();
    let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
    guard.finder_cache = files;
    Ok(count)
}

#[tauri::command]
pub fn quick_open_query(
    state: State<'_, SharedState>,
    query: String,
    limit: Option<usize>,
) -> Result<Vec<QuickOpenResultDto>, String> {
    let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
    let recent: Vec<PathBuf> = guard
        .settings
        .recent_files
        .iter()
        .map(RecentFile::absolute)
        .collect();
    let limit = limit.unwrap_or(40).min(100);
    let indices = finder::search(&guard.finder_cache, &query, &recent, limit);
    Ok(indices
        .into_iter()
        .filter_map(|i| guard.finder_cache.get(i))
        .map(|f| QuickOpenResultDto {
            path: path_str(&f.path),
            relative: f.relative.clone(),
            name: f
                .path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| f.relative.clone()),
        })
        .collect())
}

#[tauri::command]
pub fn update_settings(
    app: AppHandle,
    state: State<'_, SharedState>,
    patch: SettingsPatch,
) -> Result<Settings, String> {
    let hotkey_changed = patch.hotkey;
    let settings = {
        let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        if let Some(modules) = patch.home_modules {
            guard.settings.home_modules = modules;
        }
        if let Some(note) = patch.home_note {
            guard.settings.home_note = note.map(PathBuf::from);
        }
        if let Some(excluded) = patch.excluded_names {
            guard.settings.excluded_names = excluded;
        }
        if let Some(theme) = patch.theme {
            guard.settings.theme = theme;
        }
        if let Some(v) = patch.tree_visible {
            guard.settings.tree_visible = v;
        }
        if let Some(w) = patch.tree_width {
            guard.settings.tree_width = w.clamp(180.0, 520.0);
        }
        if let Some(v) = patch.assistant_visible {
            guard.settings.assistant_visible = v;
        }
        if let Some(w) = patch.assistant_width {
            guard.settings.assistant_width = w.clamp(260.0, 640.0);
        }
        if let Some(v) = patch.interactive_blocks {
            guard.settings.interactive_blocks = v;
        }
        if let Some(p) = patch.provider {
            guard.settings.provider = p;
        }
        if let Some(bg) = patch.background {
            guard.settings.background = bg;
        }
        if let Some(hk) = patch.hotkey {
            guard.settings.hotkey = hk;
        }
        guard.save_settings()?;
        guard.settings.clone()
    };

    if let Some(enabled) = hotkey_changed {
        let _ = crate::tray::apply_hotkey(&app, enabled);
    }

    Ok(settings)
}

#[tauri::command]
pub fn check_recent_paths(state: State<'_, SharedState>) -> Result<RecentStatusDto, String> {
    let (workspaces, files, inbox) = {
        let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        (
            guard.settings.recent_workspaces.clone(),
            guard.settings.recent_files.clone(),
            guard.settings.inbox.clone(),
        )
    };
    let mut missing = Vec::new();
    for p in workspaces {
        if !p.exists() {
            missing.push(path_str(&p));
        }
    }
    for f in files {
        let abs = f.absolute();
        if !abs.exists() {
            missing.push(path_str(&abs));
        }
    }
    if let Some(inbox) = inbox
        && !inbox.exists()
    {
        missing.push(path_str(&inbox));
    }
    Ok(RecentStatusDto { missing })
}

#[tauri::command]
pub fn remove_recent_workspace(
    state: State<'_, SharedState>,
    path: String,
) -> Result<Settings, String> {
    let target = PathBuf::from(path);
    let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
    guard.settings.recent_workspaces.retain(|p| p != &target);
    guard.save_settings()?;
    Ok(guard.settings.clone())
}

#[tauri::command]
pub fn remove_recent_file(state: State<'_, SharedState>, path: String) -> Result<Settings, String> {
    let target = PathBuf::from(path);
    let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
    guard
        .settings
        .recent_files
        .retain(|f| f.absolute() != target);
    guard.save_settings()?;
    Ok(guard.settings.clone())
}

#[tauri::command]
pub fn clear_recent_workspaces(state: State<'_, SharedState>) -> Result<Settings, String> {
    let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
    guard.settings.recent_workspaces.clear();
    guard.save_settings()?;
    Ok(guard.settings.clone())
}

#[tauri::command]
pub fn clear_recent_files(state: State<'_, SharedState>) -> Result<Settings, String> {
    let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
    guard.settings.recent_files.clear();
    guard.save_settings()?;
    Ok(guard.settings.clone())
}

#[tauri::command]
pub fn reveal_path(app: AppHandle, path: String) -> Result<(), String> {
    let target = PathBuf::from(&path);
    if !target.exists() {
        return Err("路径不存在".into());
    }
    app.opener()
        .reveal_item_in_dir(&target)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn open_external_url(app: AppHandle, url: String) -> Result<(), String> {
    let parsed = url::Url::parse(&url).map_err(|_| "无效的网址")?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("只允许打开 http/https 外部链接".into());
    }
    app.opener()
        .open_url(parsed.as_str(), None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn open_folder_containing(
    app: AppHandle,
    state: State<'_, SharedState>,
    file_path: String,
) -> Result<WorkspaceDto, String> {
    let path = PathBuf::from(&file_path);
    if !path.is_file() {
        return Err("文件不存在".into());
    }
    let parent = path.parent().ok_or("无法确定父目录")?;
    open_workspace(app, state, path_str(parent))
}

#[tauri::command]
pub fn check_path_exists(path: String) -> bool {
    fs::metadata(path).is_ok()
}
