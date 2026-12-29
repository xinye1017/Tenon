use std::path::PathBuf;

use tauri::State;
use tenon_core::project::{
    self, MilestoneState, ProgressUpdate, ProjectMeta, ProjectStatus, ProjectSummary,
};

use crate::state::SharedState;

#[tauri::command]
pub fn project_list(state: State<'_, SharedState>) -> Result<Vec<ProjectSummary>, String> {
    let data_dir = state.0.lock().map_err(|_| "状态锁已损坏")?.data_dir.clone();
    Ok(project::list(&data_dir))
}

#[tauri::command]
pub fn project_init(
    state: State<'_, SharedState>,
    path: String,
    name: String,
    goal: String,
    tags: Option<Vec<String>>,
) -> Result<ProjectMeta, String> {
    let data_dir = state.0.lock().map_err(|_| "状态锁已损坏")?.data_dir.clone();
    project::init(
        &data_dir,
        &PathBuf::from(path),
        &name,
        &goal,
        tags.unwrap_or_default(),
    )
}

#[tauri::command]
pub fn project_register(state: State<'_, SharedState>, path: String) -> Result<String, String> {
    let data_dir = state.0.lock().map_err(|_| "状态锁已损坏")?.data_dir.clone();
    let registered = project::register(&data_dir, &PathBuf::from(path))?;
    Ok(registered.to_string_lossy().into_owned())
}

#[tauri::command]
pub fn project_remove(state: State<'_, SharedState>, path: String) -> Result<(), String> {
    let data_dir = state.0.lock().map_err(|_| "状态锁已损坏")?.data_dir.clone();
    let _ = project::unregister(&data_dir, &PathBuf::from(path))?;
    Ok(())
}

#[tauri::command]
pub fn project_status(path: String) -> Result<ProjectMeta, String> {
    project::load(&PathBuf::from(path))
}

#[tauri::command]
pub fn project_update(
    path: String,
    agent: String,
    summary: String,
    next_step: Option<String>,
    status: Option<String>,
    goal: Option<String>,
    tags: Option<Vec<String>>,
) -> Result<ProjectMeta, String> {
    let parsed_status = status
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(ProjectStatus::parse)
        .transpose()?;
    project::update_progress(
        &PathBuf::from(path),
        ProgressUpdate {
            agent,
            summary,
            next_step,
            status: parsed_status,
            goal,
            tags,
        },
    )
}

#[tauri::command]
pub fn project_set_milestone(
    path: String,
    id: Option<String>,
    title: String,
    state: String,
    note: Option<String>,
) -> Result<ProjectMeta, String> {
    let parsed = MilestoneState::parse(&state)?;
    project::set_milestone(&PathBuf::from(path), id.as_deref(), &title, parsed, note)
}
