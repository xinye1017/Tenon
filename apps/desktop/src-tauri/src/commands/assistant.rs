use std::{
    path::PathBuf,
    sync::Arc,
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};
use tenon_ai::{
    context::{Budget, DocumentContext, compose, preview as ctx_preview},
    conversation::{Conversation, Item, Status, Transcript},
    provider::{Approval, Capabilities, Decision, Detection, SessionConfig, Usage},
};
use tenon_core::resources;

use crate::state::SharedState;

#[derive(Debug, Clone, Serialize)]
pub struct ProviderDto {
    pub id: String,
    pub name: String,
    pub capabilities: Capabilities,
    pub install_command: Option<String>,
    pub detection: Detection,
}

#[derive(Debug, Clone, Serialize)]
pub struct AiStateDto {
    pub provider_id: String,
    pub provider_name: String,
    pub status: Status,
    pub model: Option<String>,
    pub usage: Option<Usage>,
    pub quotas: Vec<tenon_ai::quota::Quota>,
    pub items: Vec<Item>,
    pub pending_approval: Option<Approval>,
    pub read_only_history: bool,
    pub history_id: Option<String>,
    pub workspace_access: bool,
    pub status_label: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct HistoryEntryDto {
    pub id: String,
    pub path: String,
    pub preview: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct QuoteInput {
    pub path: String,
    pub selection: Option<String>,
    pub include_document: bool,
    pub document_source: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ContextPreviewDto {
    pub total_bytes: usize,
    pub budget: &'static str,
    pub summaries: Vec<String>,
    pub previews: Vec<String>,
}

fn snapshot_state(shared: &SharedState) -> Result<AiStateDto, String> {
    let guard = shared.0.lock().map_err(|_| "状态锁已损坏")?;
    let conv = guard.ai.conversation.as_ref();
    Ok(AiStateDto {
        provider_id: guard.ai.provider_id.clone(),
        provider_name: guard.ai.provider_name.clone(),
        status: conv.map_or(Status::Idle, |c| c.status),
        model: conv
            .and_then(|c| c.model.clone())
            .or_else(|| guard.ai.active_model.clone()),
        usage: conv.and_then(|c| c.usage),
        quotas: conv.map(|c| c.quotas.clone()).unwrap_or_default(),
        items: conv.map_or_else(Vec::new, |c| c.items.clone()),
        pending_approval: conv.and_then(|c| c.pending_approval().cloned()),
        read_only_history: guard.ai.history_read_only,
        history_id: guard.ai.history_id.clone(),
        workspace_access: guard.ai.workspace_access,
        status_label: guard.ai.status_label.clone(),
    })
}

fn sessions_dir(data_dir: &std::path::Path) -> PathBuf {
    data_dir.join("sessions")
}

#[tauri::command]
pub fn ai_list_providers(state: State<'_, SharedState>) -> Result<Vec<ProviderDto>, String> {
    let providers = {
        let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        guard.providers()
    };
    let mut out = Vec::with_capacity(providers.len());
    for provider in providers {
        out.push(ProviderDto {
            id: provider.id().to_owned(),
            name: provider.name().to_owned(),
            capabilities: provider.capabilities(),
            install_command: provider.install_command().map(str::to_owned),
            detection: provider.detect(),
        });
    }
    Ok(out)
}

#[tauri::command]
pub fn ai_set_executable(
    state: State<'_, SharedState>,
    provider_id: String,
    path: Option<String>,
) -> Result<(), String> {
    let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
    match path {
        Some(p) if !p.trim().is_empty() => {
            guard
                .settings
                .executables
                .insert(provider_id, PathBuf::from(p));
        }
        _ => {
            guard.settings.executables.remove(&provider_id);
        }
    }
    guard.save_settings()
}

#[tauri::command]
pub fn ai_get_state(state: State<'_, SharedState>) -> Result<AiStateDto, String> {
    snapshot_state(state.inner())
}

#[tauri::command]
pub fn ai_preview_context(quotes: Vec<QuoteInput>) -> ContextPreviewDto {
    let mut total_bytes = 0;
    let mut summaries = Vec::with_capacity(quotes.len());
    let mut previews = Vec::with_capacity(quotes.len());
    for q in quotes {
        let doc_bytes = if q.include_document {
            q.document_source.as_deref().map_or(0, str::len)
        } else {
            0
        };
        let sel_bytes = q.selection.as_deref().map_or(0, str::len);
        total_bytes += sel_bytes + doc_bytes;
        let ctx = DocumentContext {
            path: q.path,
            selection: q.selection,
            document: if q.include_document {
                q.document_source
            } else {
                None
            },
        };
        summaries.push(ctx.describe());
        if let Some(sel) = &ctx.selection {
            previews.push(ctx_preview(sel).to_owned());
        } else if let Some(doc) = &ctx.document {
            previews.push(ctx_preview(doc).to_owned());
        }
    }
    let budget = match Budget::of(total_bytes) {
        Budget::Ready => "ready",
        Budget::NeedsConfirmation => "needs_confirmation",
        Budget::Exceeded => "exceeded",
    };
    ContextPreviewDto {
        total_bytes,
        budget,
        summaries,
        previews,
    }
}

#[tauri::command]
pub fn ai_new_session(app: AppHandle, state: State<'_, SharedState>) -> Result<AiStateDto, String> {
    {
        let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        guard.ai.session = None;
        guard.ai.conversation = None;
        guard.ai.transcript = None;
        guard.ai.history_id = None;
        guard.ai.history_read_only = false;
        guard.ai.active_model = None;
        guard.ai.status_label = None;
    }
    let dto = snapshot_state(state.inner())?;
    let _ = app.emit("tenon:ai-updated", dto.clone());
    Ok(dto)
}

#[tauri::command]
pub fn ai_start_or_send(
    app: AppHandle,
    state: State<'_, SharedState>,
    prompt: String,
    provider_id: Option<String>,
    workspace_access: bool,
    quotes: Vec<QuoteInput>,
) -> Result<AiStateDto, String> {
    if prompt.trim().is_empty() {
        return Err("请输入提问内容".into());
    }
    let contexts: Vec<DocumentContext> = quotes
        .into_iter()
        .map(|q| DocumentContext {
            path: q.path,
            selection: q.selection,
            document: if q.include_document {
                q.document_source
            } else {
                None
            },
        })
        .collect();
    let total_bytes: usize = contexts
        .iter()
        .map(|c| {
            c.selection.as_deref().map_or(0, str::len) + c.document.as_deref().map_or(0, str::len)
        })
        .sum();
    if Budget::of(total_bytes) == Budget::Exceeded {
        return Err("引用内容超过 32 KiB 上限，请取消全文或缩小选区".into());
    }
    let context_summary = if contexts.is_empty() {
        None
    } else {
        Some(
            contexts
                .iter()
                .map(DocumentContext::describe)
                .collect::<Vec<_>>()
                .join("、"),
        )
    };
    let composed = compose(&prompt, &contexts);

    let need_start = {
        let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        guard.ai.session.is_none()
            || guard.ai.history_read_only
            || guard
                .ai
                .conversation
                .as_ref()
                .is_some_and(|c| c.status == Status::Disconnected)
    };

    if need_start {
        let (providers, chosen_id, ws_root, data_dir) = {
            let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
            let id = provider_id
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| guard.settings.provider.clone());
            (
                guard.providers(),
                id,
                guard.workspace.as_ref().map(|w| w.root().to_owned()),
                guard.data_dir.clone(),
            )
        };
        let provider = providers
            .into_iter()
            .find(|p| chosen_id.is_empty() || p.id() == chosen_id)
            .ok_or("未找到所选 AI 提供方")?;

        let working_directory = if workspace_access {
            ws_root.ok_or("允许读取工作区前请先打开工作区")?
        } else {
            let empty = data_dir.join("agent-sandbox");
            let _ = std::fs::create_dir_all(&empty);
            empty
        };
        let skill = if workspace_access {
            resources::skill_directory()
        } else {
            None
        };
        let session = provider
            .start_session(SessionConfig {
                working_directory,
                workspace_access,
                instructions:
                    "你是 Tenon 知识工作台中的阅读助手。仅协助阅读与分析，不修改用户文件。"
                        .to_owned(),
                skill,
            })
            .map_err(|e| e.to_string())?;
        let events = session.events();
        let session = Arc::new(session);
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        let transcript = Transcript::create(&sessions_dir(&data_dir), provider.id(), millis);

        {
            let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
            guard.ai.provider_id = provider.id().to_owned();
            guard.ai.provider_name = provider.name().to_owned();
            guard.ai.session = Some(session.clone());
            guard.ai.conversation = Some(Conversation::default());
            guard.ai.transcript = Some(transcript);
            guard.ai.history_id = None;
            guard.ai.history_read_only = false;
            guard.ai.workspace_access = workspace_access;
            guard.ai.status_label = Some("正在连接".into());
            guard.settings.provider = provider.id().to_owned();
            let _ = guard.save_settings();
        }

        // 节流转发线程：最多每 33 ms 合并推送一次快照，避免逐 token 阻塞 IPC。
        let shared = state.inner().clone();
        let app_clone = app.clone();
        thread::spawn(move || {
            let mut last_emit = Instant::now() - Duration::from_millis(40);
            let mut dirty = false;
            while let Ok(event) = events.recv_blocking() {
                let urgent = !matches!(event, tenon_ai::provider::Event::TextDelta(_));
                let flush_transcript = matches!(
                    event,
                    tenon_ai::provider::Event::TurnCompleted
                        | tenon_ai::provider::Event::Cancelled
                        | tenon_ai::provider::Event::Error(_)
                        | tenon_ai::provider::Event::Disconnected(_)
                );
                {
                    let mut guard = match shared.0.lock() {
                        Ok(g) => g,
                        Err(_) => break,
                    };
                    if let Some(conv) = guard.ai.conversation.as_mut() {
                        conv.apply(event);
                    }
                    if flush_transcript {
                        let items = guard.ai.conversation.as_ref().map(|c| c.items.clone());
                        if let (Some(transcript), Some(items)) =
                            (guard.ai.transcript.as_mut(), items)
                        {
                            let _ = transcript.append(&items);
                        }
                    }
                }
                dirty = true;
                if urgent || last_emit.elapsed() >= Duration::from_millis(33) {
                    if let Ok(dto) = snapshot_state(&shared) {
                        let _ = app_clone.emit("tenon:ai-updated", dto);
                    }
                    last_emit = Instant::now();
                    dirty = false;
                }
            }
            if dirty && let Ok(dto) = snapshot_state(&shared) {
                let _ = app_clone.emit("tenon:ai-updated", dto);
            }
        });
    }

    let session = {
        let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        if let Some(conv) = guard.ai.conversation.as_mut() {
            conv.push_user(prompt, context_summary);
        }
        guard.ai.session.clone().ok_or("会话未就绪")?
    };
    session.send(composed).map_err(|e| e.to_string())?;
    let dto = snapshot_state(state.inner())?;
    let _ = app.emit("tenon:ai-updated", dto.clone());
    Ok(dto)
}

#[tauri::command]
pub fn ai_cancel(state: State<'_, SharedState>) -> Result<(), String> {
    let session = {
        let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        guard.ai.session.clone()
    };
    if let Some(s) = session {
        s.cancel().map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub fn ai_respond_approval(
    app: AppHandle,
    state: State<'_, SharedState>,
    approve: bool,
) -> Result<AiStateDto, String> {
    let decision = if approve {
        Decision::Approve
    } else {
        Decision::Deny
    };
    let (session, approval) = {
        let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        let approval = guard
            .ai
            .conversation
            .as_mut()
            .and_then(|c| c.resolve_approval(decision));
        (guard.ai.session.clone(), approval)
    };
    if let (Some(session), Some(approval)) = (session, approval) {
        session
            .respond(approval.id, decision)
            .map_err(|e| e.to_string())?;
    }
    let dto = snapshot_state(state.inner())?;
    let _ = app.emit("tenon:ai-updated", dto.clone());
    Ok(dto)
}

#[tauri::command]
pub fn ai_list_history(state: State<'_, SharedState>) -> Result<Vec<HistoryEntryDto>, String> {
    let dir = {
        let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        sessions_dir(&guard.data_dir)
    };
    let mut out = Vec::new();
    for path in Transcript::list(&dir).into_iter().take(30) {
        let id = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let preview = Transcript::read(&path)
            .ok()
            .and_then(|items| {
                items.into_iter().find_map(|item| match item {
                    Item::User { text, .. } => Some(text.chars().take(60).collect()),
                    _ => None,
                })
            })
            .unwrap_or_else(|| "空会话".into());
        out.push(HistoryEntryDto {
            id,
            path: path.to_string_lossy().into_owned(),
            preview,
        });
    }
    Ok(out)
}

#[tauri::command]
pub fn ai_open_history(
    app: AppHandle,
    state: State<'_, SharedState>,
    path: String,
) -> Result<AiStateDto, String> {
    let target = PathBuf::from(&path);
    let data_dir = {
        let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        guard.data_dir.clone()
    };
    let base = sessions_dir(&data_dir);
    if !target.starts_with(&base) {
        return Err("只能打开应用会话目录中的历史记录".into());
    }
    let items = Transcript::read(&target).map_err(|e| e.to_string())?;
    let id = target.file_stem().map(|s| s.to_string_lossy().into_owned());
    {
        let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        guard.ai.session = None;
        guard.ai.transcript = None;
        guard.ai.conversation = Some(Conversation::closed(items));
        guard.ai.history_id = id;
        guard.ai.history_read_only = true;
        guard.ai.status_label = Some("历史记录（只读）".into());
    }
    let dto = snapshot_state(state.inner())?;
    let _ = app.emit("tenon:ai-updated", dto.clone());
    Ok(dto)
}
