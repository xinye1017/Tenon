import { useRef, useState } from "react";
import {
  ArrowUp,
  Check,
  Clock,
  ClipboardPaste,
  Eye,
  EyeOff,
  FileText,
  FolderInput,
  FolderOpen,
  Inbox,
  RefreshCw,
  RotateCcw,
  Search,
  Settings2,
  Trash2,
  Upload,
  X,
} from "lucide-react";
import type {
  CaptureJob,
  CaptureStateDto,
  DocumentModel,
  HomeModule,
  Settings,
} from "../types";
import { MarkdownRenderer } from "./MarkdownRenderer";

function formatRelative(unixSec: number): string {
  const diff = Math.max(0, Math.floor(Date.now() / 1000) - unixSec);
  if (diff < 60) return "刚刚";
  if (diff < 3600) return `${Math.floor(diff / 60)} 分钟前`;
  if (diff < 86400) return `${Math.floor(diff / 3600)} 小时前`;
  return `${Math.floor(diff / 86400)} 天前`;
}

function originLabel(origin: CaptureJob["origin"]): string {
  if (origin === "stored") return "剪贴板 / 文本";
  if ("url" in origin) return origin.url;
  return origin.file;
}

function stateBadge(state: CaptureJob["state"]) {
  switch (state) {
    case "done":
      return { text: "已完成", color: "var(--tenon-success)" };
    case "failed":
      return { text: "失败", color: "var(--tenon-danger)" };
    case "cancelled":
      return { text: "已取消", color: "var(--tenon-muted)" };
    case "extracting":
      return { text: "提取正文中", color: "var(--tenon-accent)" };
    default:
      return { text: "排队中", color: "var(--tenon-warning)" };
  }
}

