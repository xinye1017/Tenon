import { useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  BarChart3,
  Check,
  Download,
  FolderOpen,
  FolderSymlink,
  Layers,
  Play,
  Plus,
  RefreshCw,
  RotateCcw,
  ShieldAlert,
  Sparkles,
  Square,
  Trash2,
  Undo2,
  X,
} from "lucide-react";
import type {
  MetricsDto,
  ModelPreviewDto,
  OrganizeSnapshotDto,
  ReviewDto,
  Rule,
} from "../types";
import { api, copyToClipboard } from "../api";

type OrgTab = "notes" | "collections" | "rules" | "plan" | "scope";

function pct(v: number | null): string {
  return v === null ? "—" : `${(v * 100).toFixed(1)}%`;
}

function fieldLabel(f: Rule["field"]) {
  return f === "filename" ? "文件名" : f === "heading" ? "标题" : "标签";
}

export function OrganizeView({
  snapshot,
  onReload,
  onUpdate,
  onOpenNote,
  onNotify,
}: {
  snapshot: OrganizeSnapshotDto | null;
  onReload: () => void;
  onUpdate: (next: OrganizeSnapshotDto) => void;
  onOpenNote: (relPath: string) => void;
  onNotify: (msg: string) => void;
}) {
  const [tab, setTab] = useState<OrgTab>("notes");
  const [showAdvanced, setShowAdvanced] = useState(false);
  const [learnChecked, setLearnChecked] = useState(true);
  const [learnReason, setLearnReason] = useState("");
  const [selectedCollection, setSelectedCollection] = useState<string | null>(null);
  const [newColName, setNewColName] = useState("");
  const [newColOutcome, setNewColOutcome] = useState("undecided");
  const [newColKeyword, setNewColKeyword] = useState("");

  // Rules & metrics state
  const [draftRules, setDraftRules] = useState<Rule[] | null>(null);
  const [review, setReview] = useState<ReviewDto | null>(null);
  const [metrics, setMetrics] = useState<MetricsDto | null>(null);
  const [guidanceDraft, setGuidanceDraft] = useState<string | null>(null);

  // Scope draft
  const [newTargetText, setNewTargetText] = useState("");
  const [selectedSources, setSelectedSources] = useState<Map<string, boolean> | null>(null);
  const [selectedTargets, setSelectedTargets] = useState<Set<string> | null>(null);

  // Model preview modal
  const previewDialogRef = useRef<HTMLDialogElement>(null);
  const [modelPreview, setModelPreview] = useState<ModelPreviewDto | null>(null);

  const targetName = useMemo(() => {
    const map = new Map<string, string>();
    snapshot?.scope.targets.forEach((t) => map.set(t.id, t.name));
    return (id: string) => map.get(id) ?? id;
  }, [snapshot]);

  if (!snapshot) {
    return (
      <div className="h-full flex items-center justify-center p-8" style={{ color: "var(--tenon-muted)" }}>
        正在加载整理数据…
      </div>
    );
  }

  const rules = draftRules ?? snapshot.rules.rules;
  const guidance = guidanceDraft ?? snapshot.guidance;
  const sourcesMap =
    selectedSources ??
    new Map(snapshot.scope.sources.map((s) => [s.path, s.recursive]));
  const targetsSet =
    selectedTargets ??
    new Set(snapshot.scope.targets.filter((t) => !t.new).map((t) => t.path));

  const suggestedNotes = snapshot.notes.filter(
    (n) => !n.decision && n.judgment.kind === "suggest",
  );
  const pendingNotes = snapshot.notes.filter(
    (n) => !n.decision && n.judgment.kind !== "suggest",
  );
  const decidedNotes = snapshot.notes.filter((n) => n.decision !== null);

  const openClassifyPreview = async () => {
    const paths = pendingNotes.slice(0, 20).map((n) => n.path);
    if (paths.length === 0) return;
    try {
      const p = await api.orgModelClassifyPreview(paths);
      setModelPreview(p);
      previewDialogRef.current?.showModal();
    } catch (e) {
      onNotify(String(e));
    }
  };

  const confirmNote = async (
    path: string,
    targetId: string | null,
    useLearn = false,
    reason = "",
  ) => {
    try {
      const next = await api.orgConfirm(path, targetId, useLearn, reason || null);
      onUpdate(next);
      setLearnReason("");
      onNotify(targetId ? `已确认归类至「${targetName(targetId)}」（文件未移动）` : "已标记保留原处");
    } catch (e) {
      onNotify(String(e));
    }
  };

  return (
    <div className="h-full flex flex-col overflow-hidden">
      {/* Sub-header: calm exception-queue default with optional advanced drawer */}
      <div
        className="px-6 min-h-12 py-2 shrink-0 border-b flex flex-wrap items-center justify-between gap-3"
        style={{ borderColor: "var(--tenon-border-subtle)" }}
      >
        <div className="flex items-center gap-3 min-w-0">
          <h1 className="text-[16px] font-semibold" style={{ margin: 0 }}>
            异常队列
          </h1>
          <span className="text-[12px] hidden sm:inline truncate" style={{ color: "var(--tenon-muted)" }}>
            低置信或冲突项在此等待人工确认 · 自动归档执行器将在 M-D 阶段接入
          </span>
        </div>

        <div className="flex flex-wrap items-center gap-2 shrink-0">
          {showAdvanced && (
            <nav
              className="inline-flex items-center p-0.5 rounded-lg border shrink-0"
              style={{
                borderColor: "var(--tenon-border-subtle)",
                background: "var(--tenon-panel)",
              }}
              aria-label="整理高级分区"
            >
              {(
                [
                  ["notes", "队列"],
                  ["collections", "集合"],
                  ["rules", "规则"],
                  ["plan", "移动计划"],
                  ["scope", "范围"],
                ] as [OrgTab, string][]
              ).map(([id, label]) => {
                const active = tab === id;
                return (
                  <button
                    key={id}
                    type="button"
                    onClick={() => setTab(id)}
                    className="px-2.5 h-7 rounded-md text-[12px] font-medium transition-colors"
                    style={{
                      background: active ? "var(--tenon-bg)" : "transparent",
                      color: active ? "var(--tenon-fg)" : "var(--tenon-muted)",
                      boxShadow: active ? "var(--tenon-shadow-sm)" : "none",
                    }}
                  >
                    {label}
                  </button>
                );
              })}
            </nav>
          )}
          <button
            type="button"
            className="tenon-btn tenon-btn-outline"
            style={{ height: 28, fontSize: 12 }}
            onClick={() => {
              if (showAdvanced) {
                setShowAdvanced(false);
                setTab("notes");
              } else {
                setShowAdvanced(true);
              }
            }}
          >
            {showAdvanced ? "收起高级设置" : "展开规则 / 计划 / 范围"}
          </button>
        </div>
      </div>

      {/* Main scroll area */}
      <div className="flex-1 tenon-scroll px-6 py-6">
        <div className="mx-auto" style={{ maxWidth: 900 }}>
          <div
            className="mb-5 px-4 py-2.5 rounded-xl border text-[12.5px] flex flex-wrap items-center justify-between gap-2"
            style={{
              borderColor: "var(--tenon-accent-border)",
              background: "var(--tenon-accent-soft)",
              color: "var(--tenon-fg)",
            }}
          >
            <span>
              分级自动归档政策已获授权（ADR 0012）：后续 M-D 阶段将支持高置信度自动归类与可撤销移动；当前版本仅记录确认结果，低置信项与冲突项汇总在下方异常队列。
            </span>
            <span className="tenon-badge shrink-0">M-D 待实现</span>
          </div>

          {!snapshot.ready && tab !== "scope" && (
            <div
              className="tenon-card p-6 mb-6 flex items-center justify-between gap-4"
              style={{ borderColor: "var(--tenon-accent-border)" }}
            >
              <div>
                <div className="text-[15px] font-semibold">尚未指定整理范围</div>
                <p className="text-[13px] mt-1 mb-0" style={{ color: "var(--tenon-muted)" }}>
                  展开高级设置并选择来源文件夹与目标类别后，异常队列将自动显示需判断的笔记。
                </p>
              </div>
              <button
                type="button"
                className="tenon-btn tenon-btn-primary"
                onClick={() => {
                  setShowAdvanced(true);
                  setTab("scope");
                }}
              >
                配置范围
              </button>
            </div>
          )}

          {snapshot.last_error && (
            <div
              className="mb-4 px-4 py-2.5 rounded-lg border text-[12.5px] flex items-center gap-2"
              style={{
                borderColor: "color-mix(in oklab, var(--tenon-danger) 40%, var(--tenon-border))",
                background: "color-mix(in oklab, var(--tenon-danger) 7%, var(--tenon-bg))",
                color: "var(--tenon-danger)",
              }}
            >
              <AlertTriangle size={14} />
              <span>{snapshot.last_error}</span>
            </div>
          )}

          {/* TAB: NOTES (Exception queue default) */}
          {tab === "notes" && snapshot.ready && (
            <div className="flex flex-col gap-6">
              <div className="flex items-center justify-between">
                <div className="flex items-center gap-2 text-[13px] tabular-nums" style={{ color: "var(--tenon-muted)" }}>
                  <span>共 {snapshot.notes.length} 篇</span>
                  <span>·</span>
                  <span>待复核建议 {suggestedNotes.length}</span>
                  <span>·</span>
                  <span>异常待判 {pendingNotes.length}</span>
                  <span>·</span>
                  <span>已确认 {decidedNotes.length}</span>
                </div>
                <div className="flex items-center gap-2">
                  {pendingNotes.length > 0 && (
                    <button
                      type="button"
                      className="tenon-btn tenon-btn-outline"
                      onClick={openClassifyPreview}
                    >
                      <Sparkles size={13} />
                      请模型判断 {Math.min(20, pendingNotes.length)} 篇…
                    </button>
                  )}
                  <button type="button" className="tenon-btn tenon-btn-outline" onClick={onReload}>
                    <RefreshCw size={13} />
                    重新扫描
                  </button>
                </div>
              </div>

              {/* Focused question card */}
              {snapshot.question && (
                <section
                  className="tenon-card p-5"
                  style={{
                    borderColor: "var(--tenon-accent-border)",
                    background: "var(--tenon-bg)",
                    boxShadow: "var(--tenon-shadow-md)",
                  }}
                >
                  <div className="flex flex-wrap items-center justify-between gap-2 mb-3">
                    <h2 className="text-[15px] font-semibold" style={{ margin: 0 }}>
                      「{snapshot.question.name}」应该归到哪里？
                    </h2>
                    <button
                      type="button"
                      className="tenon-btn"
                      style={{ height: 26, fontSize: 12, color: "var(--tenon-accent)" }}
                      onClick={() => onOpenNote(snapshot.question!.path)}
                    >
                      看原文
                    </button>
                  </div>
                  {snapshot.question.related_count > 0 && (
                    <div className="text-[12px] mb-3" style={{ color: "var(--tenon-muted)" }}>
                      另有 {snapshot.question.related_count} 篇可能相关
                    </div>
                  )}
                  <div className="flex flex-wrap gap-2 mb-3">
                    {snapshot.question.targets.map(([id, name]) => (
                      <button
                        key={id}
                        type="button"
                        className="tenon-btn tenon-btn-outline"
                        onClick={() =>
                          confirmNote(snapshot.question!.path, id, learnChecked, learnReason)
                        }
                      >
                        {name}
                      </button>
                    ))}
                    <button
                      type="button"
                      className="tenon-btn"
                      style={{ color: "var(--tenon-muted)" }}
                      onClick={() =>
                        confirmNote(snapshot.question!.path, null, learnChecked, learnReason)
                      }
                    >
                      保留原处
                    </button>
                  </div>
                  <div className="flex flex-wrap items-center gap-3 pt-2 border-t" style={{ borderColor: "var(--tenon-border-subtle)" }}>
                    <label className="inline-flex items-center gap-1.5 text-[12.5px] cursor-pointer">
                      <input
                        type="checkbox"
                        checked={learnChecked}
                        onChange={(e) => setLearnChecked(e.target.checked)}
                      />
                      同时作为学习示例
                    </label>
                    <input
                      className="tenon-input flex-1"
                      style={{ height: 28, maxWidth: 320, fontSize: 12.5 }}
                      value={learnReason}
                      onChange={(e) => setLearnReason(e.target.value)}
                      placeholder="理由（可留空）"
                    />
                  </div>
                </section>
              )}

              {/* Suggested notes */}
              {suggestedNotes.length > 0 && (
                <section>
                  <h3 className="text-[13px] font-semibold mb-2.5" style={{ marginTop: 0 }}>
                    有建议 <span className="tenon-badge ml-1">{suggestedNotes.length}</span>
                  </h3>
                  <div className="flex flex-col gap-2">
                    {suggestedNotes.map((n) => {
                      const targetId = n.judgment.kind === "suggest" ? n.judgment.target : null;
                      const evidence = n.judgment.kind === "suggest" ? n.judgment.evidence : [];
                      return (
                        <div key={n.path} className="tenon-card px-4 py-3 flex flex-wrap items-center justify-between gap-3">
                          <div className="min-w-0 flex-1">
                            <button
                              type="button"
                              className="text-[14px] font-semibold hover:underline text-left truncate"
                              onClick={() => onOpenNote(n.path)}
                            >
                              {n.name}
                            </button>
                            <div className="text-[12px] truncate mt-0.5" style={{ color: "var(--tenon-muted)" }}>
                              {n.path}
                            </div>
                            {evidence.length > 0 && (
                              <div
                                className="mt-2 inline-flex flex-wrap gap-1.5 px-2.5 py-1 rounded-md text-[11.5px]"
                                style={{ background: "var(--tenon-panel)", color: "var(--tenon-muted)" }}
                              >
                                {evidence.map((ev, idx) => (
                                  <span key={idx}>
                                    {fieldLabel(ev.field)}「{ev.text}」命中 {ev.rule}
                                  </span>
                                ))}
                              </div>
                            )}
                          </div>
                          <div className="flex flex-wrap items-center gap-1.5 shrink-0">
                            {targetId && (
                              <button
                                type="button"
                                className="tenon-btn tenon-btn-primary"
                                style={{ height: 28, fontSize: 12 }}
                                onClick={() => confirmNote(n.path, targetId, false, "")}
                              >
                                <Check size={13} />
                                {targetName(targetId)}
                              </button>
                            )}
                            <button
                              type="button"
                              className="tenon-btn tenon-btn-outline"
                              style={{ height: 28, fontSize: 12 }}
                              onClick={() => confirmNote(n.path, null, false, "")}
                            >
                              保留原处
                            </button>
                          </div>
                        </div>
                      );
                    })}
                  </div>
                </section>
              )}

              {/* Undecided notes */}
              <section>
                <h3 className="text-[13px] font-semibold mb-2.5" style={{ marginTop: 0 }}>
                  待判断 <span className="tenon-badge ml-1">{pendingNotes.length}</span>
                </h3>
                <div className="flex flex-col gap-2">
                  {pendingNotes.map((n) => (
                    <div key={n.path} className="tenon-card px-4 py-3 flex flex-wrap items-center justify-between gap-3">
                      <div className="min-w-0 flex-1">
                        <button
                          type="button"
                          className="text-[14px] font-medium hover:underline text-left truncate"
                          onClick={() => onOpenNote(n.path)}
                        >
                          {n.name}
                        </button>
                        <div className="text-[12px] truncate mt-0.5" style={{ color: "var(--tenon-muted)" }}>
                          {n.path}
                        </div>
                      </div>
                      <div className="flex flex-wrap items-center gap-1.5 shrink-0">
                        {snapshot.scope.targets.map((t) => (
                          <button
                            key={t.id}
                            type="button"
                            className="tenon-btn tenon-btn-outline"
                            style={{ height: 27, fontSize: 12 }}
                            onClick={() => confirmNote(n.path, t.id, false, "")}
                          >
                            {t.name}
                          </button>
                        ))}
                        <button
                          type="button"
                          className="tenon-btn"
                          style={{ height: 27, fontSize: 12, color: "var(--tenon-muted)" }}
                          onClick={() => confirmNote(n.path, null, false, "")}
                        >
                          保留原处
                        </button>
                      </div>
                    </div>
                  ))}
                  {pendingNotes.length === 0 && (
                    <div className="text-[13px] py-4" style={{ color: "var(--tenon-muted)" }}>
                      当前没有待判断的笔记。
                    </div>
                  )}
                </div>
              </section>

              {/* Decided notes */}
              <section>
                <h3 className="text-[13px] font-semibold mb-2.5" style={{ marginTop: 0 }}>
                  已确认 <span className="tenon-badge ml-1">{decidedNotes.length}</span>
                </h3>
                <div className="flex flex-col gap-2">
                  {decidedNotes.map((n) => {
                    const out = n.decision?.outcome;
                    const label =
                      out && out !== "keep"
                        ? targetName(out.target)
                        : "保留原处";
                    return (
                      <div key={n.path} className="tenon-card px-4 py-2.5 flex items-center justify-between gap-3">
                        <div className="min-w-0 flex-1">
                          <div className="flex items-center gap-2">
                            <button
                              type="button"
                              className="text-[13.5px] font-medium hover:underline truncate"
                              onClick={() => onOpenNote(n.path)}
                            >
                              {n.name}
                            </button>
                            <span className="tenon-badge">{label}</span>
                            {n.is_example && <span className="tenon-badge">示例</span>}
                          </div>
                          <div className="text-[11.5px] truncate mt-0.5" style={{ color: "var(--tenon-muted)" }}>
                            {n.path}
                          </div>
                        </div>
                        <button
                          type="button"
                          className="tenon-btn tenon-btn-outline"
                          style={{ height: 26, fontSize: 12 }}
                          onClick={async () => {
                            const next = await api.orgWithdraw(n.path);
                            onUpdate(next);
                          }}
                        >
                          <Undo2 size={12} />
                          撤回
                        </button>
                      </div>
                    );
                  })}
                </div>
              </section>
            </div>
          )}

          {/* TAB: COLLECTIONS */}
          {tab === "collections" && (
            <div className="flex flex-col gap-5">
              <div className="tenon-card p-4 flex flex-wrap items-end gap-3">
                <div className="flex-1 min-w-[160px]">
                  <label className="text-[12px] block mb-1" style={{ color: "var(--tenon-muted)" }}>
                    集合名称
                  </label>
                  <input
                    className="tenon-input"
                    value={newColName}
                    onChange={(e) => setNewColName(e.target.value)}
                    placeholder="例如：网络复习"
                  />
                </div>
                <div className="w-36">
                  <label className="text-[12px] block mb-1" style={{ color: "var(--tenon-muted)" }}>
                    状态筛选
                  </label>
                  <select
                    className="tenon-input"
                    value={newColOutcome}
                    onChange={(e) => setNewColOutcome(e.target.value)}
                  >
                    <option value="undecided">未确认</option>
                    <option value="decided">已确认</option>
                    <option value="keep">保留原处</option>
                  </select>
                </div>
                <div className="flex-1 min-w-[160px]">
                  <label className="text-[12px] block mb-1" style={{ color: "var(--tenon-muted)" }}>
                    关键词
                  </label>
                  <input
                    className="tenon-input"
                    value={newColKeyword}
                    onChange={(e) => setNewColKeyword(e.target.value)}
                    placeholder="可选"
                  />
                </div>
                <button
                  type="button"
                  className="tenon-btn tenon-btn-primary"
                  disabled={!newColName.trim()}
                  onClick={async () => {
                    try {
                      const next = await api.orgSaveCollection(newColName.trim(), {
                        directories: [],
                        tags: [],
                        heading: newColKeyword.trim(),
                        confirmed:
                          newColOutcome === "decided"
                            ? true
                            : newColOutcome === "undecided"
                              ? false
                              : null,
                        targets: [],
                      });
                      onUpdate(next);
                      setNewColName("");
                      setNewColKeyword("");
                    } catch (e) {
                      onNotify(String(e));
                    }
                  }}
                >
                  <Plus size={13} />
                  保存集合
                </button>
              </div>

              <div className="grid gap-3 md:grid-cols-3">
                <div className="flex flex-col gap-2">
                  {snapshot.collections.map((c) => (
                    <div
                      key={c.name}
                      className="tenon-card px-3.5 py-2.5 flex items-center justify-between gap-2 cursor-pointer"
                      style={{
                        borderColor:
                          selectedCollection === c.name
                            ? "var(--tenon-accent-border)"
                            : "var(--tenon-border)",
                        background:
                          selectedCollection === c.name
                            ? "var(--tenon-accent-soft)"
                            : "var(--tenon-card-bg)",
                      }}
                      onClick={() => setSelectedCollection(c.name)}
                    >
                      <span className="inline-flex items-center gap-2 text-[13.5px] font-medium truncate">
                        <Layers size={14} />
                        {c.name}
                      </span>
                      <button
                        type="button"
                        className="tenon-btn tenon-btn-icon"
                        style={{ width: 22, height: 22 }}
                        aria-label={`删除集合 ${c.name}`}
                        onClick={async (e) => {
                          e.stopPropagation();
                          const next = await api.orgDeleteCollection(c.name);
                          onUpdate(next);
                          if (selectedCollection === c.name) setSelectedCollection(null);
                        }}
                      >
                        <Trash2 size={12} />
                      </button>
                    </div>
                  ))}
                  {snapshot.collections.length === 0 && (
                    <div className="text-[12.5px] py-4" style={{ color: "var(--tenon-muted)" }}>
                      还没有保存的集合。
                    </div>
                  )}
                </div>

                <div className="md:col-span-2 flex flex-col gap-2">
                  {snapshot.notes
                    .filter((n) =>
                      selectedCollection ? n.in_collections.includes(selectedCollection) : true,
                    )
                    .map((n) => (
                      <div key={n.path} className="tenon-card px-4 py-2.5 flex items-center justify-between gap-3">
                        <button
                          type="button"
                          className="text-[13.5px] font-medium hover:underline truncate"
                          onClick={() => onOpenNote(n.path)}
                        >
                          {n.name}
                        </button>
                        <div className="flex items-center gap-1 shrink-0">
                          {n.tags.slice(0, 3).map((t) => (
                            <span key={t} className="tenon-badge">
                              #{t}
                            </span>
                          ))}
                        </div>
                      </div>
                    ))}
                </div>
              </div>
            </div>
          )}

          {/* TAB: RULES & METRICS */}
          {tab === "rules" && (
            <div className="flex flex-col gap-6">
              <div className="flex flex-wrap items-center justify-between gap-3">
                <div className="flex items-center gap-2">
                  <span className="text-[13px] font-medium">当前版本</span>
                  <span className="tenon-badge font-mono">{snapshot.rule_version.slice(0, 8)}</span>
                </div>
                <div className="flex flex-wrap items-center gap-2">
                  <button
                    type="button"
                    className="tenon-btn tenon-btn-outline"
                    onClick={async () => {
                      try {
                        const res = await api.orgEvaluateMetrics();
                        setMetrics(res);
                      } catch (e) {
                        onNotify(String(e));
                      }
                    }}
                  >
                    <BarChart3 size={13} />
                    运行回测
                  </button>
                  {snapshot.has_previous_rules && (
                    <button
                      type="button"
                      className="tenon-btn tenon-btn-outline"
                      onClick={async () => {
                        try {
                          const next = await api.orgRollbackRules();
                          onUpdate(next);
                          setDraftRules(null);
                          setReview(null);
                          onNotify("已回退到上一规则版本");
                        } catch (e) {
                          onNotify(String(e));
                        }
                      }}
                    >
                      <RotateCcw size={13} />
                      回退规则
                    </button>
                  )}
                </div>
              </div>

              {/* 6-tile backtest metrics grid */}
              {metrics && (
                <section className="grid gap-3 grid-cols-2 sm:grid-cols-3 lg:grid-cols-6">
                  {[
                    ["准确率", pct(metrics.accuracy)],
                    ["建议正确率", pct(metrics.precision)],
                    ["覆盖率", pct(metrics.coverage)],
                    ["弃权率", pct(metrics.abstention)],
                    ["误归率", pct(metrics.false_positive)],
                    ["待人工判断", String(metrics.human_review)],
                  ].map(([label, val]) => (
                    <div key={label} className="tenon-card p-3.5 text-center">
                      <div className="text-[11.5px]" style={{ color: "var(--tenon-muted)" }}>
                        {label}
                      </div>
                      <div className="text-[19px] font-bold mt-1 tabular-nums">{val}</div>
                    </div>
                  ))}
                  <div
                    className="col-span-full text-[12px] tabular-nums"
                    style={{ color: "var(--tenon-muted)" }}
                  >
                    留出样本 {metrics.held_out_count} 篇 · 候选召回 {metrics.recall_hits}/
                    {metrics.recall_total} · 平均候选 {metrics.avg_candidates.toFixed(1)} · 耗时{" "}
                    {metrics.elapsed_ms} ms
                  </div>
                </section>
              )}

              {/* Rule editor */}
              <section className="tenon-card p-4 flex flex-col gap-3">
                <div className="flex items-center justify-between">
                  <h3 className="text-[14px] font-semibold" style={{ margin: 0 }}>
                    本地匹配规则
                  </h3>
                  <button
                    type="button"
                    className="tenon-btn tenon-btn-outline"
                    style={{ height: 27, fontSize: 12 }}
                    onClick={() => {
                      const target = snapshot.scope.targets[0]?.id ?? "";
                      setDraftRules([
                        ...rules,
                        {
                          id: `r_${Date.now().toString(36).slice(-4)}`,
                          field: "filename",
                          all: ["关键词"],
                          exclude: [],
                          target,
                        },
                      ]);
                    }}
                  >
                    <Plus size={12.5} />
                    添加规则
                  </button>
                </div>

                {rules.length === 0 ? (
                  <div className="text-[13px] py-4 text-center" style={{ color: "var(--tenon-muted)" }}>
                    暂无规则。添加规则后可先预览回归差异再启用。
                  </div>
                ) : (
                  <div className="flex flex-col gap-2">
                    {rules.map((r, i) => (
                      <div
                        key={`${r.id}-${i}`}
                        className="flex flex-wrap items-center gap-2 p-2.5 rounded-lg border"
                        style={{
                          borderColor: "var(--tenon-border-subtle)",
                          background: "var(--tenon-panel)",
                        }}
                      >
                        <input
                          className="tenon-input"
                          style={{ width: 92, height: 28, fontSize: 12 }}
                          value={r.id}
                          aria-label="规则 ID"
                          onChange={(e) => {
                            const next = [...rules];
                            next[i] = { ...r, id: e.target.value };
                            setDraftRules(next);
                          }}
                        />
                        <select
                          className="tenon-input"
                          style={{ width: 88, height: 28, fontSize: 12 }}
                          value={r.field}
                          aria-label="匹配字段"
                          onChange={(e) => {
                            const next = [...rules];
                            next[i] = { ...r, field: e.target.value as Rule["field"] };
                            setDraftRules(next);
                          }}
                        >
                          <option value="filename">文件名</option>
                          <option value="heading">标题</option>
                          <option value="tag">标签</option>
                        </select>
                        <input
                          className="tenon-input flex-1 min-w-[140px]"
                          style={{ height: 28, fontSize: 12 }}
                          value={r.all.join(", ")}
                          placeholder="包含词（逗号分隔）"
                          onChange={(e) => {
                            const next = [...rules];
                            next[i] = {
                              ...r,
                              all: e.target.value
                                .split(/[,，]/)
                                .map((s) => s.trim())
                                .filter(Boolean),
                            };
                            setDraftRules(next);
                          }}
                        />
                        <select
                          className="tenon-input"
                          style={{ width: 124, height: 28, fontSize: 12 }}
                          value={r.target}
                          aria-label="目标类别"
                          onChange={(e) => {
                            const next = [...rules];
                            next[i] = { ...r, target: e.target.value };
                            setDraftRules(next);
                          }}
                        >
                          {snapshot.scope.targets.map((t) => (
                            <option key={t.id} value={t.id}>
                              {t.name}
                            </option>
                          ))}
                        </select>
                        <button
                          type="button"
                          className="tenon-btn tenon-btn-icon"
                          style={{ width: 26, height: 26 }}
                          aria-label="删除规则"
                          onClick={() => setDraftRules(rules.filter((_, idx) => idx !== i))}
                        >
                          <Trash2 size={12.5} />
                        </button>
                      </div>
                    ))}
                  </div>
                )}

                <div className="flex flex-wrap items-center gap-2 pt-2">
                  <button
                    type="button"
                    className="tenon-btn tenon-btn-outline"
                    onClick={async () => {
                      try {
                        const res = await api.orgPreviewRules(rules);
                        setReview(res);
                      } catch (e) {
                        onNotify(String(e));
                      }
                    }}
                  >
                    检查回归差异
                  </button>
                  <button
                    type="button"
                    className="tenon-btn tenon-btn-primary"
                    disabled={!review?.passed}
                    onClick={async () => {
                      try {
                        const next = await api.orgEnableRules(rules);
                        onUpdate(next);
                        setDraftRules(null);
                        setReview(null);
                        onNotify("已启用新规则");
                      } catch (e) {
                        onNotify(String(e));
                      }
                    }}
                  >
                    启用规则
                  </button>
                </div>

                {review && (
                  <div
                    className="rounded-lg border p-3 text-[12.5px]"
                    style={{
                      borderColor: review.passed
                        ? "color-mix(in oklab, var(--tenon-success) 35%, var(--tenon-border))"
                        : "color-mix(in oklab, var(--tenon-danger) 40%, var(--tenon-border))",
                      background: review.passed
                        ? "color-mix(in oklab, var(--tenon-success) 7%, var(--tenon-bg))"
                        : "color-mix(in oklab, var(--tenon-danger) 7%, var(--tenon-bg))",
                    }}
                  >
                    <div className="font-semibold mb-1">{review.summary}</div>
                    {review.regressions.map((line, i) => (
                      <div key={i} style={{ color: "var(--tenon-danger)" }}>
                        {line}
                      </div>
                    ))}
                  </div>
                )}
              </section>

              {/* Guidance editor */}
              <section className="tenon-card p-4 flex flex-col gap-2.5">
                <h3 className="text-[14px] font-semibold" style={{ margin: 0 }}>
                  分类说明（供模型建议参考）
                </h3>
                <textarea
                  rows={3}
                  className="w-full rounded-lg border p-2.5 text-[13px] outline-none focus:border-[var(--tenon-accent)]"
                  style={{
                    borderColor: "var(--tenon-border)",
                    background: "var(--tenon-bg)",
                    color: "var(--tenon-fg)",
                  }}
                  value={guidance}
                  onChange={(e) => setGuidanceDraft(e.target.value)}
                  placeholder="描述你希望如何区分各个目标文件夹…"
                />
                <div className="flex justify-end">
                  <button
                    type="button"
                    className="tenon-btn tenon-btn-primary"
                    disabled={guidanceDraft === null}
                    onClick={async () => {
                      const next = await api.orgSaveGuidance(guidance);
                      onUpdate(next);
                      setGuidanceDraft(null);
                      onNotify("已保存分类说明");
                    }}
                  >
                    保存说明
                  </button>
                </div>
              </section>
            </div>
          )}

          {/* TAB: PLAN & MOVES */}
          {tab === "plan" && (
            <div className="flex flex-col gap-5">
              <div
                className="tenon-card p-4 flex flex-wrap items-center justify-between gap-4"
                style={{
                  borderColor: "color-mix(in oklab, var(--tenon-warning) 38%, var(--tenon-border))",
                  background: "color-mix(in oklab, var(--tenon-warning) 6%, var(--tenon-bg))",
                }}
              >
                <div className="flex items-start gap-2.5 min-w-0 flex-1">
                  <ShieldAlert size={18} className="shrink-0 mt-0.5" style={{ color: "var(--tenon-warning)" }} />
                  <div>
                    <div className="text-[13.5px] font-semibold">受控文件移动安全保护</div>
                    <div className="text-[12px] mt-0.5" style={{ color: "var(--tenon-muted)" }}>
                      {snapshot.moves.unsupported_reason ||
                        "移动前会全库检查引用与目标冲突，确认后才执行；支持单篇或整批撤销。"}
                    </div>
                  </div>
                </div>
                <label className="inline-flex items-center gap-2 text-[12.5px] font-medium shrink-0 cursor-pointer">
                  <input
                    type="checkbox"
                    disabled={Boolean(snapshot.moves.unsupported_reason)}
                    checked={snapshot.moves.enabled}
                    onChange={async (e) => {
                      try {
                        const next = await api.orgSetMovesEnabled(e.target.checked);
                        onUpdate(next);
                      } catch (err) {
                        onNotify(String(err));
                      }
                    }}
                  />
                  允许移动笔记
                </label>
              </div>

              <div className="flex flex-wrap items-center gap-2">
                <button
                  type="button"
                  className="tenon-btn tenon-btn-primary"
                  disabled={!snapshot.ready}
                  onClick={async () => {
                    try {
                      await api.orgBuildPlan();
                      onReload();
                    } catch (e) {
                      onNotify(String(e));
                    }
                  }}
                >
                  <FolderSymlink size={14} />
                  生成整理计划（只读检查）
                </button>
                {snapshot.plan &&
                  snapshot.moves.enabled &&
                  snapshot.plan.movable_count > 0 &&
                  !snapshot.moves.batch_running && (
                    <button
                      type="button"
                      className="tenon-btn tenon-btn-outline"
                      onClick={() => api.orgMoveBatch()}
                    >
                      <Play size={13} />
                      执行整批移动（{snapshot.plan.movable_count} 篇）
                    </button>
                  )}
                {snapshot.moves.batch_running && (
                  <button
                    type="button"
                    className="tenon-btn tenon-btn-danger"
                    onClick={() => api.orgCancelBatch()}
                  >
                    <Square size={12} />
                    停止批次
                  </button>
                )}
              </div>

              {snapshot.moves.batch_progress && (
                <div className="tenon-card p-3.5 text-[12.5px]">
                  <div className="flex items-center justify-between mb-1.5 tabular-nums">
                    <span>
                      {snapshot.moves.batch_progress.is_undo ? "正在撤销" : "正在移动"}：
                      {snapshot.moves.batch_progress.done} / {snapshot.moves.batch_progress.total}
                    </span>
                    {snapshot.moves.batch_progress.stopped && (
                      <span style={{ color: "var(--tenon-warning)" }}>
                        {snapshot.moves.batch_progress.stopped}
                      </span>
                    )}
                  </div>
                  <div
                    className="h-1.5 rounded-full overflow-hidden"
                    style={{ background: "var(--tenon-panel)" }}
                  >
                    <div
                      className="h-full transition-all"
                      style={{
                        background: "var(--tenon-accent)",
                        width: `${Math.round(
                          (snapshot.moves.batch_progress.done /
                            Math.max(1, snapshot.moves.batch_progress.total)) *
                            100,
                        )}%`,
                      }}
                    />
                  </div>
                </div>
              )}

              {snapshot.plan && (
                <div className="flex flex-col gap-2">
                  <div className="text-[12.5px] tabular-nums" style={{ color: "var(--tenon-muted)" }}>
                    已检查 {snapshot.plan.checked} 篇 · 可安全移动 {snapshot.plan.movable_count} 篇 ·
                    将新建文件夹 {snapshot.plan.folders.length} 个
                  </div>
                  {snapshot.plan.items.map((item) => (
                    <div
                      key={item.from}
                      className="tenon-card px-4 py-3 flex flex-wrap items-center justify-between gap-3"
                    >
                      <div className="min-w-0 flex-1">
                        <div className="text-[13px] font-medium truncate">
                          {item.from} → {item.to}
                        </div>
                        {item.problems.length > 0 && (
                          <div className="text-[12px] mt-1" style={{ color: "var(--tenon-danger)" }}>
                            {item.problems.join("；")}
                          </div>
                        )}
                      </div>
                      <button
                        type="button"
                        className="tenon-btn tenon-btn-outline"
                        style={{ height: 27, fontSize: 12 }}
                        disabled={!item.movable || !snapshot.moves.enabled}
                        onClick={async () => {
                          try {
                            const next = await api.orgMoveSingle(item.from);
                            onUpdate(next);
                            onNotify("已移动 1 篇笔记");
                          } catch (e) {
                            onNotify(String(e));
                          }
                        }}
                      >
                        移动此篇
                      </button>
                    </div>
                  ))}
                </div>
              )}

              {/* Undo history */}
              {(snapshot.moves.done.length > 0 || snapshot.moves.batches.length > 0) && (
                <section className="pt-4 border-t flex flex-col gap-2" style={{ borderColor: "var(--tenon-border-subtle)" }}>
                  <h3 className="text-[13px] font-semibold" style={{ margin: 0 }}>
                    可撤销的移动记录
                  </h3>
                  {snapshot.moves.batches.map((b) => (
                    <div key={b.id} className="tenon-card px-4 py-2.5 flex items-center justify-between gap-3">
                      <span className="text-[13px]">整批移动 · {b.count} 篇</span>
                      <button
                        type="button"
                        className="tenon-btn tenon-btn-outline"
                        style={{ height: 26, fontSize: 12 }}
                        onClick={() => api.orgUndoBatch(b.id)}
                      >
                        <Undo2 size={12} />
                        整批撤销
                      </button>
                    </div>
                  ))}
                  {snapshot.moves.done.slice(0, 10).map((m) => (
                    <div key={m.plan_id} className="tenon-card px-4 py-2.5 flex items-center justify-between gap-3">
                      <span className="text-[12.5px] truncate">
                        {m.from} → {m.to}
                      </span>
                      <button
                        type="button"
                        className="tenon-btn tenon-btn-outline"
                        style={{ height: 26, fontSize: 12 }}
                        onClick={async () => {
                          try {
                            const next = await api.orgUndoSingle(m.plan_id);
                            onUpdate(next);
                            onNotify("已撤销移动");
                          } catch (e) {
                            onNotify(String(e));
                          }
                        }}
                      >
                        <Undo2 size={12} />
                        撤销
                      </button>
                    </div>
                  ))}
                </section>
              )}
            </div>
          )}

          {/* TAB: SCOPE */}
          {tab === "scope" && (
            <div className="flex flex-col gap-5">
              <div className="grid gap-4 md:grid-cols-2">
                <section className="tenon-card p-4 flex flex-col gap-2">
                  <h3 className="text-[14px] font-semibold" style={{ margin: 0 }}>
                    来源（读取并分类）
                  </h3>
                  <div className="tenon-scroll flex flex-col gap-1.5" style={{ maxHeight: 280 }}>
                    {snapshot.folders.map((f) => {
                      const checked = sourcesMap.has(f.path);
                      const rec = sourcesMap.get(f.path) ?? true;
                      return (
                        <div
                          key={f.path}
                          className="flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-md hover:bg-[var(--tenon-surface-hover)]"
                        >
                          <label className="inline-flex items-center gap-2 text-[13px] min-w-0 cursor-pointer">
                            <input
                              type="checkbox"
                              checked={checked}
                              onChange={(e) => {
                                const next = new Map(sourcesMap);
                                if (e.target.checked) next.set(f.path, true);
                                else next.delete(f.path);
                                setSelectedSources(next);
                              }}
                            />
                            <span className="truncate">{f.path}</span>
                          </label>
                          {checked && f.is_dir && (
                            <label className="inline-flex items-center gap-1 text-[11.5px] shrink-0" style={{ color: "var(--tenon-muted)" }}>
                              <input
                                type="checkbox"
                                checked={rec}
                                onChange={(e) => {
                                  const next = new Map(sourcesMap);
                                  next.set(f.path, e.target.checked);
                                  setSelectedSources(next);
                                }}
                              />
                              含子目录
                            </label>
                          )}
                        </div>
                      );
                    })}
                  </div>
                </section>

                <section className="tenon-card p-4 flex flex-col gap-2">
                  <h3 className="text-[14px] font-semibold" style={{ margin: 0 }}>
                    目标类别（允许归入）
                  </h3>
                  <div className="tenon-scroll flex flex-col gap-1.5" style={{ maxHeight: 220 }}>
                    {snapshot.folders
                      .filter((f) => f.is_dir)
                      .map((f) => {
                        const checked = targetsSet.has(f.path);
                        return (
                          <label
                            key={f.path}
                            className="inline-flex items-center gap-2 px-2.5 py-1.5 rounded-md text-[13px] cursor-pointer hover:bg-[var(--tenon-surface-hover)]"
                          >
                            <input
                              type="checkbox"
                              checked={checked}
                              onChange={(e) => {
                                const next = new Set(targetsSet);
                                if (e.target.checked) next.add(f.path);
                                else next.delete(f.path);
                                setSelectedTargets(next);
                              }}
                            />
                            <span className="truncate">{f.path}</span>
                          </label>
                        );
                      })}
                  </div>
                  <div className="pt-2 border-t flex items-center gap-2" style={{ borderColor: "var(--tenon-border-subtle)" }}>
                    <input
                      className="tenon-input flex-1"
                      style={{ height: 28, fontSize: 12.5 }}
                      value={newTargetText}
                      onChange={(e) => setNewTargetText(e.target.value)}
                      placeholder="新建目标路径，如 算法/动态规划"
                    />
                  </div>
                </section>
              </div>

              <div className="flex flex-wrap items-center justify-between gap-3">
                <div className="flex flex-wrap items-center gap-2">
                  <button
                    type="button"
                    className="tenon-btn tenon-btn-outline"
                    onClick={() => api.orgOpenDataDir()}
                  >
                    <FolderOpen size={13} />
                    打开整理数据目录
                  </button>
                  <button
                    type="button"
                    className="tenon-btn tenon-btn-outline"
                    onClick={async () => {
                      const json = await api.orgExportData();
                      await copyToClipboard(json);
                      onNotify("已复制整理数据 JSON 到剪贴板");
                    }}
                  >
                    <Download size={13} />
                    复制导出 JSON
                  </button>
                  <button
                    type="button"
                    className="tenon-btn tenon-btn-danger"
                    onClick={async () => {
                      if (!window.confirm("确认清空本工作区的全部整理记录？（不会影响笔记文件）"))
                        return;
                      try {
                        const next = await api.orgClearData();
                        onUpdate(next);
                        onNotify("已清空整理记录");
                      } catch (e) {
                        onNotify(String(e));
                      }
                    }}
                  >
                    <Trash2 size={13} />
                    清空整理数据
                  </button>
                </div>

                <button
                  type="button"
                  className="tenon-btn tenon-btn-primary"
                  onClick={async () => {
                    try {
                      const next = await api.orgSaveScope(
                        Array.from(sourcesMap.entries()),
                        Array.from(targetsSet.values()),
                        newTargetText.trim() || null,
                        snapshot.scope.excluded,
                      );
                      onUpdate(next);
                      setSelectedSources(null);
                      setSelectedTargets(null);
                      setNewTargetText("");
                      setTab("notes");
                      onNotify("已保存整理范围并完成扫描");
                    } catch (e) {
                      onNotify(String(e));
                    }
                  }}
                >
                  保存范围并开始整理
                </button>
              </div>
            </div>
          )}
        </div>
      </div>

      {/* Model classify payload preview modal */}
      <dialog
        ref={previewDialogRef}
        className="tenon-dialog"
        style={{ width: 600 }}
        onClick={(e) => {
          if (e.target === previewDialogRef.current) previewDialogRef.current?.close();
        }}
      >
        {modelPreview && (
          <>
            <div
              className="px-5 py-3.5 border-b flex items-center justify-between"
              style={{ borderColor: "var(--tenon-border-subtle)" }}
            >
              <h2 className="text-[15px] font-semibold" style={{ margin: 0 }}>
                模型发送前核对（{modelPreview.count} 篇 · {(modelPreview.bytes / 1024).toFixed(1)} KiB）
              </h2>
              <button
                type="button"
                className="tenon-btn tenon-btn-icon"
                onClick={() => previewDialogRef.current?.close()}
                aria-label="关闭"
              >
                <X size={15} />
              </button>
            </div>
            <div className="p-5 flex flex-col gap-3">
              <p className="text-[12.5px]" style={{ margin: 0, color: "var(--tenon-muted)" }}>
                {modelPreview.note}
              </p>
              <pre
                className="tenon-scroll rounded-lg border p-3 text-[11.5px] whitespace-pre-wrap"
                style={{
                  borderColor: "var(--tenon-border-subtle)",
                  background: "var(--tenon-code-bg)",
                  maxHeight: 280,
                  margin: 0,
                }}
              >
                {modelPreview.prompt}
              </pre>
            </div>
            <div
              className="px-5 py-3 border-t flex justify-end gap-2"
              style={{ borderColor: "var(--tenon-border-subtle)" }}
            >
              <button
                type="button"
                className="tenon-btn tenon-btn-outline"
                onClick={() => previewDialogRef.current?.close()}
              >
                取消
              </button>
              <button
                type="button"
                className="tenon-btn tenon-btn-primary"
                onClick={async () => {
                  const paths = pendingNotes.slice(0, 20).map((n) => n.path);
                  previewDialogRef.current?.close();
                  try {
                    await api.orgRunModelClassify(paths);
                    onNotify("已完成模型请求");
                    onReload();
                  } catch (e) {
                    onNotify(String(e));
                  }
                }}
              >
                确认发送
              </button>
            </div>
          </>
        )}
      </dialog>
    </div>
  );
}
