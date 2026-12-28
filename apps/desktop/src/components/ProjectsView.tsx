import { useState } from "react";
import {
  CheckCircle2,
  Circle,
  Clock,
  FolderGit2,
  FolderOpen,
  FolderPlus,
  Plus,
  RefreshCw,
  Send,
  Trash2,
} from "lucide-react";
import type { MilestoneState, ProjectStatus, ProjectSummary } from "../types";

const STATUS_LABEL: Record<ProjectStatus, { text: string; color: string }> = {
  active: { text: "进行中", color: "var(--tenon-accent)" },
  paused: { text: "已暂停", color: "var(--tenon-warning)" },
  done: { text: "已完成", color: "var(--tenon-success)" },
  archived: { text: "已归档", color: "var(--tenon-muted)" },
};

const NEXT_STATE: Record<MilestoneState, MilestoneState> = {
  todo: "doing",
  doing: "done",
  done: "todo",
};

function formatTime(unixSec: number): string {
  if (!unixSec) return "—";
  const d = new Date(unixSec * 1000);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

export function ProjectsView({
  projects,
  onRefresh,
  onInitProject,
  onRegisterProject,
  onRemoveProject,
  onOpenWorkspace,
  onUpdateProgress,
  onSetMilestone,
}: {
  projects: ProjectSummary[];
  onRefresh: () => void;
  onInitProject: (name: string, goal: string) => void;
  onRegisterProject: () => void;
  onRemoveProject: (root: string) => void;
  onOpenWorkspace: (root: string) => void;
  onUpdateProgress: (
    root: string,
    payload: { agent: string; summary: string; next_step?: string; status?: ProjectStatus },
  ) => Promise<void>;
  onSetMilestone: (
    root: string,
    payload: { id?: string; title: string; state: MilestoneState; note?: string },
  ) => Promise<void>;
}) {
  const [selectedRoot, setSelectedRoot] = useState<string | null>(
    projects[0]?.root ?? null,
  );
  const [newName, setNewName] = useState("");
  const [newGoal, setNewGoal] = useState("");
  const [showCreate, setShowCreate] = useState(false);

  const [agent, setAgent] = useState("user");
  const [summary, setSummary] = useState("");
  const [nextStep, setNextStep] = useState("");
  const [nextStatus, setNextStatus] = useState<ProjectStatus | "">("");

  const [msTitle, setMsTitle] = useState("");
  const [msNote, setMsNote] = useState("");

  const activeProject =
    projects.find((p) => p.root === selectedRoot) ?? projects[0] ?? null;

  return (
    <div className="h-full flex flex-col overflow-hidden">
      <div
        className="px-5 min-h-12 py-2 shrink-0 border-b flex flex-wrap items-center justify-between gap-2"
        style={{ borderColor: "var(--tenon-border-subtle)" }}
      >
        <div className="flex items-center gap-3 min-w-0">
          <h1 className="text-[16px] font-semibold shrink-0" style={{ margin: 0 }}>
            项目空间
          </h1>
          <span className="text-[12px] hidden xl:inline truncate" style={{ color: "var(--tenon-muted)" }}>
            Files First · 元数据存于目录 <code>.tenon/project.json</code> 并自动同步 <code>PROGRESS.md</code>
          </span>
        </div>
        <div className="flex flex-wrap items-center gap-1.5 shrink-0">
          <button
            type="button"
            className="tenon-btn tenon-btn-outline"
            style={{ height: 28, fontSize: 12 }}
            onClick={() => setShowCreate((v) => !v)}
          >
            <FolderPlus size={13} />
            初始化项目
          </button>
          <button
            type="button"
            className="tenon-btn tenon-btn-outline"
            style={{ height: 28, fontSize: 12 }}
            onClick={onRegisterProject}
          >
            <FolderOpen size={13} />
            登记已有目录
          </button>
          <button
            type="button"
            className="tenon-btn tenon-btn-icon"
            style={{ width: 28, height: 28 }}
            title="刷新"
            aria-label="刷新项目列表"
            onClick={onRefresh}
          >
            <RefreshCw size={13.5} />
          </button>
        </div>
      </div>

      {showCreate && (
        <form
          className="px-6 py-3 border-b flex flex-wrap items-center gap-2 shrink-0"
          style={{
            borderColor: "var(--tenon-border-subtle)",
            background: "var(--tenon-panel)",
          }}
          onSubmit={(e) => {
            e.preventDefault();
            onInitProject(newName.trim(), newGoal.trim());
            setNewName("");
            setNewGoal("");
            setShowCreate(false);
          }}
        >
          <input
            className="tenon-input"
            style={{ maxWidth: 200, height: 30, fontSize: 12.5 }}
            placeholder="项目名称（留空取文件夹名）"
            value={newName}
            onChange={(e) => setNewName(e.target.value)}
          />
          <input
            className="tenon-input flex-1"
            style={{ minWidth: 220, height: 30, fontSize: 12.5 }}
            placeholder="一句话项目目标…"
            value={newGoal}
            onChange={(e) => setNewGoal(e.target.value)}
          />
          <button type="submit" className="tenon-btn tenon-btn-primary" style={{ height: 30 }}>
            选择目录并初始化
          </button>
          <button
            type="button"
            className="tenon-btn"
            style={{ height: 30 }}
            onClick={() => setShowCreate(false)}
          >
            取消
          </button>
        </form>
      )}

      <div className="flex-1 flex min-h-0 overflow-hidden">
        {/* Left project list */}
        <aside
          className="w-52 xl:w-64 shrink-0 border-r tenon-scroll p-3 flex flex-col gap-2"
          style={{
            borderColor: "var(--tenon-border-subtle)",
            background: "var(--tenon-panel)",
          }}
        >
          {projects.length === 0 ? (
            <div className="px-3 py-8 text-center text-[12.5px] leading-relaxed" style={{ color: "var(--tenon-muted)" }}>
              <FolderGit2 size={22} className="mx-auto mb-2 opacity-40" />
              <div>还没有登记任何项目空间</div>
              <div className="mt-1 text-[11.5px]">
                也可用 CLI 创建：<code>tenon project init &lt;dir&gt;</code>
              </div>
            </div>
          ) : (
            projects.map((p) => {
              const selected = activeProject?.root === p.root;
              const badge = p.meta ? STATUS_LABEL[p.meta.status] : null;
              const doneMs = p.meta?.milestones.filter((m) => m.state === "done").length ?? 0;
              const totalMs = p.meta?.milestones.length ?? 0;
              return (
                <button
                  key={p.root}
                  type="button"
                  onClick={() => setSelectedRoot(p.root)}
                  className="tenon-card p-3 text-left transition-colors"
                  style={{
                    borderColor: selected ? "var(--tenon-accent-border)" : "var(--tenon-border)",
                    background: selected ? "var(--tenon-bg)" : "transparent",
                  }}
                >
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-[13.5px] font-semibold truncate">
                      {p.meta?.name || p.root.split(/[\\/]/).filter(Boolean).pop() || p.root}
                    </span>
                    {badge && (
                      <span
                        className="text-[10.5px] font-medium px-1.5 py-0.5 rounded-full shrink-0"
                        style={{
                          color: badge.color,
                          background: `color-mix(in oklab, ${badge.color} 12%, var(--tenon-bg))`,
                        }}
                      >
                        {badge.text}
                      </span>
                    )}
                  </div>
                  <div className="text-[11.5px] truncate mt-1" style={{ color: "var(--tenon-muted)" }}>
                    {p.meta?.goal || p.error || p.root}
                  </div>
                  {totalMs > 0 && (
                    <div className="text-[11px] tabular-nums mt-1.5" style={{ color: "var(--tenon-muted)" }}>
                      里程碑 {doneMs} / {totalMs}
                    </div>
                  )}
                </button>
              );
            })
          )}
        </aside>

        {/* Right detail stage */}
        <section className="flex-1 min-w-0 tenon-scroll px-6 py-6">
          {!activeProject ? (
            <div className="h-full flex flex-col items-center justify-center gap-3" style={{ color: "var(--tenon-muted)" }}>
              <FolderGit2 size={26} style={{ opacity: 0.4 }} />
              <div className="text-[13.5px]">初始化或登记一个目录作为项目空间，即可在此与多 Agent 共享进度</div>
              <code className="tenon-badge">tenon project status &lt;dir&gt; --json</code>
            </div>
          ) : !activeProject.meta ? (
            <div className="mx-auto max-w-2xl tenon-card p-6">
              <h2 className="text-[16px] font-semibold" style={{ marginTop: 0 }}>
                无法读取项目元数据
              </h2>
              <p className="text-[13px]" style={{ color: "var(--tenon-muted)" }}>
                路径：{activeProject.root}
              </p>
              <p className="text-[13px]" style={{ color: "var(--tenon-danger)" }}>
                {activeProject.error || "缺少 .tenon/project.json"}
              </p>
              <button
                type="button"
                className="tenon-btn tenon-btn-danger"
                onClick={() => onRemoveProject(activeProject.root)}
              >
                <Trash2 size={13} />
                从列表移除
              </button>
            </div>
          ) : (
            <div className="mx-auto flex flex-col gap-6" style={{ maxWidth: 820 }}>
              {/* Header */}
              <div className="flex flex-wrap items-start justify-between gap-4">
                <div className="min-w-0 flex-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <h2 className="text-[20px] font-bold" style={{ margin: 0 }}>
                      {activeProject.meta.name}
                    </h2>
                    <span
                      className="text-[11.5px] font-medium px-2 py-0.5 rounded-full"
                      style={{
                        color: STATUS_LABEL[activeProject.meta.status].color,
                        background: `color-mix(in oklab, ${STATUS_LABEL[activeProject.meta.status].color} 12%, var(--tenon-bg))`,
                      }}
                    >
                      {STATUS_LABEL[activeProject.meta.status].text}
                    </span>
                  </div>
                  <p className="text-[13.5px] mt-1.5 mb-2" style={{ color: "var(--tenon-fg)" }}>
                    {activeProject.meta.goal || "暂未填写项目目标"}
                  </p>
                  <div className="flex flex-wrap items-center gap-2 text-[11.5px]" style={{ color: "var(--tenon-muted)" }}>
                    <span className="truncate">{activeProject.root}</span>
                    <span>·</span>
                    <span className="tabular-nums">更新 {formatTime(activeProject.meta.updated_at)}</span>
                    {activeProject.meta.agents.length > 0 && (
                      <>
                        <span>·</span>
                        <span>协作：{activeProject.meta.agents.join("、")}</span>
                      </>
                    )}
                  </div>
                  {activeProject.meta.tags.length > 0 && (
                    <div className="flex flex-wrap gap-1.5 mt-2">
                      {activeProject.meta.tags.map((t) => (
                        <span key={t} className="tenon-badge">
                          #{t}
                        </span>
                      ))}
                    </div>
                  )}
                </div>

                <div className="flex items-center gap-1.5 shrink-0">
                  <button
                    type="button"
                    className="tenon-btn tenon-btn-primary"
                    disabled={!activeProject.exists}
                    onClick={() => onOpenWorkspace(activeProject.root)}
                  >
                    <FolderOpen size={13.5} />
                    打开为工作区
                  </button>
                  <button
                    type="button"
                    className="tenon-btn tenon-btn-icon"
                    title="从注册表移除（不删除磁盘文件）"
                    aria-label="从注册表移除"
                    onClick={() => onRemoveProject(activeProject.root)}
                  >
                    <Trash2 size={14} />
                  </button>
                </div>
              </div>

              {/* Milestones */}
              <section className="tenon-card p-4">
                <div className="flex items-center justify-between mb-3">
                  <h3 className="text-[13.5px] font-semibold" style={{ margin: 0 }}>
                    里程碑
                  </h3>
                  <span className="text-[11.5px]" style={{ color: "var(--tenon-muted)" }}>
                    点击状态图标可切换 待办 / 进行中 / 已完成
                  </span>
                </div>
                <div className="flex flex-col gap-2 mb-3">
                  {activeProject.meta.milestones.length === 0 ? (
                    <div className="text-[12.5px] py-2" style={{ color: "var(--tenon-muted)" }}>
                      暂无里程碑
                    </div>
                  ) : (
                    activeProject.meta.milestones.map((m) => (
                      <div
                        key={m.id}
                        className="flex items-start gap-2.5 px-3 py-2 rounded-lg border"
                        style={{
                          borderColor: "var(--tenon-border-subtle)",
                          background: "var(--tenon-bg)",
                        }}
                      >
                        <button
                          type="button"
                          className="mt-0.5 shrink-0"
                          title="切换里程碑状态"
                          onClick={() =>
                            onSetMilestone(activeProject.root, {
                              id: m.id,
                              title: m.title,
                              state: NEXT_STATE[m.state],
                              note: m.note,
                            })
                          }
                        >
                          {m.state === "done" ? (
                            <CheckCircle2 size={16} style={{ color: "var(--tenon-success)" }} />
                          ) : m.state === "doing" ? (
                            <Clock size={16} style={{ color: "var(--tenon-accent)" }} />
                          ) : (
                            <Circle size={16} style={{ color: "var(--tenon-muted)" }} />
                          )}
                        </button>
                        <div className="min-w-0 flex-1">
                          <div className="flex items-center gap-2 text-[13px] font-medium">
                            <span className={m.state === "done" ? "line-through opacity-75" : ""}>
                              {m.title}
                            </span>
                            <code className="text-[11px]" style={{ color: "var(--tenon-muted)" }}>
                              {m.id}
                            </code>
                          </div>
                          {m.note && (
                            <div className="text-[12px] mt-0.5" style={{ color: "var(--tenon-muted)" }}>
                              {m.note}
                            </div>
                          )}
                        </div>
                      </div>
                    ))
                  )}
                </div>

                <form
                  className="flex flex-wrap items-center gap-2 pt-2 border-t"
                  style={{ borderColor: "var(--tenon-border-subtle)" }}
                  onSubmit={async (e) => {
                    e.preventDefault();
                    if (!msTitle.trim()) return;
                    await onSetMilestone(activeProject.root, {
                      title: msTitle.trim(),
                      state: "todo",
                      note: msNote.trim(),
                    });
                    setMsTitle("");
                    setMsNote("");
                  }}
                >
                  <input
                    className="tenon-input flex-1"
                    style={{ minWidth: 160, height: 29, fontSize: 12.5 }}
                    placeholder="新增里程碑标题…"
                    value={msTitle}
                    onChange={(e) => setMsTitle(e.target.value)}
                  />
                  <input
                    className="tenon-input flex-1"
                    style={{ minWidth: 160, height: 29, fontSize: 12.5 }}
                    placeholder="备注（可选）"
                    value={msNote}
                    onChange={(e) => setMsNote(e.target.value)}
                  />
                  <button
                    type="submit"
                    className="tenon-btn tenon-btn-outline"
                    style={{ height: 29, fontSize: 12 }}
                    disabled={!msTitle.trim()}
                  >
                    <Plus size={13} />
                    添加
                  </button>
                </form>
              </section>

              {/* Progress update composer */}
              <section className="tenon-card p-4">
                <h3 className="text-[13.5px] font-semibold mb-3" style={{ marginTop: 0 }}>
                  同步进度（自动更新 <code>PROGRESS.md</code>）
                </h3>
                <form
                  className="flex flex-col gap-2.5"
                  onSubmit={async (e) => {
                    e.preventDefault();
                    if (!summary.trim()) return;
                    await onUpdateProgress(activeProject.root, {
                      agent: agent.trim() || "user",
                      summary: summary.trim(),
                      next_step: nextStep.trim() || undefined,
                      status: nextStatus || undefined,
                    });
                    setSummary("");
                    setNextStep("");
                  }}
                >
                  <div className="flex flex-wrap gap-2">
                    <input
                      className="tenon-input"
                      style={{ width: 140, height: 30, fontSize: 12.5 }}
                      placeholder="记录者 / Agent"
                      value={agent}
                      onChange={(e) => setAgent(e.target.value)}
                    />
                    <select
                      className="tenon-input"
                      style={{ width: 130, height: 30, fontSize: 12.5 }}
                      value={nextStatus}
                      onChange={(e) => setNextStatus(e.target.value as ProjectStatus | "")}
                    >
                      <option value="">保持状态</option>
                      <option value="active">进行中</option>
                      <option value="paused">已暂停</option>
                      <option value="done">已完成</option>
                      <option value="archived">已归档</option>
                    </select>
                    <input
                      className="tenon-input flex-1"
                      style={{ minWidth: 200, height: 30, fontSize: 12.5 }}
                      placeholder="下一步计划（可选）"
                      value={nextStep}
                      onChange={(e) => setNextStep(e.target.value)}
                    />
                  </div>
                  <div className="flex items-center gap-2">
                    <input
                      className="tenon-input flex-1"
                      style={{ height: 32, fontSize: 13 }}
                      placeholder="刚刚完成了什么进展？…"
                      value={summary}
                      onChange={(e) => setSummary(e.target.value)}
                    />
                    <button
                      type="submit"
                      className="tenon-btn tenon-btn-primary"
                      style={{ height: 32 }}
                      disabled={!summary.trim()}
                    >
                      <Send size={13} />
                      提交进度
                    </button>
                  </div>
                </form>
              </section>

              {/* Progress log timeline */}
              <section className="tenon-card p-4">
                <h3 className="text-[13.5px] font-semibold mb-3" style={{ marginTop: 0 }}>
                  最近协作日志
                </h3>
                <div className="flex flex-col gap-3">
                  {activeProject.meta.logs.map((log, i) => (
                    <div
                      key={`${log.timestamp}-${i}`}
                      className="flex flex-col gap-0.5 pb-2.5"
                      style={{
                        borderBottom:
                          i < activeProject.meta!.logs.length - 1
                            ? "1px solid var(--tenon-border-subtle)"
                            : undefined,
                      }}
                    >
                      <div className="flex flex-wrap items-center gap-2 text-[11.5px]" style={{ color: "var(--tenon-muted)" }}>
                        <code className="tenon-badge" style={{ padding: "1px 6px" }}>
                          {log.agent}
                        </code>
                        <span className="tabular-nums">{formatTime(log.timestamp)}</span>
                      </div>
                      <div className="text-[13px] mt-0.5">{log.summary}</div>
                      {log.next_step && (
                        <div className="text-[12px]" style={{ color: "var(--tenon-muted)" }}>
                          下一步：{log.next_step}
                        </div>
                      )}
                    </div>
                  ))}
                </div>
              </section>
            </div>
          )}
        </section>
      </div>
    </div>
  );
}
