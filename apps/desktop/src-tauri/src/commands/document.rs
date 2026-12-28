use std::{
    fs,
    path::{Path, PathBuf},
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::Serialize;
use tauri::State;
use tenon_core::{
    editor,
    interactive::{self, Component, Problem},
    links::{self, LinkTarget},
    markdown::Document,
    markdown_model::DocumentModel,
    search,
};

use crate::state::{SharedState, path_str};

#[derive(Debug, Clone, Serialize)]
pub struct LoadedDocumentDto {
    pub path: String,
    pub relative: String,
    pub name: String,
    pub model: DocumentModel,
    pub can_edit: bool,
    pub is_image: bool,
    pub image_data_url: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ResolvedLinkDto {
    Document {
        path: String,
        heading: Option<String>,
    },
    Heading {
        slug: String,
    },
    Ambiguous {
        candidates: Vec<String>,
    },
    External {
        url: String,
    },
    Missing {
        target: String,
    },
    Blocked {
        reason: String,
    },
}

#[derive(Debug, Clone, Serialize)]
pub struct SearchMatchDto {
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct SaveResultDto {
    pub path: String,
    pub revision: String,
    pub model: DocumentModel,
}

#[derive(Debug, Clone, Serialize)]
pub struct InteractiveParseDto {
    pub component: Option<Component>,
    pub problem: Option<Problem>,
    pub problem_text: Option<String>,
}

fn mime_for(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("bmp") => "image/bmp",
        Some("svg") => "image/svg+xml",
        Some("ico") => "image/x-icon",
        _ => "application/octet-stream",
    }
}

fn encode_image_file(path: &Path) -> Result<String, String> {
    let meta = fs::metadata(path).map_err(|e| e.to_string())?;
    if meta.len() > 20 * 1024 * 1024 {
        return Err("图片超过 20 MiB，未预览".into());
    }
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    let mime = mime_for(path);
    Ok(format!("data:{mime};base64,{}", STANDARD.encode(bytes)))
}

#[tauri::command]
pub fn read_document(
    state: State<'_, SharedState>,
    path: String,
) -> Result<LoadedDocumentDto, String> {
    let target = PathBuf::from(&path);
    let (ws, interactive_enabled) = {
        let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        (
            guard.workspace.clone().ok_or("尚未打开工作区")?,
            guard.settings.interactive_blocks,
        )
    };
    ws.ensure_inside(&target).map_err(|e| e.to_string())?;
    let relative = target
        .strip_prefix(ws.root())
        .unwrap_or(&target)
        .to_string_lossy()
        .replace('\\', "/");
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| relative.clone());

    if links::is_image(&target) {
        let data_url = encode_image_file(&target)?;
        let empty = DocumentModel::from_markdown(String::new(), false);
        return Ok(LoadedDocumentDto {
            path: path_str(&target),
            relative,
            name,
            model: empty,
            can_edit: false,
            is_image: true,
            image_data_url: Some(data_url),
        });
    }

    let document = Document::load(&ws, &target).map_err(|e| e.to_string())?;
    let model = DocumentModel::from_document(&document, interactive_enabled);

    if let Ok(mut guard) = state.0.lock() {
        for (url, local_path) in &document.images {
            guard.allowed_images.insert(url.clone(), local_path.clone());
        }
    }

    let can_edit = tenon_core::workspace::is_markdown(&target) && !document.plain;
    Ok(LoadedDocumentDto {
        path: path_str(&target),
        relative,
        name,
        model,
        can_edit,
        is_image: false,
        image_data_url: None,
    })
}

#[tauri::command]
pub fn preview_markdown(
    state: State<'_, SharedState>,
    source: String,
    document_path: Option<String>,
) -> Result<DocumentModel, String> {
    let (ws, interactive_enabled) = {
        let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        (guard.workspace.clone(), guard.settings.interactive_blocks)
    };
    let doc = match (ws, document_path) {
        (Some(ws), Some(p)) => {
            let abs = PathBuf::from(p);
            Document::prepare(source, |url| links::resolve_image(&ws, &abs, url))
        }
        _ => Document::prepare(source, |_| Err("预览中不加载未授权图片")),
    };
    if let Ok(mut guard) = state.0.lock() {
        for (url, local_path) in &doc.images {
            guard.allowed_images.insert(url.clone(), local_path.clone());
        }
    }
    Ok(DocumentModel::from_document(&doc, interactive_enabled))
}

#[tauri::command]
pub fn read_local_image(state: State<'_, SharedState>, url: String) -> Result<String, String> {
    let local_path = {
        let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        guard
            .allowed_images
            .get(&url)
            .cloned()
            .ok_or("图片未获工作区授权或不存在")?
    };
    links::check_image(&local_path).map_err(|e| e.to_string())?;
    encode_image_file(&local_path)
}

#[tauri::command]
pub fn search_in_document(
    text: String,
    query: String,
    limit: Option<usize>,
) -> Vec<SearchMatchDto> {
    if query.is_empty() {
        return Vec::new();
    }
    search::find_matches(&text, &query, limit.unwrap_or(500))
        .into_iter()
        .map(|r| SearchMatchDto {
            start: r.start,
            end: r.end,
        })
        .collect()
}

#[tauri::command]
pub fn resolve_link(
    state: State<'_, SharedState>,
    document_path: String,
    url: String,
) -> Result<ResolvedLinkDto, String> {
    let ws = {
        let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        guard.workspace.clone().ok_or("尚未打开工作区")?
    };
    let doc = PathBuf::from(&document_path);
    Ok(match links::resolve_link(&ws, &doc, &url) {
        LinkTarget::Document { path, fragment } => ResolvedLinkDto::Document {
            path: path_str(&path),
            heading: fragment,
        },
        LinkTarget::File(path) => ResolvedLinkDto::Document {
            path: path_str(&path),
            heading: None,
        },
        LinkTarget::Heading(slug) => ResolvedLinkDto::Heading { slug },
        LinkTarget::Ambiguous { paths, .. } => ResolvedLinkDto::Ambiguous {
            candidates: paths.iter().map(|p| path_str(p)).collect(),
        },
        LinkTarget::External(url) => ResolvedLinkDto::External { url },
        LinkTarget::Missing(target) => ResolvedLinkDto::Missing { target },
        LinkTarget::Blocked(reason) => ResolvedLinkDto::Blocked {
            reason: reason.to_owned(),
        },
    })
}

#[tauri::command]
pub fn open_for_edit(state: State<'_, SharedState>, path: String) -> Result<String, String> {
    let target_path = PathBuf::from(&path);
    let ws = {
        let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        guard.workspace.clone().ok_or("尚未打开工作区")?
    };
    ws.ensure_inside(&target_path).map_err(|e| e.to_string())?;
    let (target, text) = editor::Target::open(target_path.clone())?;
    let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
    guard.open_targets.insert(target_path, target);
    Ok(text)
}

#[tauri::command]
pub fn save_document(
    state: State<'_, SharedState>,
    path: String,
    text: String,
) -> Result<SaveResultDto, String> {
    let target_path = PathBuf::from(&path);
    let (ws, data_dir, target, interactive_enabled) = {
        let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        let ws = guard.workspace.clone().ok_or("尚未打开工作区")?;
        let target = guard
            .open_targets
            .get(&target_path)
            .cloned()
            .ok_or("请先进入编辑模式以取得文件快照")?;
        (
            ws,
            guard.data_dir.clone(),
            target,
            guard.settings.interactive_blocks,
        )
    };
    ws.ensure_inside(&target_path).map_err(|e| e.to_string())?;
    let updated = target.save(&text, &data_dir)?;
    let doc = Document::load(&ws, &target_path).map_err(|e| e.to_string())?;
    let model = DocumentModel::from_document(&doc, interactive_enabled);
    let revision = model.revision.clone();
    let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
    guard.open_targets.insert(target_path, updated);
    for (url, local_path) in &doc.images {
        guard.allowed_images.insert(url.clone(), local_path.clone());
    }
    Ok(SaveResultDto {
        path,
        revision,
        model,
    })
}

#[tauri::command]
pub fn save_document_as(
    state: State<'_, SharedState>,
    path: String,
    text: String,
) -> Result<SaveResultDto, String> {
    let target_path = PathBuf::from(&path);
    let (ws, data_dir, interactive_enabled) = {
        let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        let ws = guard.workspace.clone().ok_or("尚未打开工作区")?;
        (
            ws,
            guard.data_dir.clone(),
            guard.settings.interactive_blocks,
        )
    };
    ws.ensure_inside(&target_path).map_err(|e| e.to_string())?;
    let new_target = editor::Target::new_file(target_path.clone())?;
    let saved = new_target.save(&text, &data_dir)?;
    let doc = Document::load(&ws, &target_path).map_err(|e| e.to_string())?;
    let model = DocumentModel::from_document(&doc, interactive_enabled);
    let revision = model.revision.clone();
    let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
    guard.open_targets.insert(target_path, saved);
    Ok(SaveResultDto {
        path,
        revision,
        model,
    })
}

#[tauri::command]
pub fn restore_previous_version(
    state: State<'_, SharedState>,
    path: String,
) -> Result<String, String> {
    let target_path = PathBuf::from(&path);
    let (data_dir, target) = {
        let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        let target = guard
            .open_targets
            .get(&target_path)
            .cloned()
            .ok_or("尚未打开编辑快照")?;
        (guard.data_dir.clone(), target)
    };
    target.previous(&data_dir)
}

#[tauri::command]
pub fn parse_interactive_block(code: String) -> InteractiveParseDto {
    match interactive::parse(&code) {
        Ok(component) => InteractiveParseDto {
            component: Some(component),
            problem: None,
            problem_text: None,
        },
        Err(problem) => {
            let text = problem.to_string();
            InteractiveParseDto {
                component: None,
                problem: Some(problem),
                problem_text: Some(text),
            }
        }
    }
}

#[tauri::command]
pub fn load_home_note(state: State<'_, SharedState>) -> Result<Option<DocumentModel>, String> {
    let (path, interactive_enabled) = {
        let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        (
            guard.settings.home_note.clone(),
            guard.settings.interactive_blocks,
        )
    };
    let Some(path) = path else {
        return Ok(None);
    };
    let (_, source) = editor::Target::open(path)?;
    let doc = Document::prepare(source, |_| Err("主页笔记不加载未授权本地图片"));
    Ok(Some(DocumentModel::from_document(
        &doc,
        interactive_enabled,
    )))
}
