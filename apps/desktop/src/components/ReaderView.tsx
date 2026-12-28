import { useEffect, useRef, useState } from "react";
import {
  ChevronDown,
  ChevronUp,
  Columns2,
  Copy,
  Eye,
  History,
  ListTree,
  MessageSquarePlus,
  Pencil,
  Save,
  Search,
  X,
} from "lucide-react";
import type { DocumentModel, TabItem } from "../types";
import { copyToClipboard } from "../api";
import { MarkdownRenderer } from "./MarkdownRenderer";
import { MarkdownEditor } from "./MarkdownEditor";

export function ReaderView({
  tab,
  previewModel,
  findOpen,
  onToggleFind,
  tocOpen,
  onToggleToc,
  onLinkClick,
  onModeChange,
  onDraftChange,
  onSave,
  onRestorePrevious,
  onQuoteSelection,
  onNotify,
}: {
  tab: TabItem;
  previewModel: DocumentModel | null;
  findOpen: boolean;
  onToggleFind: (open: boolean) => void;
  tocOpen: boolean;
  onToggleToc: () => void;
  onLinkClick: (url: string) => void;
  onModeChange: (mode: TabItem["mode"]) => void;
  onDraftChange: (draft: string) => void;
  onSave: () => void;
  onRestorePrevious: () => void;
  onQuoteSelection: (selection: string) => void;
  onNotify: (msg: string) => void;
}) {
  const scrollRef = useRef<HTMLDivElement>(null);
  const findInputRef = useRef<HTMLInputElement>(null);
  const [findQuery, setFindQuery] = useState("");
  const [composing, setComposing] = useState(false);
  const [matchCount, setMatchCount] = useState(0);
  const [activeMatch, setActiveMatch] = useState(0);
  const [selectionBar, setSelectionBar] = useState<{
    text: string;
    x: number;
    y: number;
  } | null>(null);

  const model = tab.mode === "split" && previewModel ? previewModel : tab.doc.model;

  useEffect(() => {
    if (findOpen) {
      setTimeout(() => findInputRef.current?.focus(), 0);
    } else {
      setFindQuery("");
      setMatchCount(0);
    }
  }, [findOpen]);

  useEffect(() => {
    if (composing || !findQuery.trim()) {
      setMatchCount(0);
      return;
    }
    const source = tab.mode === "read" ? model.source : tab.draft;
    const lowerSource = source.toLowerCase();
    const lowerQ = findQuery.toLowerCase();
    let count = 0;
    let pos = 0;
    while ((pos = lowerSource.indexOf(lowerQ, pos)) !== -1 && count < 500) {
      count++;
      pos += lowerQ.length;
    }
    setMatchCount(count);
    setActiveMatch(count > 0 ? 1 : 0);
  }, [findQuery, composing, model.source, tab.draft, tab.mode]);

  const handleMouseUp = () => {
    const sel = window.getSelection();
    const text = sel?.toString().trim();
    if (!text || !sel || sel.rangeCount === 0 || tab.mode === "edit") {
      setSelectionBar(null);
      return;
    }
    const rect = sel.getRangeAt(0).getBoundingClientRect();
    setSelectionBar({
      text,
      x: Math.max(80, Math.min(window.innerWidth - 220, rect.left + rect.width / 2)),
      y: Math.max(56, rect.top - 42),
    });
  };

  const scrollToHeading = (slug: string) => {
    const target = scrollRef.current?.querySelector(`[id="${CSS.escape(slug)}"]`);
    if (target) {
      target.scrollIntoView({ behavior: "smooth", block: "start" });
    }
  };

  if (tab.doc.is_image && tab.doc.image_data_url) {
    return (
      <div className="h-full flex flex-col items-center justify-center p-8 tenon-scroll">
        <img
          src={tab.doc.image_data_url}
          alt={tab.name}
          className="max-w-full max-h-[82vh] rounded-xl border"
          style={{
            borderColor: "var(--tenon-border)",
            boxShadow: "var(--tenon-shadow-md)",
          }}
        />
        <span className="tenon-badge mt-4">{tab.relative}</span>
      </div>
    );
  }

  return (
    <div className="h-full flex flex-col overflow-hidden relative">
      {/* Compact document mode & action strip */}
      <div
        className="h-9 px-4 shrink-0 border-b flex items-center justify-between gap-3"
        style={{
          borderColor: "var(--tenon-border-subtle)",
          background: "var(--tenon-bg)",
        }}
      >
        <div className="flex items-center gap-1 min-w-0">
          {tab.doc.can_edit && (
            <div
              className="inline-flex items-center p-0.5 rounded-lg border"
              style={{
                borderColor: "var(--tenon-border-subtle)",
                background: "var(--tenon-panel)",
              }}
            >
              {(
                [
                  ["read", "阅读", Eye],
                  ["split", "分栏", Columns2],
                  ["edit", "源码", Pencil],
                ] as const
              ).map(([m, label, Icon]) => {
                const active = tab.mode === m;
                return (
                  <button
                    key={m}
                    type="button"
                    onClick={() => onModeChange(m)}
                    className="inline-flex items-center gap-1 px-2 h-6 rounded-md text-[12px] font-medium transition-colors"
                    style={{
                      background: active ? "var(--tenon-bg)" : "transparent",
                      color: active ? "var(--tenon-fg)" : "var(--tenon-muted)",
                      boxShadow: active ? "var(--tenon-shadow-sm)" : "none",
                    }}
                  >
                    <Icon size={12} />
                    {label}
                  </button>
                );
              })}
            </div>
          )}
          {tab.dirty && (
            <span
              className="ml-2 text-[11.5px] font-medium px-2 py-0.5 rounded-full"
              style={{
                color: "var(--tenon-warning)",
                background: "color-mix(in oklab, var(--tenon-warning) 12%, var(--tenon-bg))",
              }}
            >
              未保存
            </span>
          )}
        </div>

        <div className="flex items-center gap-1 shrink-0">
          {tab.mode !== "read" && (
            <>
              <button
                type="button"
                className="tenon-btn tenon-btn-outline"
                style={{ height: 26, fontSize: 12 }}
                onClick={onRestorePrevious}
                title="将上一个保存版本载入草稿（不会自动覆盖磁盘）"
              >
                <History size={12.5} />
                恢复上一版
              </button>
              <button
                type="button"
                className="tenon-btn tenon-btn-primary"
                style={{ height: 26, fontSize: 12 }}
                disabled={!tab.dirty}
                onClick={onSave}
              >
                <Save size={12.5} />
                保存
              </button>
            </>
          )}
          <button
            type="button"
            className="tenon-btn tenon-btn-icon"
            style={{ width: 26, height: 26 }}
            title="文档内查找 (Ctrl+F)"
            aria-label="文档内查找"
            onClick={() => onToggleFind(!findOpen)}
          >
            <Search size={13.5} />
          </button>
          <button
            type="button"
            className="tenon-btn tenon-btn-icon"
            style={{
              width: 26,
              height: 26,
              background: tocOpen ? "var(--tenon-surface-active)" : undefined,
              color: tocOpen ? "var(--tenon-accent)" : undefined,
            }}
            title="目录"
            aria-label="切换目录"
            onClick={onToggleToc}
          >
            <ListTree size={14} />
          </button>
        </div>
      </div>

      {/* Find bar with IME composition guard */}
      {findOpen && (
        <div
          className="px-4 py-1.5 border-b flex items-center gap-2 shrink-0"
          style={{
            borderColor: "var(--tenon-border-subtle)",
            background: "var(--tenon-panel)",
          }}
        >
          <Search size={13.5} style={{ color: "var(--tenon-muted)" }} />
          <input
            ref={findInputRef}
            className="tenon-input"
            style={{ height: 26, maxWidth: 260, fontSize: 12.5 }}
            value={findQuery}
            placeholder="在文档中查找…"
            onCompositionStart={() => setComposing(true)}
            onCompositionEnd={() => setComposing(false)}
            onChange={(e) => setFindQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape") onToggleFind(false);
              if (e.key === "Enter" && matchCount > 0) {
                setActiveMatch((m) => (e.shiftKey ? (m > 1 ? m - 1 : matchCount) : m < matchCount ? m + 1 : 1));
              }
            }}
          />
          {!composing && findQuery && (
            <span className="text-[12px] tabular-nums" style={{ color: "var(--tenon-muted)" }}>
              {matchCount === 0 ? "无结果" : `${activeMatch} / ${matchCount}`}
            </span>
          )}
          <div className="flex items-center gap-0.5 ml-auto">
            <button
              type="button"
              className="tenon-btn tenon-btn-icon"
              style={{ width: 24, height: 24 }}
              disabled={matchCount === 0}
              onClick={() => setActiveMatch((m) => (m > 1 ? m - 1 : matchCount))}
              aria-label="上一处"
            >
              <ChevronUp size={13} />
            </button>
            <button
              type="button"
              className="tenon-btn tenon-btn-icon"
              style={{ width: 24, height: 24 }}
              disabled={matchCount === 0}
              onClick={() => setActiveMatch((m) => (m < matchCount ? m + 1 : 1))}
              aria-label="下一处"
            >
              <ChevronDown size={13} />
            </button>
            <button
              type="button"
              className="tenon-btn tenon-btn-icon"
              style={{ width: 24, height: 24 }}
              onClick={() => onToggleFind(false)}
              aria-label="关闭查找"
            >
              <X size={13} />
            </button>
          </div>
        </div>
      )}

      {/* Main content area */}
      <div className="flex-1 flex overflow-hidden min-h-0">
        {tab.mode === "edit" && (
          <div className="flex-1 min-w-0 h-full overflow-hidden">
            <MarkdownEditor
              value={tab.draft}
              onChange={onDraftChange}
              onSave={onSave}
            />
          </div>
        )}

        {tab.mode === "split" && (
          <div className="flex-1 flex min-w-0 h-full overflow-hidden">
            <div
              className="w-1/2 h-full border-r overflow-hidden"
              style={{ borderColor: "var(--tenon-border-subtle)" }}
            >
              <MarkdownEditor
                value={tab.draft}
                onChange={onDraftChange}
                onSave={onSave}
              />
            </div>
            <div
              ref={scrollRef}
              onMouseUp={handleMouseUp}
              className="w-1/2 h-full tenon-scroll px-8 py-8"
            >
              <MarkdownRenderer model={model} onLinkClick={onLinkClick} />
            </div>
          </div>
        )}

        {tab.mode === "read" && (
          <div
            ref={scrollRef}
            onMouseUp={handleMouseUp}
            className="flex-1 min-w-0 h-full tenon-scroll px-8 md:px-12 py-9"
          >
            <MarkdownRenderer model={model} onLinkClick={onLinkClick} />
          </div>
        )}

        {/* Right Outline / TOC */}
        {tocOpen && model.headings.length > 0 && (
          <aside
            className="w-56 shrink-0 border-l tenon-scroll px-3 py-4 hidden lg:block"
            style={{
              borderColor: "var(--tenon-border-subtle)",
              background: "var(--tenon-panel)",
            }}
            aria-label="文档目录"
          >
            <div
              className="text-[11.5px] font-semibold uppercase tracking-wide px-2 mb-2"
              style={{ color: "var(--tenon-muted)" }}
            >
              目录
            </div>
            <nav className="flex flex-col gap-0.5">
              {model.headings.map((h) => (
                <button
                  key={`${h.slug}-${h.offset}`}
                  type="button"
                  onClick={() => scrollToHeading(h.slug)}
                  className="text-left px-2 py-1.5 rounded-md text-[12.5px] truncate transition-colors hover:bg-[var(--tenon-surface-hover)]"
                  style={{
                    paddingLeft: 8 + Math.max(0, h.level - 1) * 12,
                    color: h.level <= 2 ? "var(--tenon-fg)" : "var(--tenon-muted)",
                    fontWeight: h.level === 1 ? 600 : 400,
                  }}
                >
                  {h.title}
                </button>
              ))}
            </nav>
          </aside>
        )}
      </div>

      {/* Floating selection toolbar */}
      {selectionBar && (
        <div
          className="fixed z-40 flex items-center gap-1 px-1.5 py-1 rounded-lg border"
          style={{
            left: selectionBar.x,
            top: selectionBar.y,
            transform: "translateX(-50%)",
            background: "var(--tenon-bg)",
            borderColor: "var(--tenon-border)",
            boxShadow: "var(--tenon-shadow-md)",
          }}
        >
          <button
            type="button"
            className="tenon-btn"
            style={{ height: 26, fontSize: 12 }}
            onClick={async () => {
              await copyToClipboard(selectionBar.text);
              setSelectionBar(null);
              onNotify("已复制选中文本");
            }}
          >
            <Copy size={12} />
            复制
          </button>
          <button
            type="button"
            className="tenon-btn tenon-btn-primary"
            style={{ height: 26, fontSize: 12 }}
            onClick={() => {
              onQuoteSelection(selectionBar.text);
              setSelectionBar(null);
            }}
          >
            <MessageSquarePlus size={12} />
            引用到 AI
          </button>
        </div>
      )}
    </div>
  );
}
