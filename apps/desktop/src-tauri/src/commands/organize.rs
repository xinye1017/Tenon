use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_opener::OpenerExt;
use tenon_ai::task;
use tenon_core::{
    organize::{
        Collection, Decision, Evidence, Example, Field, Filter, Guidance, Judgment, LocalRules,
        Metrics, Outcome, Plan, Proposal, Question, Recall, Records, Review, Round, Rule, RuleSet,
        Scope, Store as OrganizeStore, Survey, SuspectedRename, classify, decide, metrics, moves,
        refine,
    },
    workspace::{EntryKind, Workspace},
};

use crate::state::{BatchProgress, SharedState, path_str};

#[derive(Debug, Clone, Serialize)]
pub struct EvidenceDto {
    pub rule: String,
    pub target: String,
    pub field: Field,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum JudgmentDto {
    Suggest {
        target: String,
        evidence: Vec<EvidenceDto>,
    },
    Conflict {
        evidence: Vec<EvidenceDto>,
    },
    Unknown,
}

#[derive(Debug, Clone, Serialize)]
pub struct NoteRowDto {
    pub path: String,
    pub name: String,
    pub headings: Vec<String>,
    pub tags: Vec<String>,
    pub judgment: JudgmentDto,
    pub decision: Option<Decision>,
    pub is_example: bool,
    pub example_reason: Option<String>,
    pub in_collections: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct QuestionDto {
    pub path: String,
    pub name: String,
    pub related_count: usize,
    pub targets: Vec<(String, String)>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FolderOptionDto {
    pub path: String,
    pub name: String,
    pub is_dir: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlanItemDto {
    pub from: String,
    pub to: String,
    pub movable: bool,
    pub problems: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlanDto {
    pub items: Vec<PlanItemDto>,
    pub folders: Vec<String>,
    pub checked: usize,
    pub unread: usize,
    pub skipped_count: usize,
    pub movable_count: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct MoveRecordDto {
    pub plan_id: String,
    pub from: String,
    pub to: String,
    pub is_undo: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct BatchRecordDto {
    pub id: String,
    pub count: usize,
    pub folders: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MovesStateDto {
    pub enabled: bool,
    pub unsupported_reason: Option<String>,
    pub has_pending: bool,
    pub done: Vec<MoveRecordDto>,
    pub batches: Vec<BatchRecordDto>,
    pub batch_running: bool,
    pub batch_progress: Option<BatchProgress>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ReviewChangeDto {
    pub path: String,
    pub before: String,
    pub after: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ReviewDto {
    pub passed: bool,
    pub regressions: Vec<String>,
    pub changed: Vec<ReviewChangeDto>,
    pub new_suggestions: usize,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct MetricsDto {
    pub held_out_count: usize,
    pub recall_hits: usize,
    pub recall_total: usize,
    pub avg_candidates: f64,
    pub accuracy: Option<f64>,
    pub precision: Option<f64>,
    pub coverage: Option<f64>,
    pub abstention: Option<f64>,
    pub false_positive: Option<f64>,
    pub human_review: usize,
    pub elapsed_ms: u64,
    pub rule_version: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct OrganizeSnapshotDto {
    pub ready: bool,
    pub workspace_root: String,
    pub data_dir: String,
    pub scope: Scope,
    pub folders: Vec<FolderOptionDto>,
    pub notes: Vec<NoteRowDto>,
    pub collections: Vec<Collection>,
    pub rules: RuleSet,
    pub rule_version: String,
    pub has_previous_rules: bool,
    pub guidance: String,
    pub has_previous_guidance: bool,
    pub examples: Vec<Example>,
    pub suspected_renames: Vec<SuspectedRename>,
    pub skipped_count: usize,
    pub question: Option<QuestionDto>,
    pub plan: Option<PlanDto>,
    pub moves: MovesStateDto,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ModelPreviewDto {
    pub kind: &'static str,
    pub count: usize,
    pub bytes: usize,
    pub prompt: String,
    pub instructions: String,
    pub note: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RuleInput {
    pub id: String,
    pub field: Field,
    pub all: Vec<String>,
    pub exclude: Vec<String>,
    pub target: String,
}

fn ev_dto(e: &Evidence) -> EvidenceDto {
    EvidenceDto {
        rule: e.rule.clone(),
        target: e.target.clone(),
        field: e.field,
        text: e.text.clone(),
    }
}

fn judgment_dto(j: &Judgment) -> JudgmentDto {
    match j {
        Judgment::Suggest { target, evidence } => JudgmentDto::Suggest {
            target: target.clone(),
            evidence: evidence.iter().map(ev_dto).collect(),
        },
        Judgment::Conflict(evidence) => JudgmentDto::Conflict {
            evidence: evidence.iter().map(ev_dto).collect(),
        },
        Judgment::Unknown => JudgmentDto::Unknown,
    }
}

fn plan_dto(plan: &Plan) -> PlanDto {
    let items: Vec<PlanItemDto> = plan
        .items
        .iter()
        .map(|item| PlanItemDto {
            from: path_str(&item.from),
            to: path_str(&item.to),
            movable: item.is_movable(),
            problems: item.problems.iter().map(|p| p.message.clone()).collect(),
        })
        .collect();
    let movable_count = items.iter().filter(|i| i.movable).count();
    PlanDto {
        items,
        folders: plan.folders.iter().map(|p| path_str(p)).collect(),
        checked: plan.checked,
        unread: plan.unread,
        skipped_count: plan.skipped.len(),
        movable_count,
    }
}

fn list_workspace_folders(workspace: &Workspace) -> Vec<FolderOptionDto> {
    let mut out = Vec::new();
    let mut queue = vec![workspace.root().to_owned()];
    let mut seen = 0;
    while let Some(dir) = queue.pop() {
        if seen > 400 {
            break;
        }
        let Ok(entries) = workspace.list(&dir) else {
            continue;
        };
        for entry in entries {
            if seen > 400 {
                break;
            }
            let rel = entry
                .path
                .strip_prefix(workspace.root())
                .unwrap_or(&entry.path)
                .to_string_lossy()
                .replace('\\', "/");
            match entry.kind {
                EntryKind::Directory => {
                    seen += 1;
                    out.push(FolderOptionDto {
                        path: rel,
                        name: entry.name,
                        is_dir: true,
                    });
                    queue.push(entry.path);
                }
                EntryKind::Markdown if dir == workspace.root() => {
                    seen += 1;
                    out.push(FolderOptionDto {
                        path: rel,
                        name: entry.name,
                        is_dir: false,
                    });
                }
                _ => {}
            }
        }
    }
    out.sort_by(|a, b| match (a.is_dir, b.is_dir) {
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        _ => a.path.cmp(&b.path),
    });
    out
}

fn build_snapshot(shared: &SharedState) -> Result<OrganizeSnapshotDto, String> {
    let guard = shared.0.lock().map_err(|_| "状态锁已损坏")?;
    let ws = guard.workspace.as_ref().ok_or("尚未打开工作区")?;
    let org = &guard.organize;
    let store = org.store.as_ref();
    let rule_version = decide::version(org.policy.rules.current());
    let folders = list_workspace_folders(ws);

    let mut notes: Vec<NoteRowDto> = org
        .index
        .notes
        .iter()
        .filter(|(p, _)| org.scope.allows(p))
        .map(|(path, note)| {
            let decision = org.records.decisions.get(path).cloned();
            let example = org.records.examples.iter().find(|e| &e.path == path);
            let in_collections = org
                .records
                .collections
                .iter()
                .filter(|c| c.contains(path, note, decision.as_ref().map(|d| &d.outcome)))
                .map(|c| c.name.clone())
                .collect();
            NoteRowDto {
                path: path_str(path),
                name: path
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path_str(path)),
                headings: note.headings.iter().map(|h| h.text.clone()).collect(),
                tags: note.tags.iter().map(|t| t.text.clone()).collect(),
                judgment: judgment_dto(org.judgments.get(path)),
                decision,
                is_example: example.is_some(),
                example_reason: example.map(|e| e.reason.clone()),
                in_collections,
            }
        })
        .collect();
    notes.sort_by(|a, b| a.path.cmp(&b.path));

    let round = Round::default();
    let question = round
        .next(
            &org.index,
            &org.records,
            &org.judgments,
            &org.suspected_renames,
        )
        .map(|q: Question| QuestionDto {
            path: path_str(&q.path),
            name: q
                .path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| path_str(&q.path)),
            related_count: q.related.len(),
            targets: org
                .scope
                .targets
                .iter()
                .map(|t| (t.id.clone(), t.name.clone()))
                .collect(),
        });

    let moves = MovesStateDto {
        enabled: org.ledger.enabled,
        unsupported_reason: moves::unsupported(ws),
        has_pending: store.is_some_and(OrganizeStore::has_pending_move),
        done: org
            .ledger
            .done
            .iter()
            .rev()
            .map(|m| MoveRecordDto {
                plan_id: m.plan_id.clone(),
                from: path_str(&m.from),
                to: path_str(&m.to),
                is_undo: m.is_undo(),
            })
            .collect(),
        batches: org
            .ledger
            .batches
            .iter()
            .rev()
            .map(|b| BatchRecordDto {
                id: b.id.clone(),
                count: b.moves.len(),
                folders: b.folders.iter().map(|(p, _)| path_str(p)).collect(),
            })
            .collect(),
        batch_running: org.batch_running,
        batch_progress: org.batch_progress.clone(),
    };

    Ok(OrganizeSnapshotDto {
        ready: org.scope.is_ready(),
        workspace_root: path_str(ws.root()),
        data_dir: store.map(|s| path_str(s.directory())).unwrap_or_default(),
        scope: org.scope.clone(),
        folders,
        notes,
        collections: org.records.collections.clone(),
        rules: org.policy.rules.current().clone(),
        rule_version,
        has_previous_rules: org.policy.rules.previous().is_some(),
        guidance: org.policy.guidance.current().text.clone(),
        has_previous_guidance: org.policy.guidance.previous().is_some(),
        examples: org.records.examples.clone(),
        suspected_renames: org.suspected_renames.clone(),
        skipped_count: org.skipped.len(),
        question,
        plan: org.plan.as_ref().map(plan_dto),
        moves,
        last_error: org.last_error.clone(),
    })
}

fn ensure_loaded(shared: &SharedState) -> Result<(), String> {
    let (data_dir, ws) = {
        let guard = shared.0.lock().map_err(|_| "状态锁已损坏")?;
        (
            guard.data_dir.clone(),
            guard.workspace.clone().ok_or("尚未打开工作区")?,
        )
    };
    let store = OrganizeStore::new(&data_dir, &ws);
    let scope = store.scope().unwrap_or_default();
    let records = store.records().unwrap_or_default();
    let policy = store.policy().unwrap_or_default();
    let index = store.index();
    let ledger = store.ledger().unwrap_or_default();
    let (index, skipped) = if scope.is_ready() {
        let cancel = AtomicBool::new(false);
        if let Some(scanned) =
            tenon_core::organize::Index::scan(&ws, &scope, &index, &cancel, |_| {})
        {
            let _ = store.save_index(&scanned);
            let skip = scanned.skipped.clone();
            (scanned, skip)
        } else {
            (index, Vec::new())
        }
    } else {
        (index, Vec::new())
    };
    let mut judgments = tenon_core::organize::Judgments::default();
    judgments.refresh(&index, policy.rules.current(), &scope);
    let suspected = records.suspected_renames(&index);

    let mut guard = shared.0.lock().map_err(|_| "状态锁已损坏")?;
    guard.organize.store = Some(store);
    guard.organize.scope = scope;
    guard.organize.records = records;
    guard.organize.policy = policy;
    guard.organize.index = index;
    guard.organize.judgments = judgments;
    guard.organize.suspected_renames = suspected;
    guard.organize.skipped = skipped;
    guard.organize.ledger = ledger;
    Ok(())
}

fn refresh_judgments(shared: &SharedState) -> Result<(), String> {
    let mut guard = shared.0.lock().map_err(|_| "状态锁已损坏")?;
    let org = &mut guard.organize;
    org.judgments
        .refresh(&org.index, org.policy.rules.current(), &org.scope);
    org.suspected_renames = org.records.suspected_renames(&org.index);
    Ok(())
}

#[tauri::command]
pub fn org_load(state: State<'_, SharedState>) -> Result<OrganizeSnapshotDto, String> {
    ensure_loaded(state.inner())?;
    build_snapshot(state.inner())
}

#[tauri::command]
pub fn org_rescan(state: State<'_, SharedState>) -> Result<OrganizeSnapshotDto, String> {
    ensure_loaded(state.inner())?;
    build_snapshot(state.inner())
}

#[tauri::command]
pub fn org_save_scope(
    state: State<'_, SharedState>,
    sources: Vec<(String, bool)>,
    targets: Vec<String>,
    new_target: Option<String>,
    excluded: Vec<String>,
) -> Result<OrganizeSnapshotDto, String> {
    let ws = {
        let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        guard.workspace.clone().ok_or("尚未打开工作区")?
    };
    {
        let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        let mut next = Scope {
            revision: guard.organize.scope.revision + 1,
            ..Scope::default()
        };
        for (p, recursive) in sources {
            next.set_source(Path::new(&p), recursive);
        }
        for t in targets {
            next.add_target(Path::new(&t));
        }
        for prev in &guard.organize.scope.targets {
            if prev.new && !next.targets.iter().any(|x| x.path == prev.path) {
                next.targets.push(prev.clone());
            }
        }
        if let Some(new_t) = new_target.filter(|s| !s.trim().is_empty()) {
            next.add_new_target(&ws, &new_t)?;
        }
        next.excluded = excluded.into_iter().map(PathBuf::from).collect();
        let store = guard.organize.store.as_ref().ok_or("整理存储未初始化")?;
        store.save_scope(&next).map_err(|e| e.to_string())?;
        guard.organize.scope = next;
        guard.organize.plan = None;
    }
    ensure_loaded(state.inner())?;
    build_snapshot(state.inner())
}

#[tauri::command]
pub fn org_remove_target(
    state: State<'_, SharedState>,
    target_id: String,
) -> Result<OrganizeSnapshotDto, String> {
    {
        let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        let org = &mut guard.organize;
        org.scope.targets.retain(|t| t.id != target_id);
        org.scope.revision += 1;
        let store = org.store.as_ref().ok_or("整理存储未初始化")?;
        store.save_scope(&org.scope).map_err(|e| e.to_string())?;
        org.plan = None;
    }
    refresh_judgments(state.inner())?;
    build_snapshot(state.inner())
}

#[tauri::command]
pub fn org_confirm(
    state: State<'_, SharedState>,
    path: String,
    target_id: Option<String>,
    learn: bool,
    reason: Option<String>,
) -> Result<OrganizeSnapshotDto, String> {
    let rel = PathBuf::from(&path);
    let outcome = match target_id {
        Some(id) => Outcome::Target(id),
        None => Outcome::Keep,
    };
    {
        let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        let org = &mut guard.organize;
        if !org.records.confirm(&org.index, &rel, outcome) {
            return Err("未在索引中找到该笔记".into());
        }
        if learn {
            org.records
                .learn(&org.index, &rel, reason.as_deref().unwrap_or_default());
        }
        let store = org.store.as_ref().ok_or("整理存储未初始化")?;
        store
            .save_records(&org.records)
            .map_err(|e| e.to_string())?;
        org.plan = None;
    }
    build_snapshot(state.inner())
}

#[tauri::command]
pub fn org_withdraw(
    state: State<'_, SharedState>,
    path: String,
) -> Result<OrganizeSnapshotDto, String> {
    let rel = PathBuf::from(&path);
    {
        let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        let org = &mut guard.organize;
        org.records.withdraw(&rel);
        let store = org.store.as_ref().ok_or("整理存储未初始化")?;
        store
            .save_records(&org.records)
            .map_err(|e| e.to_string())?;
        org.plan = None;
    }
    build_snapshot(state.inner())
}

#[tauri::command]
pub fn org_forget_example(
    state: State<'_, SharedState>,
    path: String,
) -> Result<OrganizeSnapshotDto, String> {
    let rel = PathBuf::from(&path);
    {
        let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        let org = &mut guard.organize;
        org.records.forget_example(&rel);
        let store = org.store.as_ref().ok_or("整理存储未初始化")?;
        store
            .save_records(&org.records)
            .map_err(|e| e.to_string())?;
    }
    build_snapshot(state.inner())
}

#[tauri::command]
pub fn org_save_collection(
    state: State<'_, SharedState>,
    name: String,
    filter: Filter,
) -> Result<OrganizeSnapshotDto, String> {
    if name.trim().is_empty() {
        return Err("集合名称不能为空".into());
    }
    {
        let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        let org = &mut guard.organize;
        if let Some(existing) = org.records.collections.iter_mut().find(|c| c.name == name) {
            existing.filter = filter;
        } else {
            org.records.collections.push(Collection {
                name: name.trim().to_owned(),
                filter,
                ..Collection::default()
            });
        }
        let store = org.store.as_ref().ok_or("整理存储未初始化")?;
        store
            .save_records(&org.records)
            .map_err(|e| e.to_string())?;
    }
    build_snapshot(state.inner())
}

#[tauri::command]
pub fn org_delete_collection(
    state: State<'_, SharedState>,
    name: String,
) -> Result<OrganizeSnapshotDto, String> {
    {
        let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        let org = &mut guard.organize;
        org.records.collections.retain(|c| c.name != name);
        let store = org.store.as_ref().ok_or("整理存储未初始化")?;
        store
            .save_records(&org.records)
            .map_err(|e| e.to_string())?;
    }
    build_snapshot(state.inner())
}

fn fmt_judgment(j: &Judgment, scope: &Scope) -> String {
    match j {
        Judgment::Suggest { target, .. } => scope
            .target(target)
            .map(|t| t.name.clone())
            .unwrap_or_else(|| target.clone()),
        Judgment::Conflict(_) => "冲突".into(),
        Judgment::Unknown => "待判断".into(),
    }
}

fn fmt_outcome(o: &Outcome, scope: &Scope) -> String {
    match o {
        Outcome::Target(id) => scope
            .target(id)
            .map(|t| t.name.clone())
            .unwrap_or_else(|| id.clone()),
        Outcome::Keep => "保留原处".into(),
    }
}

#[tauri::command]
pub fn org_preview_rules(
    state: State<'_, SharedState>,
    rules: Vec<RuleInput>,
) -> Result<ReviewDto, String> {
    let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
    let org = &guard.organize;
    let next: RuleSet = rules
        .into_iter()
        .map(|r| Rule {
            id: r.id,
            field: r.field,
            all: r.all,
            exclude: r.exclude,
            target: r.target,
        })
        .collect();
    next.check()?;
    next.check_targets(org.scope.targets.iter().map(|t| t.id.as_str()))?;
    let proposal = Proposal::withdraw(next, &org.records, org.policy.rules.current(), &org.scope);
    let review = Review::new(
        &org.index,
        &org.records,
        org.policy.rules.current(),
        &proposal,
        &org.scope,
    );
    let regressions: Vec<String> = review
        .regressions
        .iter()
        .map(|r| {
            format!(
                "{}：原确认 {} → 新建议 {}",
                path_str(&r.path),
                fmt_outcome(&r.decided, &org.scope),
                fmt_judgment(&r.judgment, &org.scope)
            )
        })
        .collect();
    let changed: Vec<ReviewChangeDto> = review
        .changes
        .iter()
        .take(50)
        .map(|c| ReviewChangeDto {
            path: path_str(&c.path),
            before: fmt_judgment(&c.before, &org.scope),
            after: fmt_judgment(&c.after, &org.scope),
        })
        .collect();
    Ok(ReviewDto {
        passed: review.is_passed(),
        regressions,
        changed,
        new_suggestions: review.new_suggestions().count(),
        summary: format!(
            "变更 {} 篇，回归 {} 篇，新增建议 {} 篇",
            review.changes.len(),
            review.regressions.len(),
            review.new_suggestions().count()
        ),
    })
}

#[tauri::command]
pub fn org_enable_rules(
    state: State<'_, SharedState>,
    rules: Vec<RuleInput>,
) -> Result<OrganizeSnapshotDto, String> {
    {
        let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        let org = &mut guard.organize;
        let next: RuleSet = rules
            .into_iter()
            .map(|r| Rule {
                id: r.id,
                field: r.field,
                all: r.all,
                exclude: r.exclude,
                target: r.target,
            })
            .collect();
        next.check()?;
        next.check_targets(org.scope.targets.iter().map(|t| t.id.as_str()))?;
        let proposal = Proposal::withdraw(
            next.clone(),
            &org.records,
            org.policy.rules.current(),
            &org.scope,
        );
        let review = Review::new(
            &org.index,
            &org.records,
            org.policy.rules.current(),
            &proposal,
            &org.scope,
        );
        if !review.is_passed() {
            return Err("存在回归冲突，无法启用新规则".into());
        }
        org.policy.enable_rules(next, &org.records);
        let store = org.store.as_ref().ok_or("整理存储未初始化")?;
        store.save_policy(&org.policy).map_err(|e| e.to_string())?;
    }
    refresh_judgments(state.inner())?;
    build_snapshot(state.inner())
}

#[tauri::command]
pub fn org_rollback_rules(state: State<'_, SharedState>) -> Result<OrganizeSnapshotDto, String> {
    {
        let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        let org = &mut guard.organize;
        let prev = org
            .policy
            .rules
            .previous()
            .cloned()
            .ok_or("没有可回退的规则版本")?;
        org.policy.enable_rules(prev, &org.records);
        let store = org.store.as_ref().ok_or("整理存储未初始化")?;
        store.save_policy(&org.policy).map_err(|e| e.to_string())?;
    }
    refresh_judgments(state.inner())?;
    build_snapshot(state.inner())
}

#[tauri::command]
pub fn org_save_guidance(
    state: State<'_, SharedState>,
    text: String,
) -> Result<OrganizeSnapshotDto, String> {
    {
        let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        let org = &mut guard.organize;
        org.policy.guidance.enable(Guidance {
            text,
            provider: "manual".into(),
            checked: String::new(),
        });
        let store = org.store.as_ref().ok_or("整理存储未初始化")?;
        store.save_policy(&org.policy).map_err(|e| e.to_string())?;
    }
    build_snapshot(state.inner())
}

#[tauri::command]
pub fn org_evaluate_metrics(state: State<'_, SharedState>) -> Result<MetricsDto, String> {
    let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
    let org = &guard.organize;
    let rules = org.policy.rules.current();
    let rule_version = decide::version(rules);
    let provider = LocalRules::new(rules);
    let samples = metrics::samples(&org.index, &org.records);
    let recall = Recall::new(&org.scope, rules, &org.records);
    let start = std::time::Instant::now();
    let measured: Metrics = metrics::measure(
        &provider,
        (org.scope.revision, &rule_version),
        &recall,
        &samples,
        None,
    );
    let elapsed_ms = start.elapsed().as_millis() as u64;
    let avg_candidates = if measured.total > 0 {
        measured.recall.offered as f64 / measured.total as f64
    } else {
        0.0
    };
    Ok(MetricsDto {
        held_out_count: measured.total,
        recall_hits: measured.recall.found,
        recall_total: measured.recall.total,
        avg_candidates,
        accuracy: measured.accuracy,
        precision: measured.precision,
        coverage: measured.coverage,
        abstention: measured.abstention,
        false_positive: measured.misfiled,
        human_review: measured.asked,
        elapsed_ms,
        rule_version,
    })
}

#[tauri::command]
pub fn org_build_plan(state: State<'_, SharedState>) -> Result<PlanDto, String> {
    let (ws, index, records, scope, ledger) = {
        let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        let ws = guard.workspace.clone().ok_or("尚未打开工作区")?;
        (
            ws,
            guard.organize.index.clone(),
            guard.organize.records.clone(),
            guard.organize.scope.clone(),
            guard.organize.ledger.clone(),
        )
    };
    let cancel = AtomicBool::new(false);
    let survey = Survey::scan(&ws, |p| scope.allows(p), &cancel).ok_or("链接检查被取消")?;
    let omitted = BTreeSet::new();
    let plan = Plan::new(&ws, &index, &records, &scope, &survey, &omitted, &ledger);
    let dto = plan_dto(&plan);
    let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
    guard.organize.survey = Some(survey);
    guard.organize.plan = Some(plan);
    Ok(dto)
}

#[tauri::command]
pub fn org_set_moves_enabled(
    state: State<'_, SharedState>,
    enabled: bool,
) -> Result<OrganizeSnapshotDto, String> {
    {
        let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        let store = guard.organize.store.as_ref().ok_or("整理存储未初始化")?;
        let ledger = store.allow_moves(enabled).map_err(|e| e.to_string())?;
        guard.organize.ledger = ledger;
    }
    build_snapshot(state.inner())
}

#[tauri::command]
pub fn org_move_single(
    state: State<'_, SharedState>,
    from_path: String,
) -> Result<OrganizeSnapshotDto, String> {
    let (ws, store, plan, survey, records) = {
        let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        let ws = guard.workspace.clone().ok_or("尚未打开工作区")?;
        let store = guard.organize.store.clone().ok_or("整理存储未初始化")?;
        let plan = guard.organize.plan.clone().ok_or("请先生成整理计划")?;
        let survey = guard.organize.survey.clone().ok_or("缺少链接检查快照")?;
        (ws, store, plan, survey, guard.organize.records.clone())
    };
    let target_from = PathBuf::from(&from_path);
    let item = plan
        .items
        .iter()
        .find(|i| i.from == target_from)
        .ok_or("未在计划中找到该笔记")?;
    if !item.is_movable() {
        return Err(item
            .problems
            .first()
            .map(|p| p.message.clone())
            .unwrap_or_else(|| "当前笔记不可安全移动".into()));
    }
    let completed = store
        .move_note(&ws, item, None, &records, &survey)
        .map_err(|e| e.to_string())?;
    let next_ledger = store.finish_move(completed).map_err(|e| e.to_string())?;
    if let Ok(mut guard) = state.0.lock() {
        guard.organize.ledger = next_ledger;
        guard.organize.plan = None;
    }
    ensure_loaded(state.inner())?;
    build_snapshot(state.inner())
}

#[tauri::command]
pub fn org_undo_single(
    state: State<'_, SharedState>,
    plan_id: String,
) -> Result<OrganizeSnapshotDto, String> {
    let (ws, store, ledger) = {
        let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        let ws = guard.workspace.clone().ok_or("尚未打开工作区")?;
        let store = guard.organize.store.clone().ok_or("整理存储未初始化")?;
        (ws, store, guard.organize.ledger.clone())
    };
    let record = ledger
        .done
        .iter()
        .find(|m| m.plan_id == plan_id)
        .cloned()
        .ok_or("未找到移动记录")?;
    let cancel = AtomicBool::new(false);
    let survey = Survey::scan(&ws, |_| true, &cancel).ok_or("扫描取消")?;
    let item = record.undo_item(&ws, &survey).map_err(|e| e.to_string())?;
    let completed = store
        .move_note(&ws, &item, Some(&record), &Records::default(), &survey)
        .map_err(|e| e.to_string())?;
    let next_ledger = store.finish_move(completed).map_err(|e| e.to_string())?;
    if let Ok(mut guard) = state.0.lock() {
        guard.organize.ledger = next_ledger;
        guard.organize.plan = None;
    }
    ensure_loaded(state.inner())?;
    build_snapshot(state.inner())
}

#[tauri::command]
pub fn org_move_batch(app: AppHandle, state: State<'_, SharedState>) -> Result<(), String> {
    let (ws, store, plan, survey, records, cancel) = {
        let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        if guard.organize.batch_running {
            return Err("已有批量移动正在执行".into());
        }
        let ws = guard.workspace.clone().ok_or("尚未打开工作区")?;
        let store = guard.organize.store.clone().ok_or("整理存储未初始化")?;
        let plan = guard.organize.plan.clone().ok_or("请先生成整理计划")?;
        let survey = guard.organize.survey.clone().ok_or("缺少链接检查快照")?;
        let cancel = Arc::new(AtomicBool::new(false));
        guard.organize.batch_cancel = cancel.clone();
        guard.organize.batch_running = true;
        guard.organize.batch_progress = Some(BatchProgress {
            done: 0,
            total: plan.movable().count(),
            current: None,
            stopped: None,
            is_undo: false,
        });
        (
            ws,
            store,
            plan,
            survey,
            guard.organize.records.clone(),
            cancel,
        )
    };
    let total = plan.movable().count();
    let shared = state.inner().clone();
    thread::spawn(move || {
        let result = store.move_batch(&ws, &plan, None, &records, &survey, &cancel, |done| {
            let progress = BatchProgress {
                done,
                total,
                current: None,
                stopped: None,
                is_undo: false,
            };
            if let Ok(mut guard) = shared.0.lock() {
                guard.organize.batch_progress = Some(progress.clone());
            }
            let _ = app.emit("tenon:batch-progress", progress);
        });
        let stopped = match result {
            Ok(settled) => {
                let reason = settled.stopped.clone();
                if let Ok(next_ledger) = store.finish_batch(settled)
                    && let Ok(mut guard) = shared.0.lock()
                {
                    guard.organize.ledger = next_ledger;
                }
                reason
            }
            Err(e) => Some(e.to_string()),
        };
        if let Ok(mut guard) = shared.0.lock() {
            guard.organize.batch_running = false;
            guard.organize.plan = None;
            guard.organize.last_error = stopped.clone();
            if let Some(p) = guard.organize.batch_progress.as_mut() {
                p.stopped = stopped;
            }
        }
        let _ = ensure_loaded(&shared);
        if let Ok(snap) = build_snapshot(&shared) {
            let _ = app.emit("tenon:organize-updated", snap);
        }
    });
    Ok(())
}

#[tauri::command]
pub fn org_cancel_batch(state: State<'_, SharedState>) {
    if let Ok(guard) = state.0.lock() {
        guard.organize.batch_cancel.store(true, Ordering::Relaxed);
    }
}

#[tauri::command]
pub fn org_undo_batch(
    app: AppHandle,
    state: State<'_, SharedState>,
    batch_id: String,
) -> Result<(), String> {
    let (ws, store, ledger, cancel) = {
        let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        if guard.organize.batch_running {
            return Err("已有批量任务正在执行".into());
        }
        let ws = guard.workspace.clone().ok_or("尚未打开工作区")?;
        let store = guard.organize.store.clone().ok_or("整理存储未初始化")?;
        let cancel = Arc::new(AtomicBool::new(false));
        guard.organize.batch_cancel = cancel.clone();
        guard.organize.batch_running = true;
        (ws, store, guard.organize.ledger.clone(), cancel)
    };
    let batch = ledger
        .batches
        .iter()
        .find(|b| b.id == batch_id)
        .cloned()
        .ok_or("未找到批次记录")?;
    let shared = state.inner().clone();
    thread::spawn(move || {
        let survey_cancel = AtomicBool::new(false);
        let result =
            Survey::scan(&ws, |_| true, &survey_cancel).ok_or_else(|| "扫描取消".to_owned());
        let stopped = match result {
            Ok(survey) => {
                let undo_plan = batch.undo_plan(&ws, &survey);
                let total = undo_plan.movable().count();
                match store.move_batch(
                    &ws,
                    &undo_plan,
                    Some(&batch),
                    &Records::default(),
                    &survey,
                    &cancel,
                    |done| {
                        let progress = BatchProgress {
                            done,
                            total,
                            current: None,
                            stopped: None,
                            is_undo: true,
                        };
                        if let Ok(mut guard) = shared.0.lock() {
                            guard.organize.batch_progress = Some(progress.clone());
                        }
                        let _ = app.emit("tenon:batch-progress", progress);
                    },
                ) {
                    Ok(settled) => {
                        let reason = settled.stopped.clone();
                        if let Ok(next_ledger) = store.finish_batch(settled)
                            && let Ok(mut guard) = shared.0.lock()
                        {
                            guard.organize.ledger = next_ledger;
                        }
                        reason
                    }
                    Err(e) => Some(e.to_string()),
                }
            }
            Err(e) => Some(e),
        };
        if let Ok(mut guard) = shared.0.lock() {
            guard.organize.batch_running = false;
            guard.organize.plan = None;
            guard.organize.last_error = stopped;
        }
        let _ = ensure_loaded(&shared);
        if let Ok(snap) = build_snapshot(&shared) {
            let _ = app.emit("tenon:organize-updated", snap);
        }
    });
    Ok(())
}

#[tauri::command]
pub fn org_model_classify_preview(
    state: State<'_, SharedState>,
    paths: Vec<String>,
) -> Result<ModelPreviewDto, String> {
    let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
    let org = &guard.organize;
    let recall = Recall::new(&org.scope, org.policy.rules.current(), &org.records);
    let path_bufs: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
    let req = classify::Request::new(
        &org.index,
        &org.scope,
        &recall,
        &org.policy.guidance.current().text,
        path_bufs.iter().map(PathBuf::as_path),
    );
    let prompt = req.prompt();
    Ok(ModelPreviewDto {
        kind: "classify",
        count: path_bufs.len().min(classify::MAX_ITEMS),
        bytes: prompt.len(),
        prompt,
        instructions: classify::INSTRUCTIONS.to_owned(),
        note: "仅发送授权片段与候选类别 ID，不发送全文或本地路径。".into(),
    })
}

#[tauri::command]
pub fn org_model_refine_preview(state: State<'_, SharedState>) -> Result<ModelPreviewDto, String> {
    let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
    let org = &guard.organize;
    let req = refine::Request::new(
        &org.records,
        org.policy.rules.current(),
        &org.policy.guidance.current().text,
        &org.scope,
    );
    req.check()?;
    let prompt = req.prompt();
    let count = req.paths().count();
    Ok(ModelPreviewDto {
        kind: "refine",
        count,
        bytes: prompt.len(),
        prompt,
        instructions: "只依据提供的学习示例提炼规则草稿 JSON，不访问文件。".into(),
        note: "留出的笔记不会进入提炼请求。".into(),
    })
}

#[tauri::command]
pub fn org_run_model_classify(
    state: State<'_, SharedState>,
    paths: Vec<String>,
) -> Result<String, String> {
    let (provider, data_dir, req) = {
        let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        let chosen = guard.settings.provider.clone();
        let provider = guard
            .providers()
            .into_iter()
            .find(|p| chosen.is_empty() || p.id() == chosen)
            .ok_or("未配置可用 AI 提供方")?;
        let org = &guard.organize;
        let recall = Recall::new(&org.scope, org.policy.rules.current(), &org.records);
        let path_bufs: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
        let req = classify::Request::new(
            &org.index,
            &org.scope,
            &recall,
            &org.policy.guidance.current().text,
            path_bufs.iter().map(PathBuf::as_path),
        );
        (provider, guard.data_dir.clone(), req)
    };
    let prompt = req.prompt();
    let reply = tauri::async_runtime::block_on(task::run(
        provider.as_ref(),
        &data_dir,
        classify::INSTRUCTIONS,
        prompt,
    ))?;
    Ok(reply)
}

#[tauri::command]
pub fn org_export_data(state: State<'_, SharedState>) -> Result<String, String> {
    let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
    let store = guard.organize.store.as_ref().ok_or("整理存储未初始化")?;
    store.export().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn org_clear_data(state: State<'_, SharedState>) -> Result<OrganizeSnapshotDto, String> {
    {
        let mut guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        let store = guard.organize.store.as_ref().ok_or("整理存储未初始化")?;
        store.clear().map_err(|e| e.to_string())?;
        guard.organize.plan = None;
    }
    ensure_loaded(state.inner())?;
    build_snapshot(state.inner())
}

#[tauri::command]
pub fn org_open_data_dir(app: AppHandle, state: State<'_, SharedState>) -> Result<(), String> {
    let dir = {
        let guard = state.0.lock().map_err(|_| "状态锁已损坏")?;
        guard
            .organize
            .store
            .as_ref()
            .map(|s| s.directory().to_owned())
            .unwrap_or_else(|| guard.data_dir.clone())
    };
    let _ = std::fs::create_dir_all(&dir);
    app.opener()
        .reveal_item_in_dir(&dir)
        .map_err(|e| e.to_string())
}
