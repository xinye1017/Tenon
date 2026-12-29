use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use serde::Serialize;
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_clipboard_manager::ClipboardExt;
use tenon_core::{
    capture::{self, FolderFiles, Item, Payload, Source},
    inbox,
    jobs::{Job, State as JobState},
    organize::{InboxRules, InboxSuggestion, Recall, Store as OrganizeStore, classify},
    workspace::{Workspace, is_markdown},
};

use crate::state::{SharedState, path_str};

const MAX_CONCURRENT: usize = 2;

#[derive(Debug, Clone, Serialize)]
pub struct CaptureIntakeDto {
    pub accepted: usize,
    pub skipped: Vec<String>,
    pub folders: Vec<FolderPreviewDto>,
    pub inbox_used: String,
    pub needs_inbox: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct FolderPreviewDto {
    pub path: String,
    pub name: String,
    pub files: Vec<String>,
    pub links: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct InboxSuggestionDto {
    pub job_id: String,
    pub note_path: String,
    pub target_id: String,
    pub target_name: String,
    pub target_path: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct CaptureStateDto {
    pub inbox: Option<String>,
    pub effective_inbox: String,
    pub using_default_inbox: bool,
    pub jobs: Vec<Job>,
    pub suggestions: Vec<InboxSuggestionDto>,
}

/// 解析当前生效的收件箱：优先使用用户设置；否则默认兜底为当前工作区 `Inbox/`，
/// 若未打开工作区则兜底到 `<data_dir>/inbox/`（ADR 0012）。
pub fn resolve_effective_inbox(
    explicit: Option<&Path>,
    workspace_root: Option<&Path>,
    data_dir: &Path,
) -> (PathBuf, bool) {
    if let Some(dir) = explicit {
        return (dir.to_owned(), false);
    }
    if let Some(root) = workspace_root {
        return (root.join("Inbox"), true);
    }
    (data_dir.join("inbox"), true)
}

fn ensure_inbox_ready(path: &Path) -> Result<(), String> {
    fs::create_dir_all(path).map_err(|e| format!("无法准备收件箱目录：{e}"))?;
    inbox::check(path).map_err(|e| e.to_string())
}

fn suggestion_dto(job_id: &str, s: &InboxSuggestion) -> InboxSuggestionDto {
    InboxSuggestionDto {
        job_id: job_id.to_owned(),
        note_path: path_str(&s.path),
        target_id: s.target.id.clone(),
        target_name: s.target.name.clone(),
        target_path: path_str(&s.target.path),
        reason: s.reason.clone(),
    }
}

fn build_state_dto(shared: &SharedState) -> Result<CaptureStateDto, String> {
    let guard = shared.0.lock().map_err(|_| "状态锁已损坏")?;
    let (effective, using_default) = resolve_effective_inbox(
        guard.settings.inbox.as_deref(),
        guard.workspace.as_ref().map(|w| w.root()),
        &guard.data_dir,
    );
    let suggestions = guard
        .capture_suggestions
        .iter()
        .map(|(id, s)| suggestion_dto(id, s))
        .collect();
    Ok(CaptureStateDto {
        inbox: guard.settings.inbox.as_deref().map(path_str),
        effective_inbox: path_str(&effective),
        using_default_inbox: using_default,
        jobs: guard.capture_jobs.clone(),
        suggestions,
    })
}

fn emit_captures(app: &AppHandle, shared: &SharedState) {
    if let Ok(dto) = build_state_dto(shared) {
        let _ = app.emit("tenon:captures-changed", dto);
    }
}

fn spawn_pending_jobs(app: AppHandle, shared: SharedState) {
    loop {
        let (store, mut job, cancel) = {
            let mut guard = match shared.0.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            if guard.active_captures >= MAX_CONCURRENT {
                return;
            }
            let Some(store) = guard.capture_store.clone() else {
                return;
            };
            let Some(idx) = guard.capture_jobs.iter().position(|j| {
                matches!(j.state, JobState::Accepted | JobState::Staged)
                    && !guard.capture_cancels.contains_key(&j.id)
            }) else {
                return;
            };
            let job = guard.capture_jobs[idx].clone();
            let cancel = Arc::new(AtomicBool::new(false));
            guard.capture_cancels.insert(job.id.clone(), cancel.clone());
            guard.active_captures += 1;
            (store, job, cancel)
        };

        let app_clone = app.clone();
        let shared_clone = shared.clone();
        thread::spawn(move || {
            let _ = store.run(&mut job, &cancel);
            if let Ok(mut guard) = shared_clone.0.lock() {
                guard.active_captures = guard.active_captures.saturating_sub(1);
                guard.capture_cancels.remove(&job.id);
                if let Some(slot) = guard.capture_jobs.iter_mut().find(|j| j.id == job.id) {
                    *slot = job;
                }
            }
            emit_captures(&app_clone, &shared_clone);
            spawn_pending_jobs(app_clone, shared_clone);
        });
    }
}

fn enqueue_items(
    app: &AppHandle,
    shared: &SharedState,
    inbox_path: &Path,
    folder: Option<PathBuf>,
    items: Vec<Item>,
) -> Result<usize, String> {
    let store = {
        let guard = shared.0.lock().map_err(|_| "状态锁已损坏")?;
        guard.capture_store.clone().ok_or("无法打开收藏任务目录")?
    };
    let mut added = Vec::with_capacity(items.len());
    for item in items {
        let job = store
            .accept(inbox_path, folder.clone(), item)
            .map_err(|e| e.to_string())?;
        added.push(job);
    }
    let count = added.len();
    {
        let mut guard = shared.0.lock().map_err(|_| "状态锁已损坏")?;
        for job in added.into_iter().rev() {
            guard.capture_jobs.insert(0, job);
        }
    }
    emit_captures(app, shared);
    spawn_pending_jobs(app.clone(), shared.clone());
    Ok(count)
}

#[tauri::command]
pub fn capture_list(state: State<'_, SharedState>) -> Result<CaptureStateDto, String> {
    build_state_dto(state.inner())
}

#[tauri::command]
pub fn capture_set_inbox(
    app: AppHandle,
    state: State<'_, SharedState>,
    path: String,
) -> Result<CaptureStateDto, String> {
    let target = PathBuf::from(&path);
    inbox::check(&target).map_err(|e| e.to_string())?;
    {
        let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        guard.settings.inbox = Some(target);
        guard.save_settings()?;
    }
    let dto = build_state_dto(state.inner())?;
    let _ = app.emit("tenon:captures-changed", dto.clone());
    Ok(dto)
}

#[tauri::command]
pub fn capture_submit_paths(
    app: AppHandle,
    state: State<'_, SharedState>,
    paths: Vec<String>,
) -> Result<CaptureIntakeDto, String> {
    let (inbox_path, excluded) = {
        let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        let (eff, _) = resolve_effective_inbox(
            guard.settings.inbox.as_deref(),
            guard.workspace.as_ref().map(|w| w.root()),
            &guard.data_dir,
        );
        (eff, guard.settings.excluded_names.clone())
    };
    ensure_inbox_ready(&inbox_path)?;
    let path_bufs: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
    let intake =
        capture::inspect(Payload::Files(path_bufs), &inbox_path).map_err(|e| e.to_string())?;
    let accepted = if intake.items.is_empty() {
        0
    } else {
        enqueue_items(&app, state.inner(), &inbox_path, None, intake.items)?
    };
    let mut folders = Vec::new();
    for folder in intake.folders {
        if let Ok(FolderFiles { name, files, links }) =
            capture::scan_folder(&folder, &inbox_path, excluded.clone())
        {
            folders.push(FolderPreviewDto {
                path: path_str(&folder),
                name,
                files: files
                    .into_iter()
                    .map(|p| p.to_string_lossy().replace('\\', "/"))
                    .collect(),
                links,
            });
        }
    }
    Ok(CaptureIntakeDto {
        accepted,
        skipped: intake.skipped,
        folders,
        inbox_used: path_str(&inbox_path),
        needs_inbox: false,
    })
}

#[tauri::command]
pub fn capture_confirm_folder_import(
    app: AppHandle,
    state: State<'_, SharedState>,
    folder_path: String,
) -> Result<usize, String> {
    let (inbox_path, excluded) = {
        let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        let (eff, _) = resolve_effective_inbox(
            guard.settings.inbox.as_deref(),
            guard.workspace.as_ref().map(|w| w.root()),
            &guard.data_dir,
        );
        (eff, guard.settings.excluded_names.clone())
    };
    ensure_inbox_ready(&inbox_path)?;
    let folder = PathBuf::from(&folder_path);
    let scanned =
        capture::scan_folder(&folder, &inbox_path, excluded).map_err(|e| e.to_string())?;
    let items: Vec<Item> = scanned
        .files
        .into_iter()
        .map(|rel| Item {
            name: rel
                .file_name()
                .map(|n| capture::file_name(&n.to_string_lossy()))
                .unwrap_or_else(|| "note".into()),
            source: Source::File(folder.join(rel)),
        })
        .collect();
    enqueue_items(
        &app,
        state.inner(),
        &inbox_path,
        Some(PathBuf::from(scanned.name)),
        items,
    )
}

#[tauri::command]
pub fn capture_submit_text(
    app: AppHandle,
    state: State<'_, SharedState>,
    text: String,
    html: Option<String>,
    origin: Option<String>,
) -> Result<CaptureIntakeDto, String> {
    let inbox_path = {
        let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        let (eff, _) = resolve_effective_inbox(
            guard.settings.inbox.as_deref(),
            guard.workspace.as_ref().map(|w| w.root()),
            &guard.data_dir,
        );
        eff
    };
    ensure_inbox_ready(&inbox_path)?;
    let payload = Payload::text(text, html.map(|h| (h, origin)));
    let intake = capture::inspect(payload, &inbox_path).map_err(|e| e.to_string())?;
    let accepted = enqueue_items(&app, state.inner(), &inbox_path, None, intake.items)?;
    Ok(CaptureIntakeDto {
        accepted,
        skipped: intake.skipped,
        folders: Vec::new(),
        inbox_used: path_str(&inbox_path),
        needs_inbox: false,
    })
}

#[tauri::command]
pub fn capture_clipboard(
    app: AppHandle,
    state: State<'_, SharedState>,
) -> Result<CaptureIntakeDto, String> {
    let text = app.clipboard().read_text().map_err(|e| e.to_string())?;
    capture_submit_text(app, state, text, None, None)
}

#[tauri::command]
pub fn capture_cancel(
    app: AppHandle,
    state: State<'_, SharedState>,
    id: String,
) -> Result<(), String> {
    if let Ok(guard) = state.0.lock()
        && let Some(flag) = guard.capture_cancels.get(&id)
    {
        flag.store(true, Ordering::Relaxed);
    }
    emit_captures(&app, state.inner());
    Ok(())
}

#[tauri::command]
pub fn capture_retry(
    app: AppHandle,
    state: State<'_, SharedState>,
    id: String,
) -> Result<(), String> {
    let (store, mut job) = {
        let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        let store = guard.capture_store.clone().ok_or("无法打开任务目录")?;
        let job = guard
            .capture_jobs
            .iter()
            .find(|j| j.id == id)
            .cloned()
            .ok_or("未找到收藏任务")?;
        (store, job)
    };
    store.retry(&mut job).map_err(|e| e.to_string())?;
    if let Ok(mut guard) = state.0.lock()
        && let Some(slot) = guard.capture_jobs.iter_mut().find(|j| j.id == id)
    {
        *slot = job;
    }
    emit_captures(&app, state.inner());
    spawn_pending_jobs(app, state.inner().clone());
    Ok(())
}

#[tauri::command]
pub fn capture_clear_finished(
    app: AppHandle,
    state: State<'_, SharedState>,
) -> Result<CaptureStateDto, String> {
    let (store, removable) = {
        let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        let store = guard.capture_store.clone();
        let mut keep = Vec::new();
        let mut removable = Vec::new();
        for job in guard.capture_jobs.drain(..) {
            if matches!(job.state, JobState::Done | JobState::Cancelled) {
                removable.push(job);
            } else {
                keep.push(job);
            }
        }
        guard.capture_jobs = keep;
        (store, removable)
    };
    if let Some(store) = store {
        for job in removable {
            let _ = store.remove(&job);
        }
    }
    let dto = build_state_dto(state.inner())?;
    let _ = app.emit("tenon:captures-changed", dto.clone());
    Ok(dto)
}

#[tauri::command]
pub fn capture_suggestions(
    state: State<'_, SharedState>,
) -> Result<Vec<InboxSuggestionDto>, String> {
    let (data_dir, inbox_path, root, excluded, jobs) = {
        let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        let (inbox_path, _) = resolve_effective_inbox(
            guard.settings.inbox.as_deref(),
            guard.workspace.as_ref().map(|w| w.root()),
            &guard.data_dir,
        );
        let root = guard
            .workspace
            .as_ref()
            .map(|w| w.root().to_owned())
            .or_else(|| {
                guard
                    .settings
                    .recent_workspaces
                    .iter()
                    .find(|r| inbox_path.starts_with(r))
                    .cloned()
            });
        let Some(root) = root else {
            return Ok(Vec::new());
        };
        (
            guard.data_dir.clone(),
            inbox_path,
            root,
            guard.settings.excluded_names.clone(),
            guard.capture_jobs.clone(),
        )
    };

    if !inbox_path.starts_with(&root) {
        return Ok(Vec::new());
    }
    let workspace = Workspace::open(&root, excluded).map_err(|e| e.to_string())?;
    let store = OrganizeStore::new(&data_dir, &workspace);
    let Ok(rules) = InboxRules::load(&store) else {
        return Ok(Vec::new());
    };
    let records = store.records().unwrap_or_default();

    let mut found = Vec::new();
    let mut map = std::collections::HashMap::new();
    for job in jobs {
        if job.state != JobState::Done || job.inbox != inbox_path {
            continue;
        }
        let Some(path) = job.article.as_ref().or(job.saved.as_ref()) else {
            continue;
        };
        if !is_markdown(path) {
            continue;
        }
        if let Some(item) = rules.suggest(&workspace, &inbox_path, path)
            && records.outcome(&item.path).is_none()
        {
            found.push(suggestion_dto(&job.id, &item));
            map.insert(job.id, item);
        }
    }
    if let Ok(mut guard) = state.0.lock() {
        guard.capture_suggestions = map;
    }
    Ok(found)
}

#[derive(Serialize)]
pub struct AiReview {
    prompt: String,
    provider: String,
    suggestion: Option<InboxSuggestionDto>,
}

/// A second call must contain exactly the preview the user approved.
#[tauri::command]
pub async fn capture_ai_review(
    state: State<'_, SharedState>,
    job_id: String,
    approved: Option<(String, String)>,
) -> Result<AiReview, String> {
    let (ws, data_dir, inbox, saved, provider) = {
        let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        let ws = guard
            .workspace
            .clone()
            .ok_or("请先打开工作区并设置整理范围")?;
        let (inbox, _) = resolve_effective_inbox(
            guard.settings.inbox.as_deref(),
            Some(ws.root()),
            &guard.data_dir,
        );
        let saved = guard
            .capture_jobs
            .iter()
            .find(|j| j.id == job_id && j.state == JobState::Done && j.inbox == inbox)
            .and_then(|j| j.article.as_ref().or(j.saved.as_ref()))
            .cloned()
            .ok_or("只支持当前收件箱内已完成的收藏")?;
        let chosen = &guard.settings.provider;
        let provider = guard
            .providers()
            .into_iter()
            .find(|p| chosen.is_empty() || p.id() == chosen)
            .ok_or("请先选择 Agent")?;
        (ws, guard.data_dir.clone(), inbox, saved, provider)
    };
    let store = OrganizeStore::new(&data_dir, &ws);
    let scope = store.scope().map_err(|e| e.to_string())?;
    let records = store.records().map_err(|e| e.to_string())?;
    let policy = store.policy().map_err(|e| e.to_string())?;
    let rules = InboxRules::new(&scope, &policy);
    let (path, index) = rules
        .read_one(&ws, &inbox, &saved)
        .ok_or("请在知识整理中将收件箱纳入来源，并设置归类目标。仅支持 Markdown 笔记。")?;
    if records.outcome(&path).is_some() {
        return Err("该笔记已确认归类".into());
    }
    let recall = Recall::new(&scope, policy.rules.current(), &records);
    let req = classify::Request::new(
        &index,
        &scope,
        &recall,
        &policy.guidance.current().text,
        [path.as_path()],
    );
    req.check()?;
    let mut review = AiReview {
        prompt: req.prompt(),
        provider: provider.name().to_owned(),
        suggestion: None,
    };
    let Some((name, prompt)) = approved else {
        return Ok(review);
    };
    if name != review.provider || prompt != review.prompt {
        return Err("内容或 Agent 已变化，请重新预览".into());
    }
    let reply =
        tenon_ai::task::run(provider.as_ref(), &data_dir, classify::INSTRUCTIONS, prompt).await?;
    let item = req
        .parse(&reply)?
        .remove(&path)
        .and_then(|candidate| rules.from_candidate(path, index, candidate))
        .ok_or("Agent 没有给出可验证的归类建议")?;
    let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
    if guard.workspace.as_ref().map(Workspace::root) != Some(ws.root()) {
        return Err("工作区已切换，请重新预览".into());
    }
    review.suggestion = Some(suggestion_dto(&job_id, &item));
    guard.capture_suggestions.insert(job_id, item);
    Ok(review)
}

#[tauri::command]
pub fn capture_confirm_suggestion(
    state: State<'_, SharedState>,
    job_id: String,
    note_path: String,
    target_id: String,
    target_path: String,
) -> Result<String, String> {
    let (item, inbox_path, root, data_dir, excluded) = {
        let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        let item = guard
            .capture_suggestions
            .get(&job_id)
            .cloned()
            .ok_or("建议已失效")?;
        // The queue may refresh between showing a suggestion and the click.
        if item.path != Path::new(&note_path)
            || item.target.id != target_id
            || item.target.path != Path::new(&target_path)
        {
            return Err("归类建议已变化，请重新核对路径".into());
        }
        let (inbox_path, _) = resolve_effective_inbox(
            guard.settings.inbox.as_deref(),
            guard.workspace.as_ref().map(|w| w.root()),
            &guard.data_dir,
        );
        let root = guard
            .workspace
            .as_ref()
            .map(|w| w.root().to_owned())
            .or_else(|| {
                guard
                    .settings
                    .recent_workspaces
                    .iter()
                    .find(|r| inbox_path.starts_with(r))
                    .cloned()
            })
            .ok_or("未找到收件箱所属工作区")?;
        (
            item,
            inbox_path,
            root,
            guard.data_dir.clone(),
            guard.settings.excluded_names.clone(),
        )
    };
    let workspace = Workspace::open(&root, excluded).map_err(|e| e.to_string())?;
    let store = OrganizeStore::new(&data_dir, &workspace);
    let rules = InboxRules::load(&store).map_err(|e| e.to_string())?;
    let saved = root.join(&item.path);
    {
        let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        if !guard.capture_jobs.iter().any(|j| {
            j.id == job_id
                && j.state == JobState::Done
                && j.inbox == inbox_path
                && j.article.as_ref().or(j.saved.as_ref()) == Some(&saved)
        }) {
            return Err("收藏记录已变化，请重新核对".into());
        }
    }
    if !item.still_matches(&rules, &workspace, &inbox_path, &saved) {
        return Ok("笔记或规则已变化，未确认。请重新核对建议。".into());
    }
    let ok = item.record(&store).map_err(|e| e.to_string())?;
    if let Ok(mut guard) = state.0.lock() {
        guard.capture_suggestions.remove(&job_id);
        if ok
            && guard.organize.store.is_some()
            && let Ok(records) = store.records()
        {
            guard.organize.records = records;
        }
    }
    Ok(if ok {
        "已确认归类，文件仍在收件箱。可在“整理”中核对移动。".into()
    } else {
        "笔记或规则已变化，未确认。请重新核对建议。".into()
    })
}

#[tauri::command]
pub fn capture_hide_quick_window(app: AppHandle) {
    crate::tray::toggle_capture_window(&app);
}
