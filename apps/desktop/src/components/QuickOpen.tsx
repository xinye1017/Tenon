import { useEffect, useRef, useState } from "react";
import { CornerDownLeft, FileSearch, FileText, Search } from "lucide-react";
import type { QuickOpenResult, SearchHit } from "../types";

type SearchMode = "files" | "fulltext";

export function QuickOpenDialog({
  open,
  onClose,
  onSearchFiles,
  onSearchFulltext,
  onSelect,
}: {
  open: boolean;
  onClose: () => void;
  onSearchFiles: (query: string) => Promise<QuickOpenResult[]>;
  onSearchFulltext: (query: string) => Promise<SearchHit[]>;
  onSelect: (path: string) => void;
}) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const [mode, setMode] = useState<SearchMode>("files");
  const [query, setQuery] = useState("");
  const [fileResults, setFileResults] = useState<QuickOpenResult[]>([]);
  const [textResults, setTextResults] = useState<SearchHit[]>([]);
  const [loading, setLoading] = useState(false);
  const [active, setActive] = useState(0);

  const count = mode === "files" ? fileResults.length : textResults.length;

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;
    if (open && !dialog.open) {
      setQuery("");
      setActive(0);
      dialog.showModal();
      setTimeout(() => inputRef.current?.focus(), 0);
    } else if (!open && dialog.open) {
      dialog.close();
    }
  }, [open]);

  useEffect(() => {
    if (!open) return;
    let alive = true;
    setLoading(true);
    const timer = window.setTimeout(() => {
      const task =
        mode === "files"
          ? onSearchFiles(query).then((res) => {
              if (alive) {
                setFileResults(res);
                setActive(0);
              }
            })
          : onSearchFulltext(query).then((res) => {
              if (alive) {
                setTextResults(res);
                setActive(0);
              }
            });
      task
        .catch(() => {
          if (alive) {
            if (mode === "files") setFileResults([]);
            else setTextResults([]);
          }
        })
        .finally(() => {
          if (alive) setLoading(false);
        });
    }, mode === "fulltext" ? 120 : 0);
    return () => {
      alive = false;
      window.clearTimeout(timer);
    };
  }, [query, mode, open, onSearchFiles, onSearchFulltext]);

  const chooseActive = () => {
    const path =
      mode === "files" ? fileResults[active]?.path : textResults[active]?.path;
    if (path) {
      onSelect(path);
      onClose();
    }
  };

  return (
    <dialog
      ref={dialogRef}
      className="tenon-dialog"
      style={{ width: 620, marginTop: "11vh" }}
      aria-label="快速跳转与全文检索"
      onCancel={(e) => {
        e.preventDefault();
        onClose();
      }}
      onClick={(e) => {
        if (e.target === dialogRef.current) onClose();
      }}
    >
      <div
        className="flex items-center gap-2.5 px-4 h-12 border-b"
        style={{ borderColor: "var(--tenon-border-subtle)" }}
      >
        <Search size={16} style={{ color: "var(--tenon-muted)" }} />
        <input
          ref={inputRef}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder={
            mode === "files"
              ? "搜索文件名或相对路径…"
              : "检索全文关键词（支持二字中文，如“滑窗”“算法”）…"
          }
          className="flex-1 bg-transparent border-0 outline-none text-[14px]"
          style={{ color: "var(--tenon-fg)" }}
          onKeyDown={(e) => {
            if (e.key === "ArrowDown") {
              e.preventDefault();
              setActive((i) => Math.min(Math.max(0, count - 1), i + 1));
            } else if (e.key === "ArrowUp") {
              e.preventDefault();
              setActive((i) => Math.max(0, i - 1));
            } else if (e.key === "Tab" && !e.shiftKey) {
              e.preventDefault();
              setMode((m) => (m === "files" ? "fulltext" : "files"));
            } else if (e.key === "Enter") {
              e.preventDefault();
              chooseActive();
            } else if (e.key === "Escape") {
              e.preventDefault();
              onClose();
            }
          }}
        />
        <div
          className="inline-flex items-center p-0.5 rounded-lg border shrink-0"
          style={{
            borderColor: "var(--tenon-border-subtle)",
            background: "var(--tenon-panel)",
          }}
          role="tablist"
          aria-label="检索模式"
        >
          {(
            [
              ["files", "文件", FileText],
              ["fulltext", "全文", FileSearch],
            ] as const
          ).map(([id, label, Icon]) => {
            const activeTab = mode === id;
            return (
              <button
                key={id}
                type="button"
                role="tab"
                aria-selected={activeTab}
                onClick={() => {
                  setMode(id);
                  inputRef.current?.focus();
                }}
                className="inline-flex items-center gap-1 px-2 h-6 rounded-md text-[11.5px] font-medium transition-colors"
                style={{
                  background: activeTab ? "var(--tenon-bg)" : "transparent",
                  color: activeTab ? "var(--tenon-fg)" : "var(--tenon-muted)",
                  boxShadow: activeTab ? "var(--tenon-shadow-sm)" : "none",
                }}
              >
                <Icon size={12} />
                {label}
              </button>
            );
          })}
        </div>
        <kbd className="tenon-badge">Esc</kbd>
      </div>

      <div className="tenon-scroll py-1.5" style={{ maxHeight: 380 }}>
        {loading && count === 0 ? (
          <div className="px-4 py-8 text-center text-[13px]" style={{ color: "var(--tenon-muted)" }}>
            正在检索…
          </div>
        ) : count === 0 ? (
          <div className="px-4 py-8 text-center text-[13px]" style={{ color: "var(--tenon-muted)" }}>
            {mode === "files" ? "没有匹配的文件" : "没有匹配的笔记正文"}
          </div>
        ) : mode === "files" ? (
          fileResults.map((item, idx) => {
            const selected = idx === active;
            return (
              <button
                key={item.path}
                type="button"
                className="w-full flex items-center justify-between gap-3 px-4 py-2 text-left transition-colors"
                style={{
                  background: selected ? "var(--tenon-surface-active)" : "transparent",
                }}
                onMouseEnter={() => setActive(idx)}
                onClick={() => {
                  onSelect(item.path);
                  onClose();
                }}
              >
                <div className="flex items-center gap-2.5 min-w-0">
                  <FileText
                    size={15}
                    className="shrink-0"
                    style={{ color: selected ? "var(--tenon-accent)" : "var(--tenon-muted)" }}
                  />
                  <div className="min-w-0">
                    <div className="text-[13.5px] font-medium truncate">{item.name}</div>
                    <div className="text-[11.5px] truncate" style={{ color: "var(--tenon-muted)" }}>
                      {item.relative}
                    </div>
                  </div>
                </div>
                {selected && <CornerDownLeft size={13} style={{ color: "var(--tenon-muted)" }} />}
              </button>
            );
          })
        ) : (
          textResults.map((item, idx) => {
            const selected = idx === active;
            return (
              <button
                key={item.path}
                type="button"
                className="w-full flex items-start justify-between gap-3 px-4 py-2.5 text-left transition-colors"
                style={{
                  background: selected ? "var(--tenon-surface-active)" : "transparent",
                }}
                onMouseEnter={() => setActive(idx)}
                onClick={() => {
                  onSelect(item.path);
                  onClose();
                }}
              >
                <div className="flex items-start gap-2.5 min-w-0 flex-1">
                  <FileSearch
                    size={15}
                    className="shrink-0 mt-0.5"
                    style={{ color: selected ? "var(--tenon-accent)" : "var(--tenon-muted)" }}
                  />
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-2 min-w-0">
                      <span className="text-[13.5px] font-medium truncate">{item.title}</span>
                      <span className="text-[11px] truncate" style={{ color: "var(--tenon-muted)" }}>
                        {item.relative}
                      </span>
                    </div>
                    {item.snippet && (
                      <div
                        className="text-[12px] leading-snug mt-0.5 line-clamp-2"
                        style={{ color: "var(--tenon-muted)" }}
                      >
                        {item.snippet}
                      </div>
                    )}
                    {item.tags.length > 0 && (
                      <div className="flex flex-wrap gap-1 mt-1">
                        {item.tags.slice(0, 4).map((t) => (
                          <span key={t} className="tenon-badge" style={{ fontSize: 10.5, padding: "1px 6px" }}>
                            #{t}
                          </span>
                        ))}
                      </div>
                    )}
                  </div>
                </div>
                {selected && (
                  <CornerDownLeft size={13} className="mt-1 shrink-0" style={{ color: "var(--tenon-muted)" }} />
                )}
              </button>
            );
          })
        )}
      </div>

      <div
        className="px-4 py-2 border-t flex items-center justify-between text-[11px]"
        style={{ borderColor: "var(--tenon-border-subtle)", color: "var(--tenon-muted)" }}
      >
        <span>Tab 切换 文件 / 全文 · ↑↓ 选择 · Enter 打开</span>
        {mode === "fulltext" && !query.trim() && <span>空查询按最近修改排序</span>}
      </div>
    </dialog>
  );
}