export function HomeView({
  settings,
  captures,
  missingPaths,
  homeNote,
  canReturnToDoc,
  activeDocName,
  onReturnToDoc,
  onOpenFolder,
  onOpenWorkspace,
  onOpenRecentFile,
  onRemoveRecentWorkspace,
  onRemoveRecentFile,
  onClearRecentWorkspaces,
  onClearRecentFiles,
  onPickInbox,
  onCaptureClipboard,
  onSubmitText,
  onCancelJob,
  onRetryJob,
  onClearFinishedJobs,
  onConfirmSuggestion,
  onRevealPath,
  onOpenPathInWorkspace,
  onUpdateSettings,
  onOpenQuickOpen,
  onDragOverHint,
}: {
  settings: Settings;
  captures: CaptureStateDto;
  missingPaths: Set<string>;
  homeNote: DocumentModel | null;
  canReturnToDoc: boolean;
  activeDocName: string | null;
  onReturnToDoc: () => void;
  onOpenFolder: () => void;
  onOpenWorkspace: (path: string) => void;
  onOpenRecentFile: (workspace: string, relative: string) => void;
  onRemoveRecentWorkspace: (path: string) => void;
  onRemoveRecentFile: (absPath: string) => void;
  onClearRecentWorkspaces: () => void;
  onClearRecentFiles: () => void;
  onPickInbox: () => void;
  onCaptureClipboard: () => void;
  onSubmitText: (text: string) => void;
  onCancelJob: (id: string) => void;
  onRetryJob: (id: string) => void;
  onClearFinishedJobs: () => void;
  onConfirmSuggestion: (jobId: string) => void;
  onRevealPath: (path: string) => void;
  onOpenPathInWorkspace: (path: string) => void;
  onUpdateSettings: (patch: Partial<Settings>) => void;
  onOpenQuickOpen: () => void;
  onDragOverHint?: boolean;
}) {
  const [quickInput, setQuickInput] = useState("");
  const [showCustomize, setShowCustomize] = useState(false);
  const bgDialogRef = useRef<HTMLDialogElement>(null);

  const visibleModules = settings.home_modules;
  const allModules: { id: HomeModule; label: string }[] = [
    { id: "captures", label: "收藏队列" },
    { id: "workspaces", label: "最近工作区" },
    { id: "files", label: "最近阅读" },
  ];

  const toggleModule = (id: HomeModule) => {
    const next = visibleModules.includes(id)
      ? visibleModules.filter((m) => m !== id)
      : [...visibleModules, id];
    onUpdateSettings({ home_modules: next });
  };

  const moveModuleUp = (id: HomeModule) => {
    const idx = visibleModules.indexOf(id);
    if (idx <= 0) return;
    const next = [...visibleModules];
    [next[idx - 1], next[idx]] = [next[idx], next[idx - 1]];
    onUpdateSettings({ home_modules: next });
  };

  const renderModule = (id: HomeModule) => {
    if (id === "captures") {
      const suggestionByJob = new Map(captures.suggestions.map((s) => [s.job_id, s]));
      return (
        <section key="captures" className="mb-7">
          <div className="flex items-center justify-between mb-3">
            <h2 className="text-[13px] font-semibold" style={{ margin: 0, color: "var(--tenon-muted)" }}>
              收藏队列
              {captures.jobs.length > 0 && (
                <span className="ml-2 tenon-badge">{captures.jobs.length}</span>
              )}
            </h2>
            {captures.jobs.some((j) => j.state === "done" || j.state === "cancelled") && (
              <button
                type="button"
                className="tenon-btn"
                style={{ height: 26, fontSize: 12, color: "var(--tenon-muted)" }}
                onClick={onClearFinishedJobs}
              >
                清空已完成
              </button>
            )}
          </div>
          {captures.jobs.length === 0 ? (
            <div
              className="rounded-xl border border-dashed px-4 py-6 text-center text-[13px]"
              style={{ borderColor: "var(--tenon-border)", color: "var(--tenon-muted)" }}
            >
              暂无收藏记录。拖入文件、粘贴文本或网址即可在此跟踪进度。
            </div>
          ) : (
            <div className="flex flex-col gap-2">
              {captures.jobs.slice(0, 12).map((job) => {
                const badge = stateBadge(job.state);
                const suggestion = suggestionByJob.get(job.id);
                const openPath = job.article || job.saved;
                return (
                  <div
                    key={job.id}
                    className="tenon-card px-4 py-3 flex flex-wrap items-center justify-between gap-3"
                  >
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-2 min-w-0">
                        <span className="text-[13.5px] font-medium truncate">{job.name}</span>
                        <span
                          className="text-[11px] font-medium px-2 py-0.5 rounded-full shrink-0"
                          style={{
                            color: badge.color,
                            background: `color-mix(in oklab, ${badge.color} 11%, var(--tenon-bg))`,
                          }}
                        >
                          {badge.text}
                        </span>
                      </div>
                      <div
                        className="text-[12px] truncate mt-0.5"
                        style={{ color: "var(--tenon-muted)" }}
                      >
                        {job.error || originLabel(job.origin)}
                      </div>
                    </div>
                    <div className="flex flex-wrap items-center gap-1.5 shrink-0">
                      {suggestion && (
                        <button
                          type="button"
                          className="tenon-btn tenon-btn-outline"
                          style={{
                            height: 27,
                            fontSize: 12,
                            borderColor: "var(--tenon-accent-border)",
                            color: "var(--tenon-accent)",
                          }}
                          title={`${suggestion.reason} → ${suggestion.target_path}。仅记录归类，不移动文件。`}
                          onClick={() => onConfirmSuggestion(job.id)}
                        >
                          <Check size={12.5} />
                          确认归类 · {suggestion.target_name}
                        </button>
                      )}
                      {job.state === "failed" && (
                        <button
                          type="button"
                          className="tenon-btn tenon-btn-outline"
                          style={{ height: 27, fontSize: 12 }}
                          onClick={() => onRetryJob(job.id)}
                        >
                          <RotateCcw size={12} />
                          重试
                        </button>
                      )}
                      {(job.state === "accepted" ||
                        job.state === "staged" ||
                        job.state === "extracting") && (
                        <button
                          type="button"
                          className="tenon-btn tenon-btn-outline"
                          style={{ height: 27, fontSize: 12 }}
                          onClick={() => onCancelJob(job.id)}
                        >
                          取消
                        </button>
                      )}
                      {openPath && (
                        <>
                          <button
                            type="button"
                            className="tenon-btn"
                            style={{ height: 27, fontSize: 12 }}
                            onClick={() => onOpenPathInWorkspace(openPath)}
                          >
                            打开
                          </button>
                          <button
                            type="button"
                            className="tenon-btn tenon-btn-icon"
                            style={{ width: 27, height: 27 }}
                            title="在文件夹中显示"
                            aria-label="在文件夹中显示"
                            onClick={() => onRevealPath(openPath)}
                          >
                            <FolderInput size={13} />
                          </button>
                        </>
                      )}
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </section>
      );
    }

    if (id === "workspaces") {
      return (
        <section key="workspaces" className="mb-7">
          <div className="flex items-center justify-between mb-3">
            <h2 className="text-[13px] font-semibold" style={{ margin: 0, color: "var(--tenon-muted)" }}>
              最近工作区
            </h2>
            {settings.recent_workspaces.length > 0 && (
              <button
                type="button"
                className="tenon-btn"
                style={{ height: 26, fontSize: 12, color: "var(--tenon-muted)" }}
                onClick={onClearRecentWorkspaces}
              >
                清空记录
              </button>
            )}
          </div>
          {settings.recent_workspaces.length === 0 ? (
            <div
              className="rounded-xl border px-4 py-5 text-[13px] flex items-center justify-between"
              style={{ borderColor: "var(--tenon-border-subtle)", color: "var(--tenon-muted)" }}
            >
              <span>还没有打开过工作区</span>
              <button type="button" className="tenon-btn tenon-btn-outline" onClick={onOpenFolder}>
                <FolderOpen size={14} />
                打开文件夹
              </button>
            </div>
          ) : (
            <div
              className="grid gap-3"
              style={{ gridTemplateColumns: "repeat(auto-fill, minmax(240px, 1fr))" }}
            >
              {settings.recent_workspaces.map((ws) => {
                const name = ws.split(/[\\/]/).filter(Boolean).pop() || ws;
                const missing = missingPaths.has(ws);
                return (
                  <div
                    key={ws}
                    className="tenon-card group relative px-4 py-3.5 transition-colors hover:border-[var(--tenon-accent-border)]"
                    style={{ opacity: missing ? 0.55 : 1 }}
                  >
                    <button
                      type="button"
                      disabled={missing}
                      onClick={() => onOpenWorkspace(ws)}
                      className="w-full text-left flex flex-col gap-1 pr-6"
                    >
                      <span className="flex items-center gap-2 text-[14px] font-semibold truncate">
                        <FolderOpen size={15} style={{ color: "var(--tenon-accent)" }} />
                        <span className="truncate">{name}</span>
                      </span>
                      <span
                        className="text-[11.5px] truncate"
                        style={{ color: "var(--tenon-muted)" }}
                      >
                        {missing ? `路径不存在 · ${ws}` : ws}
                      </span>
                    </button>
                    <button
                      type="button"
                      className="tenon-btn tenon-btn-icon absolute top-2.5 right-2.5 opacity-60 group-hover:opacity-100"
                      style={{ width: 24, height: 24 }}
                      aria-label={`移除 ${name}`}
                      onClick={() => onRemoveRecentWorkspace(ws)}
                    >
                      <X size={13} />
                    </button>
                  </div>
                );
              })}
            </div>
          )}
        </section>
      );
    }

    return (
      <section key="files" className="mb-7">
        <div className="flex items-center justify-between mb-3">
          <h2 className="text-[13px] font-semibold" style={{ margin: 0, color: "var(--tenon-muted)" }}>
            最近阅读
          </h2>
          {settings.recent_files.length > 0 && (
            <button
              type="button"
              className="tenon-btn"
              style={{ height: 26, fontSize: 12, color: "var(--tenon-muted)" }}
              onClick={onClearRecentFiles}
            >
              清空记录
            </button>
          )}
        </div>
        {settings.recent_files.length === 0 ? (
          <div
            className="rounded-xl border px-4 py-5 text-[13px]"
            style={{ borderColor: "var(--tenon-border-subtle)", color: "var(--tenon-muted)" }}
          >
            打开任意 Markdown 笔记后将显示在此处。
          </div>
        ) : (
          <div className="tenon-card overflow-hidden">
            {settings.recent_files.map((file, i) => {
              const sep = file.workspace.includes("\\") ? "\\" : "/";
              const abs = `${file.workspace}${sep}${file.path}`;
              const fileName = file.path.split(/[\\/]/).pop() || file.path;
              const wsName = file.workspace.split(/[\\/]/).filter(Boolean).pop() || file.workspace;
              const missing = missingPaths.has(abs);
              return (
                <div
                  key={abs}
                  className="flex items-center justify-between gap-3 px-4 py-2.5 transition-colors hover:bg-[var(--tenon-surface-hover)]"
                  style={{
                    borderTop: i > 0 ? "1px solid var(--tenon-border-subtle)" : undefined,
                    opacity: missing ? 0.55 : 1,
                  }}
                >
                  <button
                    type="button"
                    disabled={missing}
                    onClick={() => onOpenRecentFile(file.workspace, file.path)}
                    className="flex-1 min-w-0 flex items-center gap-3 text-left"
                  >
                    <FileText size={14} style={{ color: "var(--tenon-muted)" }} />
                    <span className="text-[13.5px] font-medium truncate">{fileName}</span>
                    <span className="text-[12px] truncate hidden sm:inline" style={{ color: "var(--tenon-muted)" }}>
                      {wsName}
                    </span>
                  </button>
                  <div className="flex items-center gap-2 shrink-0">
                    <span className="inline-flex items-center gap-1 text-[11.5px] tabular-nums" style={{ color: "var(--tenon-muted)" }}>
                      <Clock size={11} />
                      {formatRelative(file.opened)}
                    </span>
                    <button
                      type="button"
                      className="tenon-btn tenon-btn-icon"
                      style={{ width: 24, height: 24 }}
                      aria-label={`移除 ${fileName}`}
                      onClick={() => onRemoveRecentFile(abs)}
                    >
                      <X size={12.5} />
                    </button>
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </section>
    );
  };

  return (
    <div className="h-full tenon-scroll relative">
      <div className="mx-auto px-6 py-10" style={{ maxWidth: 860 }}>
        {/* Hero */}
        <header className="flex flex-wrap items-start justify-between gap-4 mb-7">
          <div className="flex items-center gap-3.5">
            <img
              src="/tenon-icon.svg"
              alt="Tenon"
              width={44}
              height={44}
              className="rounded-xl shrink-0"
              style={{ boxShadow: "var(--tenon-shadow-sm)" }}
            />
            <div>
              <h1
                className="text-[24px] font-bold tracking-tight"
                style={{ margin: 0, lineHeight: 1.2 }}
              >
                Tenon · 榫
              </h1>
              <p className="text-[13px] mt-1 mb-0" style={{ color: "var(--tenon-muted)" }}>
                本地优先的 Markdown 知识工作台 · 未授权操作不会改动你的笔记库
              </p>
            </div>
          </div>

          <div className="flex items-center gap-1.5">
            <button
              type="button"
              className="tenon-btn tenon-btn-outline"
              onClick={() => bgDialogRef.current?.showModal()}
            >
              <Settings2 size={14} />
              后台与快捷键
            </button>
            <button
              type="button"
              className="tenon-btn tenon-btn-outline"
              onClick={() => setShowCustomize((v) => !v)}
            >
              调整主页
            </button>
          </div>
        </header>

        {/* Modular customization bar */}
        {showCustomize && (
          <div className="tenon-card p-3.5 mb-6 flex flex-wrap items-center gap-2">
            <span className="text-[12px] font-medium mr-1" style={{ color: "var(--tenon-muted)" }}>
              模块显示与排序：
            </span>
            {allModules.map((m) => {
              const active = visibleModules.includes(m.id);
              const idx = visibleModules.indexOf(m.id);
              return (
                <div
                  key={m.id}
                  className="inline-flex items-center gap-1 px-2 py-1 rounded-lg border text-[12.5px]"
                  style={{
                    borderColor: active ? "var(--tenon-accent-border)" : "var(--tenon-border)",
                    background: active ? "var(--tenon-accent-soft)" : "var(--tenon-bg)",
                  }}
                >
                  <button
                    type="button"
                    className="inline-flex items-center gap-1.5"
                    onClick={() => toggleModule(m.id)}
                  >
                    {active ? <Eye size={13} /> : <EyeOff size={13} />}
                    {m.label}
                  </button>
                  {active && idx > 0 && (
                    <button
                      type="button"
                      className="p-0.5 rounded hover:bg-[var(--tenon-surface-hover)]"
                      title="上移"
                      aria-label={`上移${m.label}`}
                      onClick={() => moveModuleUp(m.id)}
                    >
                      <ArrowUp size={12} />
                    </button>
                  )}
                </div>
              );
            })}
          </div>
        )}

        {/* Quick actions row */}
        <div className="flex flex-wrap items-center gap-2 mb-6">
          {canReturnToDoc && activeDocName && (
            <button type="button" className="tenon-btn tenon-btn-primary" onClick={onReturnToDoc}>
              <FileText size={14} />
              返回 {activeDocName}
            </button>
          )}
          <button type="button" className="tenon-btn tenon-btn-outline" onClick={onOpenFolder}>
            <FolderOpen size={14} />
            打开文件夹
          </button>
          <button type="button" className="tenon-btn tenon-btn-outline" onClick={onOpenQuickOpen}>
            <Search size={14} />
            快速跳转
            <kbd className="text-[11px] ml-1" style={{ color: "var(--tenon-muted)" }}>
              Ctrl+P
            </kbd>
          </button>
        </div>

        {/* Inbox status card */}
        <div className="tenon-card px-5 py-4 mb-5 flex flex-wrap items-center justify-between gap-4">
          <div className="flex items-start gap-3 min-w-0 flex-1">
            <div
              className="w-9 h-9 rounded-lg flex items-center justify-center shrink-0"
              style={{ background: "var(--tenon-accent-soft)", color: "var(--tenon-accent)" }}
            >
              <Inbox size={18} />
            </div>
            <div className="min-w-0">
              <div className="text-[14px] font-semibold">收件箱</div>
              <div className="text-[12.5px] truncate mt-0.5" style={{ color: "var(--tenon-muted)" }}>
                {captures.inbox
                  ? captures.inbox
                  : "收藏的内容会作为普通文件新建在收件箱中。选定之前，Tenon 不写入任何位置。"}
              </div>
            </div>
          </div>
          <div className="flex items-center gap-2 shrink-0">
            {captures.inbox && (
              <button
                type="button"
                className="tenon-btn tenon-btn-icon"
                title="打开收件箱位置"
                aria-label="打开收件箱位置"
                onClick={() => onRevealPath(captures.inbox!)}
              >
                <RefreshCw size={14} />
              </button>
            )}
            <button
              type="button"
              className={captures.inbox ? "tenon-btn tenon-btn-outline" : "tenon-btn tenon-btn-primary"}
              onClick={onPickInbox}
            >
              {captures.inbox ? "更换收件箱…" : "选择收件箱…"}
            </button>
          </div>
        </div>

        {/* Unified capture drop / paste canvas */}
        <div
          className="rounded-xl border border-dashed px-5 py-6 mb-8 text-center transition-colors"
          style={{
            borderColor: onDragOverHint ? "var(--tenon-accent)" : "var(--tenon-border)",
            background: onDragOverHint ? "var(--tenon-accent-soft)" : "var(--tenon-panel)",
          }}
        >
          <div className="flex flex-col items-center gap-2">
            <Upload size={20} style={{ color: "var(--tenon-muted)" }} />
            <div className="text-[13.5px] font-medium">
              把文件、文件夹、文字或网址拖到窗口中的任意位置
            </div>
            <div className="text-[12px]" style={{ color: "var(--tenon-muted)" }}>
              保存的是副本，原文件不变；也可以直接按 Ctrl+V 或输入网址/文本收藏。
            </div>
            <form
              className="w-full max-w-lg flex items-center gap-2 mt-3"
              onSubmit={(e) => {
                e.preventDefault();
                if (!quickInput.trim()) return;
                onSubmitText(quickInput.trim());
                setQuickInput("");
              }}
            >
              <input
                className="tenon-input flex-1"
                value={quickInput}
                onChange={(e) => setQuickInput(e.target.value)}
                placeholder="粘贴网址或输入文本…"
                aria-label="快速收藏输入"
              />
              <button
                type="submit"
                className="tenon-btn tenon-btn-primary"
                disabled={!quickInput.trim()}
              >
                收藏
              </button>
              <button
                type="button"
                className="tenon-btn tenon-btn-outline"
                onClick={onCaptureClipboard}
              >
                <ClipboardPaste size={14} />
                剪贴板
              </button>
            </form>
          </div>
        </div>

        {/* Modular Home sections */}
        {visibleModules.map(renderModule)}

        {/* Optional pinned Markdown home note */}
        {homeNote && (
          <section className="mt-8 pt-6 border-t" style={{ borderColor: "var(--tenon-border-subtle)" }}>
            <div className="flex items-center justify-between mb-3">
              <h2 className="text-[13px] font-semibold" style={{ margin: 0, color: "var(--tenon-muted)" }}>
                主页笔记
              </h2>
              <button
                type="button"
                className="tenon-btn"
                style={{ height: 24, fontSize: 12, color: "var(--tenon-muted)" }}
                onClick={() => onUpdateSettings({ home_note: null })}
              >
                <Trash2 size={12} />
                取消固定
              </button>
            </div>
            <div className="tenon-card p-6">
              <MarkdownRenderer model={homeNote} />
            </div>
          </section>
        )}
      </div>

      {/* Background & Hotkey dialog */}
      <dialog
        ref={bgDialogRef}
        className="tenon-dialog"
        style={{ width: 440 }}
        aria-labelledby="bg-settings-title"
        onClick={(e) => {
          if (e.target === bgDialogRef.current) bgDialogRef.current?.close();
        }}
      >
        <div
          className="px-5 py-3.5 border-b flex items-center justify-between"
          style={{ borderColor: "var(--tenon-border-subtle)" }}
        >
          <h2 id="bg-settings-title" className="text-[15px] font-semibold" style={{ margin: 0 }}>
            后台常驻与全局快捷键
          </h2>
          <button
            type="button"
            className="tenon-btn tenon-btn-icon"
            onClick={() => bgDialogRef.current?.close()}
            aria-label="关闭"
          >
            <X size={15} />
          </button>
        </div>
        <div className="p-5 flex flex-col gap-4">
          <label className="flex items-start gap-3 cursor-pointer">
            <input
              type="checkbox"
              className="mt-1"
              checked={settings.background}
              onChange={(e) => onUpdateSettings({ background: e.target.checked })}
            />
            <div>
              <div className="text-[13.5px] font-medium">关闭窗口时留在系统托盘</div>
              <div className="text-[12px]" style={{ color: "var(--tenon-muted)" }}>
                点击主窗口关闭按钮仅隐藏窗口，可通过托盘图标恢复或彻底退出。
              </div>
            </div>
          </label>
          <label className="flex items-start gap-3 cursor-pointer">
            <input
              type="checkbox"
              className="mt-1"
              checked={settings.hotkey}
              onChange={(e) => onUpdateSettings({ hotkey: e.target.checked })}
            />
            <div>
              <div className="text-[13.5px] font-medium">启用全局快捷键 Ctrl+Alt+Space</div>
              <div className="text-[12px]" style={{ color: "var(--tenon-muted)" }}>
                在其他应用中随时唤出快速收藏小窗。默认关闭，需手动开启。
              </div>
            </div>
          </label>
        </div>
        <div
          className="px-5 py-3 border-t flex justify-end"
          style={{ borderColor: "var(--tenon-border-subtle)" }}
        >
          <button
            type="button"
            className="tenon-btn tenon-btn-primary"
            onClick={() => bgDialogRef.current?.close()}
          >
            完成
          </button>
        </div>
      </dialog>
    </div>
  );
}
