//! Files-First 项目空间与多 Agent 进度同步（ADR 0012）。
//!
//! 每个项目就是一个普通文件夹：
//! - `<project_root>/.tenon/project.json`：结构化目标、状态、里程碑与最近进度日志；
//! - `<project_root>/PROGRESS.md`：同步生成的只读友好摘要，供人类、Obsidian 或外部 Agent 阅读；
//! - `<data_dir>/projects.json`：全局轻量项目路径注册表（不建正文数据库）。

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const META_DIR: &str = ".tenon";
const META_FILE: &str = "project.json";
const PROGRESS_MD: &str = "PROGRESS.md";
const REGISTRY_FILE: &str = "projects.json";
const SCHEMA_VERSION: u32 = 1;
const MAX_LOGS: usize = 100;
const MAX_TEXT_LEN: usize = 4_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ProjectStatus {
    #[default]
    Active,
    Paused,
    Done,
    Archived,
}

impl ProjectStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Paused => "paused",
            Self::Done => "done",
            Self::Archived => "archived",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Active => "进行中",
            Self::Paused => "已暂停",
            Self::Done => "已完成",
            Self::Archived => "已归档",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "active" | "doing" | "进行中" => Ok(Self::Active),
            "paused" | "pause" | "已暂停" => Ok(Self::Paused),
            "done" | "completed" | "已完成" => Ok(Self::Done),
            "archived" | "archive" | "已归档" => Ok(Self::Archived),
            other => Err(format!(
                "无效的项目状态 `{other}`，可选值：active / paused / done / archived"
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MilestoneState {
    #[default]
    Todo,
    Doing,
    Done,
}

impl MilestoneState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Todo => "todo",
            Self::Doing => "doing",
            Self::Done => "done",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Todo => "待办",
            Self::Doing => "进行中",
            Self::Done => "已完成",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "todo" | "pending" | "待办" => Ok(Self::Todo),
            "doing" | "in_progress" | "active" | "进行中" => Ok(Self::Doing),
            "done" | "completed" | "已完成" => Ok(Self::Done),
            other => Err(format!(
                "无效的里程碑状态 `{other}`，可选值：todo / doing / done"
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Milestone {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub state: MilestoneState,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgressLog {
    pub timestamp: u64,
    pub agent: String,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_step: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectMeta {
    pub version: u32,
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub goal: String,
    #[serde(default)]
    pub status: ProjectStatus,
    pub updated_at: u64,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub agents: Vec<String>,
    #[serde(default)]
    pub milestones: Vec<Milestone>,
    #[serde(default)]
    pub logs: Vec<ProgressLog>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectSummary {
    pub root: PathBuf,
    pub exists: bool,
    pub meta: Option<ProjectMeta>,
    pub error: Option<String>,
}

pub fn registry_path(data_dir: &Path) -> PathBuf {
    data_dir.join(REGISTRY_FILE)
}

pub fn meta_dir(root: &Path) -> PathBuf {
    root.join(META_DIR)
}

pub fn meta_path(root: &Path) -> PathBuf {
    meta_dir(root).join(META_FILE)
}

pub fn progress_md_path(root: &Path) -> PathBuf {
    root.join(PROGRESS_MD)
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn format_utc(secs: u64) -> String {
    // Howard Hinnant's civil_from_days algorithm (no external chrono dependency).
    let days = (secs / 86_400) as i64;
    let sod = secs % 86_400;
    let hour = sod / 3_600;
    let minute = (sod % 3_600) / 60;

    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02} {hour:02}:{minute:02} UTC")
}

fn ensure_not_symlink(path: &Path) -> Result<(), String> {
    if let Ok(meta) = fs::symlink_metadata(path)
        && meta.file_type().is_symlink()
    {
        return Err(format!("拒绝操作符号链接路径：{}", path.display()));
    }
    Ok(())
}

fn atomic_write(path: &Path, content: &str) -> Result<(), String> {
    ensure_not_symlink(path)?;
    let parent = path
        .parent()
        .ok_or_else(|| format!("无法确定父目录：{}", path.display()))?;
    fs::create_dir_all(parent).map_err(|e| format!("无法创建目录 {}：{e}", parent.display()))?;
    ensure_not_symlink(parent)?;
    let mut temp =
        tempfile::NamedTempFile::new_in(parent).map_err(|e| format!("无法创建临时文件：{e}"))?;
    temp.write_all(content.as_bytes())
        .map_err(|e| format!("写入失败：{e}"))?;
    temp.flush().map_err(|e| format!("刷新写入失败：{e}"))?;
    temp.persist(path)
        .map_err(|e| format!("保存文件 {} 失败：{}", path.display(), e.error))?;
    Ok(())
}

fn normalize_text(raw: &str, field: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.chars().count() > MAX_TEXT_LEN {
        return Err(format!("{field} 超过 {MAX_TEXT_LEN} 字符限制"));
    }
    Ok(trimmed.to_owned())
}

fn make_id(seed: &str, fallback: &str) -> String {
    let mut slug = String::new();
    let mut last_dash = false;
    for ch in seed.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if (ch == '-' || ch == '_' || ch.is_whitespace()) && !last_dash && !slug.is_empty() {
            slug.push('-');
            last_dash = true;
        }
    }
    let slug = slug.trim_matches('-');
    if !slug.is_empty() {
        return slug.chars().take(48).collect();
    }
    let mut hasher = Sha256::new();
    hasher.update(fallback.as_bytes());
    let digest = hasher.finalize();
    let hex: String = digest.iter().take(4).map(|b| format!("{b:02x}")).collect();
    format!("proj-{hex}")
}

fn normalize_root(root: &Path) -> Result<PathBuf, String> {
    let abs = std::path::absolute(root).map_err(|e| format!("无效路径 {}：{e}", root.display()))?;
    ensure_not_symlink(&abs)?;
    Ok(abs)
}

pub fn load_registry(data_dir: &Path) -> Result<Vec<PathBuf>, String> {
    let path = registry_path(data_dir);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let raw = fs::read_to_string(&path).map_err(|e| format!("读取项目注册表失败：{e}"))?;
    let paths: Vec<PathBuf> =
        serde_json::from_str(&raw).map_err(|e| format!("项目注册表格式损坏：{e}"))?;
    Ok(paths)
}

pub fn save_registry(data_dir: &Path, paths: &[PathBuf]) -> Result<(), String> {
    let json =
        serde_json::to_string_pretty(paths).map_err(|e| format!("序列化项目注册表失败：{e}"))?;
    atomic_write(&registry_path(data_dir), &(json + "\n"))
}

pub fn register(data_dir: &Path, root: &Path) -> Result<PathBuf, String> {
    let abs = normalize_root(root)?;
    if !abs.is_dir() {
        return Err(format!("项目目录不存在：{}", abs.display()));
    }
    let mut list = load_registry(data_dir).unwrap_or_default();
    if !list.iter().any(|p| p == &abs) {
        list.push(abs.clone());
        save_registry(data_dir, &list)?;
    }
    Ok(abs)
}

pub fn unregister(data_dir: &Path, root: &Path) -> Result<Vec<PathBuf>, String> {
    let abs = std::path::absolute(root).unwrap_or_else(|_| root.to_owned());
    let mut list = load_registry(data_dir)?;
    list.retain(|p| p != &abs && p != root);
    save_registry(data_dir, &list)?;
    Ok(list)
}

fn save_meta_and_markdown(root: &Path, meta: &ProjectMeta) -> Result<(), String> {
    let dir = meta_dir(root);
    ensure_not_symlink(root)?;
    ensure_not_symlink(&dir)?;
    let json =
        serde_json::to_string_pretty(meta).map_err(|e| format!("序列化项目数据失败：{e}"))?;
    atomic_write(&meta_path(root), &(json + "\n"))?;
    let md = render_progress_md(meta);
    atomic_write(&progress_md_path(root), &md)?;
    Ok(())
}

pub fn init(
    data_dir: &Path,
    root: &Path,
    name: &str,
    goal: &str,
    tags: Vec<String>,
) -> Result<ProjectMeta, String> {
    let abs = normalize_root(root)?;
    fs::create_dir_all(&abs).map_err(|e| format!("无法创建项目目录 {}：{e}", abs.display()))?;
    ensure_not_symlink(&abs)?;
    if meta_path(&abs).exists() {
        return Err(format!(
            "该目录已包含项目元数据（{}），请直接打开或注册",
            meta_path(&abs).display()
        ));
    }

    let trimmed_name = normalize_text(name, "项目名称")?;
    let name = if trimmed_name.is_empty() {
        abs.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "未命名项目".into())
    } else {
        trimmed_name
    };
    let goal = normalize_text(goal, "项目目标")?;
    let tags = normalize_tags(tags);
    let now = now_unix();
    let meta = ProjectMeta {
        version: SCHEMA_VERSION,
        id: make_id(&name, &abs.to_string_lossy()),
        name,
        goal,
        status: ProjectStatus::Active,
        updated_at: now,
        tags,
        agents: Vec::new(),
        milestones: Vec::new(),
        logs: vec![ProgressLog {
            timestamp: now,
            agent: "tenon".into(),
            summary: "初始化项目空间".into(),
            next_step: None,
        }],
    };
    save_meta_and_markdown(&abs, &meta)?;
    let _ = register(data_dir, &abs)?;
    Ok(meta)
}

fn normalize_tags(tags: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    for tag in tags {
        let cleaned = tag.trim().trim_start_matches('#').to_owned();
        if !cleaned.is_empty()
            && !out
                .iter()
                .any(|t: &String| t.eq_ignore_ascii_case(&cleaned))
        {
            out.push(cleaned);
        }
    }
    out.truncate(24);
    out
}

pub fn load(root: &Path) -> Result<ProjectMeta, String> {
    let abs = normalize_root(root)?;
    let file = meta_path(&abs);
    ensure_not_symlink(&meta_dir(&abs))?;
    ensure_not_symlink(&file)?;
    let raw = fs::read_to_string(&file).map_err(|e| format!("读取项目元数据失败：{e}"))?;
    let meta: ProjectMeta =
        serde_json::from_str(&raw).map_err(|e| format!("项目元数据格式损坏：{e}"))?;
    if meta.version != SCHEMA_VERSION {
        return Err(format!("不支持的项目元数据版本：{}", meta.version));
    }
    Ok(meta)
}

pub fn list(data_dir: &Path) -> Vec<ProjectSummary> {
    let paths = match load_registry(data_dir) {
        Ok(paths) => paths,
        Err(error) => {
            return vec![ProjectSummary {
                root: registry_path(data_dir),
                exists: false,
                meta: None,
                error: Some(error),
            }];
        }
    };
    paths
        .into_iter()
        .map(|root| {
            let exists = root.is_dir();
            if !exists {
                return ProjectSummary {
                    root,
                    exists: false,
                    meta: None,
                    error: Some("目录不存在或已移动".into()),
                };
            }
            match load(&root) {
                Ok(meta) => ProjectSummary {
                    root,
                    exists: true,
                    meta: Some(meta),
                    error: None,
                },
                Err(error) => ProjectSummary {
                    root,
                    exists: true,
                    meta: None,
                    error: Some(error),
                },
            }
        })
        .collect()
}

pub struct ProgressUpdate {
    pub agent: String,
    pub summary: String,
    pub next_step: Option<String>,
    pub status: Option<ProjectStatus>,
    pub goal: Option<String>,
    pub tags: Option<Vec<String>>,
}

pub fn update_progress(root: &Path, update: ProgressUpdate) -> Result<ProjectMeta, String> {
    let abs = normalize_root(root)?;
    let mut meta = load(&abs)?;
    let agent = normalize_text(&update.agent, "Agent 名称")?;
    let agent = if agent.is_empty() {
        "user".to_owned()
    } else {
        agent
    };
    let summary = normalize_text(&update.summary, "进度摘要")?;
    if summary.is_empty() {
        return Err("进度摘要不能为空".into());
    }
    let next_step = match update.next_step {
        Some(raw) => {
            let s = normalize_text(&raw, "下一步")?;
            (!s.is_empty()).then_some(s)
        }
        None => None,
    };
    if let Some(status) = update.status {
        meta.status = status;
    }
    if let Some(goal) = update.goal {
        meta.goal = normalize_text(&goal, "项目目标")?;
    }
    if let Some(tags) = update.tags {
        meta.tags = normalize_tags(tags);
    }
    if !meta.agents.iter().any(|a| a.eq_ignore_ascii_case(&agent)) {
        meta.agents.push(agent.clone());
    }
    let now = now_unix();
    meta.updated_at = now;
    meta.logs.insert(
        0,
        ProgressLog {
            timestamp: now,
            agent,
            summary,
            next_step,
        },
    );
    meta.logs.truncate(MAX_LOGS);
    save_meta_and_markdown(&abs, &meta)?;
    Ok(meta)
}

pub fn set_milestone(
    root: &Path,
    id: Option<&str>,
    title: &str,
    state: MilestoneState,
    note: Option<String>,
) -> Result<ProjectMeta, String> {
    let abs = normalize_root(root)?;
    let mut meta = load(&abs)?;
    let title = normalize_text(title, "里程碑标题")?;
    let note = match note {
        Some(raw) => Some(normalize_text(&raw, "里程碑备注")?),
        None => None,
    };

    let existing = meta
        .milestones
        .iter_mut()
        .find(|m| id.is_some_and(|want| m.id == want) || (!title.is_empty() && m.title == title));
    if let Some(m) = existing {
        if !title.is_empty() {
            m.title = title;
        }
        m.state = state;
        if let Some(n) = note {
            m.note = n;
        }
    } else {
        if title.is_empty() {
            return Err("新增里程碑时必须提供标题".into());
        }
        let next_num = meta.milestones.len() + 1;
        let milestone_id = id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("m{next_num}"));
        let unique_id = if meta.milestones.iter().any(|m| m.id == milestone_id) {
            format!("{milestone_id}-{next_num}")
        } else {
            milestone_id
        };
        meta.milestones.push(Milestone {
            id: unique_id,
            title,
            state,
            note: note.unwrap_or_default(),
        });
    }
    meta.updated_at = now_unix();
    save_meta_and_markdown(&abs, &meta)?;
    Ok(meta)
}

pub fn render_progress_md(meta: &ProjectMeta) -> String {
    let mut out = String::new();
    out.push_str(&format!("# {}\n\n", meta.name));
    out.push_str(&format!(
        "> 由 Tenon 自动同步自 `.tenon/project.json` · 状态：**{}** · 更新：{}\n\n",
        meta.status.label(),
        format_utc(meta.updated_at)
    ));
    if !meta.goal.is_empty() {
        out.push_str("## 目标\n\n");
        out.push_str(&meta.goal);
        out.push_str("\n\n");
    }
    if !meta.tags.is_empty() || !meta.agents.is_empty() {
        out.push_str("## 概览\n\n");
        out.push_str(&format!("- 项目 ID：`{}`\n", meta.id));
        if !meta.tags.is_empty() {
            let tags: Vec<String> = meta.tags.iter().map(|t| format!("`#{t}`")).collect();
            out.push_str(&format!("- 标签：{}\n", tags.join(" ")));
        }
        if !meta.agents.is_empty() {
            out.push_str(&format!("- 协作 Agent：{}\n", meta.agents.join("、")));
        }
        out.push('\n');
    }
    out.push_str("## 里程碑\n\n");
    if meta.milestones.is_empty() {
        out.push_str("_暂无里程碑。可使用 `tenon project milestone` 或桌面端添加。_\n\n");
    } else {
        for m in &meta.milestones {
            let mark = match m.state {
                MilestoneState::Todo => "[ ]",
                MilestoneState::Doing => "[-]",
                MilestoneState::Done => "[x]",
            };
            if m.note.is_empty() {
                out.push_str(&format!("- {mark} **{}** (`{}`)\n", m.title, m.id));
            } else {
                out.push_str(&format!(
                    "- {mark} **{}** (`{}`) — {}\n",
                    m.title, m.id, m.note
                ));
            }
        }
        out.push('\n');
    }
    out.push_str("## 最近进度\n\n");
    if meta.logs.is_empty() {
        out.push_str("_暂无记录。_\n");
    } else {
        for log in meta.logs.iter().take(30) {
            out.push_str(&format!(
                "- **{}** · `{}`：{}\n",
                format_utc(log.timestamp),
                log.agent,
                log.summary
            ));
            if let Some(next) = &log.next_step {
                out.push_str(&format!("  - 下一步：{next}\n"));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn init_register_update_milestone_and_sync_markdown() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("app-data");
        let proj = tmp.path().join("projects/alpha");

        let meta = init(
            &data,
            &proj,
            "Alpha 实验",
            "打通多 Agent 协作闭环",
            vec!["#AI".into(), "rust".into(), "Rust".into()],
        )
        .unwrap();
        assert_eq!(meta.name, "Alpha 实验");
        assert_eq!(meta.tags, vec!["AI", "rust"]);
        assert!(meta_path(&proj).is_file());
        assert!(progress_md_path(&proj).is_file());
        assert!(init(&data, &proj, "dup", "", Vec::new()).is_err());

        let loaded = load(&proj).unwrap();
        assert_eq!(loaded.id, meta.id);

        let updated = update_progress(
            &proj,
            ProgressUpdate {
                agent: "codex".into(),
                summary: "完成数据模型与单测".into(),
                next_step: Some("接入 CLI 子命令".into()),
                status: Some(ProjectStatus::Active),
                goal: None,
                tags: None,
            },
        )
        .unwrap();
        assert_eq!(updated.agents, vec!["codex"]);
        assert_eq!(updated.logs.len(), 2);
        assert_eq!(updated.logs[0].agent, "codex");

        let with_ms = set_milestone(
            &proj,
            Some("m1"),
            "CLI 闭环",
            MilestoneState::Doing,
            Some("含 --json 输出".into()),
        )
        .unwrap();
        assert_eq!(with_ms.milestones.len(), 1);

        let done_ms = set_milestone(&proj, Some("m1"), "", MilestoneState::Done, None).unwrap();
        assert_eq!(done_ms.milestones[0].state, MilestoneState::Done);
        assert_eq!(done_ms.milestones[0].note, "含 --json 输出");

        let md = fs::read_to_string(progress_md_path(&proj)).unwrap();
        assert!(md.contains("# Alpha 实验"));
        assert!(md.contains("- [x] **CLI 闭环** (`m1`) — 含 --json 输出"));
        assert!(md.contains("完成数据模型与单测"));
        assert!(md.contains("下一步：接入 CLI 子命令"));

        let listed = list(&data);
        assert_eq!(listed.len(), 1);
        assert!(listed[0].exists);
        assert!(listed[0].error.is_none());

        let remaining = unregister(&data, &proj).unwrap();
        assert!(remaining.is_empty());
        assert!(meta_path(&proj).is_file());
    }

    #[test]
    fn handles_missing_and_corrupt_projects_gracefully() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("data");
        let missing = tmp.path().join("gone");
        let broken = tmp.path().join("broken");
        fs::create_dir_all(meta_dir(&broken)).unwrap();
        fs::write(meta_path(&broken), "{not json").unwrap();

        save_registry(&data, &[missing, broken]).unwrap();
        let listed = list(&data);
        assert_eq!(listed.len(), 2);
        assert!(!listed[0].exists);
        assert!(listed[0].error.is_some());
        assert!(listed[1].exists);
        assert!(listed[1].error.is_some());
    }

    #[test]
    fn caps_progress_logs_and_formats_utc() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("data");
        let proj = tmp.path().join("cap");
        init(&data, &proj, "cap", "goal", Vec::new()).unwrap();
        for i in 0..105 {
            update_progress(
                &proj,
                ProgressUpdate {
                    agent: "antigravity".into(),
                    summary: format!("step {i}"),
                    next_step: None,
                    status: None,
                    goal: None,
                    tags: None,
                },
            )
            .unwrap();
        }
        let loaded = load(&proj).unwrap();
        assert_eq!(loaded.logs.len(), MAX_LOGS);
        assert_eq!(loaded.logs[0].summary, "step 104");
        assert_eq!(format_utc(0), "1970-01-01 00:00 UTC");
    }
}
