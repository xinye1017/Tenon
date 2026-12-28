use std::{path::PathBuf, sync::mpsc};

use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use serde::Serialize;
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_opener::OpenerExt;
use tenon_core::{
    settings::write_atomically,
    theme::{SYSTEM_THEME, Theme, ThemeEntry},
};

use crate::state::SharedState;

#[derive(Debug, Clone, Serialize)]
pub struct ActiveThemeDto {
    pub setting: String,
    pub id: String,
    pub theme: Theme,
    pub error: Option<String>,
    pub themes: Vec<ThemeEntry>,
}

pub fn start_theme_watcher(app: AppHandle, shared: SharedState) {
    let dir = {
        let guard = match shared.0.lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        let _ = guard.theme_store.ensure_directory();
        guard.theme_store.directory().to_owned()
    };
    let (tx, rx) = mpsc::channel();
    let mut watcher: RecommendedWatcher = match notify::recommended_watcher(move |res| {
        if let Ok(event) = res {
            let _ = tx.send(event);
        }
    }) {
        Ok(w) => w,
        Err(_) => return,
    };
    if watcher.watch(&dir, RecursiveMode::NonRecursive).is_err() {
        return;
    }
    if let Ok(mut guard) = shared.0.lock() {
        guard._theme_watcher = Some(watcher);
    }

    std::thread::spawn(move || {
        while rx.recv().is_ok() {
            // 合并同一批保存事件。
            while rx.try_recv().is_ok() {}
            let payload = {
                let mut guard = match shared.0.lock() {
                    Ok(g) => g,
                    Err(_) => continue,
                };
                let id = guard.current_theme_id.clone();
                let _ = guard.reload_theme(&id);
                ActiveThemeDto {
                    setting: guard.settings.theme.clone(),
                    id: guard.current_theme_id.clone(),
                    theme: guard.current_theme.clone(),
                    error: guard.theme_error.clone(),
                    themes: guard.theme_store.list(),
                }
            };
            let _ = app.emit("tenon:theme-changed", payload);
        }
    });
}

#[tauri::command]
pub fn list_themes(state: State<'_, SharedState>) -> Result<Vec<ThemeEntry>, String> {
    let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
    Ok(guard.theme_store.list())
}

#[tauri::command]
pub fn get_active_theme(
    state: State<'_, SharedState>,
    prefers_dark: Option<bool>,
) -> Result<ActiveThemeDto, String> {
    let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
    if let Some(dark) = prefers_dark
        && guard.settings.theme == SYSTEM_THEME
    {
        let resolved = guard.resolve_theme_id(dark);
        let _ = guard.reload_theme(&resolved);
    }
    Ok(ActiveThemeDto {
        setting: guard.settings.theme.clone(),
        id: guard.current_theme_id.clone(),
        theme: guard.current_theme.clone(),
        error: guard.theme_error.clone(),
        themes: guard.theme_store.list(),
    })
}

#[tauri::command]
pub fn select_theme(
    app: AppHandle,
    state: State<'_, SharedState>,
    id: String,
    prefers_dark: Option<bool>,
) -> Result<ActiveThemeDto, String> {
    let dto = {
        let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        guard.settings.theme = id.clone();
        guard.save_settings()?;
        let resolved = if id == SYSTEM_THEME {
            guard.resolve_theme_id(prefers_dark.unwrap_or(false))
        } else {
            id
        };
        let _ = guard.reload_theme(&resolved);
        ActiveThemeDto {
            setting: guard.settings.theme.clone(),
            id: guard.current_theme_id.clone(),
            theme: guard.current_theme.clone(),
            error: guard.theme_error.clone(),
            themes: guard.theme_store.list(),
        }
    };
    let _ = app.emit("tenon:theme-changed", dto.clone());
    Ok(dto)
}

#[tauri::command]
pub fn clear_theme_error(state: State<'_, SharedState>) -> Result<(), String> {
    let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
    guard.theme_error = None;
    Ok(())
}

#[tauri::command]
pub fn customize_theme(
    app: AppHandle,
    state: State<'_, SharedState>,
    base_id: String,
) -> Result<ActiveThemeDto, String> {
    let dto = {
        let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        let new_id = guard
            .theme_store
            .customize(&base_id)
            .map_err(|e| e.to_string())?;
        guard.settings.theme = new_id.clone();
        guard.save_settings()?;
        let _ = guard.reload_theme(&new_id);
        ActiveThemeDto {
            setting: guard.settings.theme.clone(),
            id: guard.current_theme_id.clone(),
            theme: guard.current_theme.clone(),
            error: guard.theme_error.clone(),
            themes: guard.theme_store.list(),
        }
    };
    let _ = app.emit("tenon:theme-changed", dto.clone());
    Ok(dto)
}

#[tauri::command]
pub fn import_theme(
    app: AppHandle,
    state: State<'_, SharedState>,
    path: String,
) -> Result<ActiveThemeDto, String> {
    let dto = {
        let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        let new_id = guard
            .theme_store
            .import(std::path::Path::new(&path))
            .map_err(|e| e.to_string())?;
        guard.settings.theme = new_id.clone();
        guard.save_settings()?;
        let _ = guard.reload_theme(&new_id);
        ActiveThemeDto {
            setting: guard.settings.theme.clone(),
            id: guard.current_theme_id.clone(),
            theme: guard.current_theme.clone(),
            error: guard.theme_error.clone(),
            themes: guard.theme_store.list(),
        }
    };
    let _ = app.emit("tenon:theme-changed", dto.clone());
    Ok(dto)
}

#[tauri::command]
pub fn export_theme(
    state: State<'_, SharedState>,
    id: String,
    target_path: String,
) -> Result<(), String> {
    let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
    let source = guard.theme_store.source(&id).map_err(|e| e.to_string())?;
    write_atomically(&PathBuf::from(target_path), source.as_bytes()).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn open_theme_file(
    app: AppHandle,
    state: State<'_, SharedState>,
    id: String,
) -> Result<(), String> {
    let path = {
        let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        guard
            .theme_store
            .path(&id)
            .ok_or("内置主题不可直接编辑，请先创建自定义副本")?
    };
    app.opener()
        .reveal_item_in_dir(&path)
        .map_err(|e| e.to_string())
}
