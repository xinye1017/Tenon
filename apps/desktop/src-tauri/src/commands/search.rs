use serde::Serialize;
use tauri::State;
use tenon_core::fulltext::{FulltextIndex, SearchHit};

use crate::state::SharedState;

#[derive(Debug, Clone, Serialize)]
pub struct AiSearchContextDto {
    pub hits: Vec<SearchHit>,
    pub context_text: String,
}

fn ensure_synced_index(state: &SharedState) -> Result<(), String> {
    let (data_dir, ws, existing) = {
        let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        let ws = guard.workspace.clone().ok_or("尚未打开工作区")?;
        let existing = guard
            .fulltext_index
            .take()
            .filter(|idx| idx.workspace_root() == ws.root());
        (guard.data_dir.clone(), ws, existing)
    };
    let mut index = existing.unwrap_or_else(|| FulltextIndex::open(&data_dir, &ws));
    let stats = index.sync(&ws);
    if stats.added > 0 || stats.updated > 0 || stats.removed > 0 {
        let _ = index.save();
    }
    if let Ok(mut guard) = state.0.lock() {
        guard.fulltext_index = Some(index);
    }
    Ok(())
}

#[tauri::command]
pub fn search_vault(
    state: State<'_, SharedState>,
    query: String,
    limit: Option<usize>,
) -> Result<Vec<SearchHit>, String> {
    ensure_synced_index(state.inner())?;
    let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
    let Some(index) = &guard.fulltext_index else {
        return Ok(Vec::new());
    };
    Ok(index.search(&query, limit.unwrap_or(30).min(100)))
}

#[tauri::command]
pub fn search_recent(
    state: State<'_, SharedState>,
    limit: Option<usize>,
) -> Result<Vec<SearchHit>, String> {
    ensure_synced_index(state.inner())?;
    let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
    let Some(index) = &guard.fulltext_index else {
        return Ok(Vec::new());
    };
    Ok(index.recent(limit.unwrap_or(20).min(100)))
}

#[tauri::command]
pub fn search_context_for_ai(
    state: State<'_, SharedState>,
    query: String,
    limit: Option<usize>,
) -> Result<AiSearchContextDto, String> {
    ensure_synced_index(state.inner())?;
    let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
    let Some(index) = &guard.fulltext_index else {
        return Ok(AiSearchContextDto {
            hits: Vec::new(),
            context_text: String::new(),
        });
    };
    let (hits, context_text) = index.format_ai_context(&query, limit.unwrap_or(6).min(12));
    Ok(AiSearchContextDto { hits, context_text })
}
