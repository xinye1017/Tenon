import { useEffect, useState } from "react";
import {
  AlertTriangle,
  Check,
  Copy,
  FileCode2,
  FolderOpen,
  History,
  Lock,
  Plus,
  Search,
  Send,
  ShieldAlert,
  Sparkles,
  Square,
  Trash2,
  Wrench,
  X,
} from "lucide-react";
import type {
  AiStateDto,
  HistoryEntryDto,
  ProviderDto,
  QuoteDraft,
} from "../types";
import { api, copyToClipboard, isTauriRuntime, pickFile } from "../api";
import { MarkdownRenderer } from "./MarkdownRenderer";

export function AssistantSidebar({
  ai,
  providers,
  selectedProvider,
  quotes,
  workspaceOpen,
  onSelectProvider,
  onToggleQuoteDoc,
  onRemoveQuote,
  onClearQuotes,
  onAttachVaultSearch,
  onSend,
  onCancel,
  onRespondApproval,
  onNewSession,
  onRefreshProviders,
  onOpenHistory,
  onNotify,
  onClose,
}: {
  ai: AiStateDto;
  providers: ProviderDto[];
  selectedProvider: string;
  quotes: QuoteDraft[];
  workspaceOpen: boolean;
  onSelectProvider: (id: string) => void;
  onToggleQuoteDoc: (id: string) => void;
  onRemoveQuote: (id: string) => void;
  onClearQuotes: () => void;
  onAttachVaultSearch: (query: string) => Promise<void>;
  onSend: (prompt: string, workspaceAccess: boolean) => void;
  onCancel: () => void;
  onRespondApproval: (approve: boolean) => void;
  onNewSession: () => void;
  onRefreshProviders: () => void;
  onOpenHistory: (path: string) => void;
  onNotify: (msg: string) => void;
  onClose: () => void;
}) {
  const [prompt, setPrompt] = useState("");
  const [searchQuery, setSearchQuery] = useState("");
  const [searchingVault, setSearchingVault] = useState(false);
  const [showVaultSearch, setShowVaultSearch] = useState(false);
  const [workspaceAccess, setWorkspaceAccess] = useState(false);
  const [showHistory, setShowHistory] = useState(false);
  const [history, setHistory] = useState<HistoryEntryDto[]>([]);

  const currentProvider =
    providers.find((p) => p.id === selectedProvider) ?? providers[0] ?? null;

  useEffect(() => {
    if (!showHistory || !isTauriRuntime()) return;
    api.aiListHistory().then(setHistory).catch(() => setHistory([]));
  }, [showHistory]);

  const avail = currentProvider?.detection.availability;
  const unavailableHint =
    avail?.state === "not_installed"
      ? avail.hint
      : avail?.state === "unauthenticated"
        ? avail.hint
        : avail?.state === "incompatible" || avail?.state === "misconfigured"
          ? avail.reason
          : null;

  const handleSubmit = () => {
    if (!prompt.trim() || ai.status === "running") return;
    onSend(prompt.trim(), workspaceAccess && workspaceOpen);
    setPrompt("");
  };

  const handleAttachSearch = async () => {
    if (!workspaceOpen || searchingVault) return;
    setSearchingVault(true);
    try {
      await onAttachVaultSearch(searchQuery.trim());
      setShowVaultSearch(false);
      setSearchQuery("");
    } finally {
      setSearchingVault(false);
    }
  };

  return (
    <aside
      className="flex flex-col h-full border-l overflow-hidden"
      style={{
        background: "var(--tenon-panel)",
        borderColor: "var(--tenon-border-subtle)",
      }}
      aria-label="AI 助手侧栏"
    >
      {/* Header */}
      <div
        className="h-10 px-3 shrink-0 border-b flex items-center justify-between gap-2"
        style={{ borderColor: "var(--tenon-border-subtle)" }}
      >
        <div className="flex items-center gap-2 min-w-0">
          <Sparkles size={14} style={{ color: "var(--tenon-accent)" }} />
          <span className="text-[12.5px] font-semibold truncate">AI 助手</span>
          {ai.model && (
            <span className="tenon-badge truncate" style={{ maxWidth: 110 }}>
              {ai.model}
            </span>
          )}
        </div>
        <div className="flex items-center gap-0.5 shrink-0">
          <button
            type="button"
            className="tenon-btn tenon-btn-icon"
            style={{ width: 24, height: 24 }}
            title="新建会话"
            aria-label="新建会话"
            onClick={() => {
              setShowHistory(false);
              onNewSession();
            }}
          >
            <Plus size={14} />
          </button>
          <button
            type="button"
            className="tenon-btn tenon-btn-icon"
            style={{
              width: 24,
              height: 24,
              background: showHistory ? "var(--tenon-surface-active)" : undefined,
            }}
            title="历史会话"
            aria-label="历史会话"
            onClick={() => setShowHistory((v) => !v)}
          >
            <History size={13} />
          </button>
          <button
            type="button"
            className="tenon-btn tenon-btn-icon"
            style={{ width: 24, height: 24 }}
            title="关闭侧栏 (Ctrl+J)"
            aria-label="关闭侧栏"
            onClick={onClose}
          >
            <X size={14} />
          </button>
        </div>
      </div>

      {/* Provider selector */}
      <div
        className="px-3 py-2 border-b flex items-center gap-2 shrink-0"
        style={{ borderColor: "var(--tenon-border-subtle)" }}
      >
        <select
          className="tenon-input flex-1"
          style={{ height: 27, fontSize: 12 }}
          aria-label="选择 AI 提供方"
          value={selectedProvider || currentProvider?.id || ""}
          onChange={(e) => onSelectProvider(e.target.value)}
        >
          {providers.map((p) => (
            <option key={p.id} value={p.id}>
              {p.name}
              {p.detection.version ? ` (${p.detection.version})` : ""}
            </option>
          ))}
        </select>
        {currentProvider?.detection.connection && (
          <span
            className="text-[11px] truncate max-w-[100px]"
            style={{ color: "var(--tenon-muted)" }}
            title={currentProvider.detection.connection}
          >
            {currentProvider.detection.availability.state === "ready" ? "可用" : "待验证"}
          </span>
        )}
      </div>

      {/* History view */}
      {showHistory ? (
        <div className="flex-1 tenon-scroll p-3 flex flex-col gap-1.5">
          <div className="text-[11.5px] font-medium mb-1 px-1" style={{ color: "var(--tenon-muted)" }}>
            历史会话（只读查看，不会自动重发）
          </div>
          {history.length === 0 ? (
            <div className="text-[12.5px] py-8 text-center" style={{ color: "var(--tenon-muted)" }}>
              暂无历史会话
            </div>
          ) : (
            history.map((h) => (
              <button
                key={h.path}
                type="button"
                className="tenon-card px-3 py-2 text-left hover:border-[var(--tenon-accent-border)]"
                onClick={() => {
                  onOpenHistory(h.path);
                  setShowHistory(false);
                }}
              >
                <div className="text-[12.5px] font-medium truncate">{h.preview}</div>
                <div className="text-[11px] truncate mt-0.5" style={{ color: "var(--tenon-muted)" }}>
                  {h.id}
                </div>
              </button>
            ))
          )}
        </div>
      ) : (
        <>
          {/* Conversation stream */}
          <div className="flex-1 tenon-scroll p-3 flex flex-col gap-3 min-h-0">
            {unavailableHint && ai.items.length === 0 && (
              <div
                className="rounded-xl border p-3.5 text-[12.5px] flex flex-col gap-2"
                style={{
                  borderColor: "color-mix(in oklab, var(--tenon-warning) 35%, var(--tenon-border))",
                  background: "color-mix(in oklab, var(--tenon-warning) 7%, var(--tenon-bg))",
                }}
              >
                <div className="font-semibold flex items-center gap-1.5" style={{ color: "var(--tenon-warning)" }}>
                  <AlertTriangle size={14} />
                  {currentProvider?.name} 暂不可用
                </div>
                <p style={{ margin: 0, color: "var(--tenon-muted)" }}>{unavailableHint}</p>
                {currentProvider?.install_command && (
                  <div className="flex items-center gap-1.5">
                    <code
                      className="flex-1 text-[11px] px-2 py-1 rounded truncate"
                      style={{ background: "var(--tenon-code-bg)" }}
                    >
                      {currentProvider.install_command}
                    </code>
                    <button
                      type="button"
                      className="tenon-btn tenon-btn-outline tenon-btn-icon"
                      style={{ width: 24, height: 24 }}
                      title="复制安装命令"
                      aria-label="复制安装命令"
                      onClick={async () => {
                        await copyToClipboard(currentProvider.install_command!);
                        onNotify("已复制安装命令");
                      }}
                    >
                      <Copy size={12} />
                    </button>
                  </div>
                )}
                {currentProvider && isTauriRuntime() && (
                  <button
                    type="button"
                    className="tenon-btn tenon-btn-outline self-start"
                    style={{ height: 26, fontSize: 12 }}
                    onClick={async () => {
                      const path = await pickFile(`选择 ${currentProvider.name} 可执行文件`);
                      if (path) {
                        await api.aiSetExecutable(currentProvider.id, path);
                        onRefreshProviders();
                        onNotify("已更新程序路径");
                      }
                    }}
                  >
                    <FolderOpen size={12} />
                    手动选择程序…
                  </button>
                )}
              </div>
            )}

            {ai.read_only_history && (
              <div className="tenon-badge self-center">
                <Lock size={11} />
                只读历史会话 · 发送消息将创建新会话
              </div>
            )}

            {ai.items.length === 0 && !unavailableHint && (
              <div className="px-3 py-10 text-center flex flex-col items-center gap-2" style={{ color: "var(--tenon-muted)" }}>
                <Sparkles size={20} style={{ opacity: 0.45 }} />
                <div className="text-[13px] font-medium" style={{ color: "var(--tenon-fg)" }}>
                  围绕当前笔记或全库提问
                </div>
                <div className="text-[12px] leading-relaxed max-w-[235px]">
                  选中正文按 Ctrl+L 引用片段，或点击下方「检索库内相关笔记」附带摘要。
                </div>
              </div>
            )}

            {ai.items.map((item, idx) => {
              if (item.type === "user") {
                return (
                  <div key={idx} className="flex flex-col items-end gap-1">
                    {item.context && (
                      <span className="text-[11px] truncate max-w-full" style={{ color: "var(--tenon-muted)" }}>
                        附带：{item.context}
                      </span>
                    )}
                    <div
                      className="rounded-xl px-3 py-2 text-[13px] leading-relaxed max-w-[92%] whitespace-pre-wrap"
                      style={{
                        background: "var(--tenon-accent)",
                        color: "var(--tenon-accent-fg)",
                      }}
                    >
                      {item.text}
                    </div>
                  </div>
                );
              }
              if (item.type === "assistant") {
                return (
                  <div
                    key={idx}
                    className="tenon-card px-3.5 py-2.5 text-[13px]"
                    style={{ background: "var(--tenon-bg)" }}
                  >
                    <MarkdownRenderer
                      compact
                      model={{
                        id: { workspace: "", path: "" },
                        revision: "",
                        plain: false,
                        source: item.text,
                        headings: [],
                        frontmatter: null,
                        blocks: [
                          {
                            type: "paragraph",
                            offset: 0,
                            children: [{ type: "text", value: item.text }],
                          },
                        ],
                        images: {},
                        interactive_truncated: false,
                      }}
                    />
                  </div>
                );
              }
              if (item.type === "tool") {
                return (
                  <div
                    key={idx}
                    className="flex items-center gap-2 text-[11.5px] px-2.5 py-1.5 rounded-lg border"
                    style={{
                      borderColor: "var(--tenon-border-subtle)",
                      background: "var(--tenon-bg)",
                      color: "var(--tenon-muted)",
                    }}
                  >
                    <Wrench size={12} />
                    <span className="truncate flex-1">{item.title}</span>
                    <span>
                      {item.state === "running"
                        ? "执行中"
                        : item.state === "succeeded"
                          ? "完成"
                          : "失败"}
                    </span>
                  </div>
                );
              }
              if (item.type === "approval") {
                return (
                  <div key={idx} className="tenon-badge self-start">
                    <Check size={11} />
                    {item.decision === "Approve" ? "已允许" : "已拒绝"}：{item.title}
                  </div>
                );
              }
              return (
                <div
                  key={idx}
                  className="text-[12px] px-2.5 py-1.5 rounded-lg"
                  style={{
                    background: "var(--tenon-surface-hover)",
                    color: "var(--tenon-muted)",
                  }}
                >
                  {item.text}
                </div>
              );
            })}

            {/* Pending approval card */}
            {ai.pending_approval && (
              <div
                className="rounded-xl border p-3 flex flex-col gap-2"
                style={{
                  borderColor: "var(--tenon-accent-border)",
                  background: "var(--tenon-accent-soft)",
                }}
              >
                <div className="flex items-center gap-1.5 text-[12.5px] font-semibold" style={{ color: "var(--tenon-accent)" }}>
                  <ShieldAlert size={14} />
                  请求审批：{ai.pending_approval.title}
                </div>
                {ai.pending_approval.detail && (
                  <pre
                    className="tenon-scroll text-[11px] rounded p-2"
                    style={{ background: "var(--tenon-bg)", maxHeight: 120, margin: 0 }}
                  >
                    {ai.pending_approval.detail}
                  </pre>
                )}
                <div className="flex items-center gap-2">
                  <button
                    type="button"
                    className="tenon-btn tenon-btn-primary"
                    style={{ height: 27, fontSize: 12 }}
                    onClick={() => onRespondApproval(true)}
                  >
                    允许
                  </button>
                  <button
                    type="button"
                    className="tenon-btn tenon-btn-outline"
                    style={{ height: 27, fontSize: 12 }}
                    onClick={() => onRespondApproval(false)}
                  >
                    拒绝
                  </button>
                </div>
              </div>
            )}
          </div>

          {/* Quote drafts + Vault search context + Composer */}
          <div
            className="p-3 border-t shrink-0 flex flex-col gap-2"
            style={{
              borderColor: "var(--tenon-border-subtle)",
              background: "var(--tenon-bg)",
            }}
          >
            {quotes.length > 0 && (
              <div className="flex flex-col gap-1.5 max-h-36 tenon-scroll">
                <div className="flex items-center justify-between text-[11px]" style={{ color: "var(--tenon-muted)" }}>
                  <span>待发送上下文（{quotes.length} 项）</span>
                  <button type="button" className="hover:underline" onClick={onClearQuotes}>
                    清空
                  </button>
                </div>
                {quotes.map((q) => {
                  const name = q.path.split(/[\\/]/).pop() || q.path;
                  return (
                    <div
                      key={q.id}
                      className="rounded-lg border px-2.5 py-1.5 text-[11.5px] flex flex-col gap-1"
                      style={{
                        borderColor: "var(--tenon-border-subtle)",
                        background: "var(--tenon-panel)",
                      }}
                    >
                      <div className="flex items-center justify-between gap-2">
                        <span className="inline-flex items-center gap-1 min-w-0 font-medium">
                          <FileCode2 size={12} className="shrink-0" />
                          <span className="truncate">{name}</span>
                        </span>
                        <button
                          type="button"
                          onClick={() => onRemoveQuote(q.id)}
                          aria-label="移除引用"
                          className="p-0.5"
                          style={{ color: "var(--tenon-muted)" }}
                        >
                          <Trash2 size={11.5} />
                        </button>
                      </div>
                      <div className="flex items-center justify-between gap-2">
                        <span className="truncate" style={{ color: "var(--tenon-muted)" }}>
                          {q.selection ? `片段 ${q.selection.length} 字` : "仅路径"}
                        </span>
                        {q.documentSource && (
                          <label className="inline-flex items-center gap-1 shrink-0 cursor-pointer">
                            <input
                              type="checkbox"
                              checked={q.includeDocument}
                              onChange={() => onToggleQuoteDoc(q.id)}
                            />
                            附带全文
                          </label>
                        )}
                      </div>
                    </div>
                  );
                })}
              </div>
            )}

            {/* One-click vault full-text context retriever (M-C) */}
            {showVaultSearch ? (
              <form
                className="flex items-center gap-1.5"
                onSubmit={(e) => {
                  e.preventDefault();
                  handleAttachSearch();
                }}
              >
                <input
                  className="tenon-input flex-1"
                  style={{ height: 28, fontSize: 12 }}
                  placeholder="话题关键词（留空带入最近更新）"
                  value={searchQuery}
                  onChange={(e) => setSearchQuery(e.target.value)}
                />
                <button
                  type="submit"
                  className="tenon-btn tenon-btn-primary"
                  style={{ height: 28, fontSize: 12, paddingInline: 9 }}
                  disabled={searchingVault}
                >
                  带入
                </button>
                <button
                  type="button"
                  className="tenon-btn tenon-btn-icon"
                  style={{ width: 26, height: 26 }}
                  onClick={() => setShowVaultSearch(false)}
                  aria-label="取消检索"
                >
                  <X size={12} />
                </button>
              </form>
            ) : (
              <div className="flex items-center justify-between gap-2">
                <button
                  type="button"
                  className="tenon-btn tenon-btn-outline"
                  style={{ height: 26, fontSize: 11.5, paddingInline: 8 }}
                  disabled={!workspaceOpen}
                  onClick={() => setShowVaultSearch(true)}
                  title="通过纯 Rust CJK 全文索引检索相关笔记并附带为上下文"
                >
                  <Search size={12} />
                  检索库内相关笔记
                </button>
                {ai.usage && (
                  <span className="text-[11px] tabular-nums" style={{ color: "var(--tenon-muted)" }}>
                    {ai.usage.total_tokens} tokens
                  </span>
                )}
              </div>
            )}

            <label
              className="flex items-center gap-1.5 text-[11.5px] cursor-pointer select-none"
              style={{ color: "var(--tenon-muted)" }}
            >
              <input
                type="checkbox"
                disabled={!workspaceOpen}
                checked={workspaceAccess && workspaceOpen}
                onChange={(e) => setWorkspaceAccess(e.target.checked)}
              />
              允许读取当前工作区（默认关闭；无写盘能力）
            </label>

            <div className="flex items-end gap-2">
              <textarea
                rows={2}
                className="flex-1 rounded-lg border px-2.5 py-2 text-[13px] resize-none outline-none focus:border-[var(--tenon-accent)]"
                style={{
                  borderColor: "var(--tenon-border)",
                  background: "var(--tenon-panel)",
                  color: "var(--tenon-fg)",
                }}
                placeholder="输入问题…（Ctrl+Enter 发送）"
                value={prompt}
                onChange={(e) => setPrompt(e.target.value)}
                onKeyDown={(e) => {
                  if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
                    e.preventDefault();
                    handleSubmit();
                  }
                }}
              />
              {ai.status === "running" ? (
                <button
                  type="button"
                  className="tenon-btn tenon-btn-danger tenon-btn-icon"
                  style={{ width: 34, height: 34 }}
                  onClick={onCancel}
                  title="停止生成"
                  aria-label="停止生成"
                >
                  <Square size={13} />
                </button>
              ) : (
                <button
                  type="button"
                  className="tenon-btn tenon-btn-primary tenon-btn-icon"
                  style={{ width: 34, height: 34 }}
                  disabled={!prompt.trim()}
                  onClick={handleSubmit}
                  title="发送 (Ctrl+Enter)"
                  aria-label="发送"
                >
                  <Send size={14} />
                </button>
              )}
            </div>
          </div>
        </>
      )}
    </aside>
  );
}
