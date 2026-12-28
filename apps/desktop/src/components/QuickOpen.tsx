import { useEffect, useRef, useState } from "react";
import { CornerDownLeft, FileText, Search } from "lucide-react";
import type { QuickOpenResult } from "../types";

export function QuickOpenDialog({
  open,
  onClose,
  onSearch,
  onSelect,
}: {
  open: boolean;
  onClose: () => void;
  onSearch: (query: string) => Promise<QuickOpenResult[]>;
  onSelect: (path: string) => void;
}) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const [query, setQuery] = useState("");
  const [results, setResults] = useState<QuickOpenResult[]>([]);
  const [active, setActive] = useState(0);

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;
    if (open && !dialog.open) {
      setQuery("");
      setActive(0);
      dialog.showModal();
      setTimeout(() => inputRef.current?.focus(), 0);
      onSearch("").then(setResults).catch(() => setResults([]));
    } else if (!open && dialog.open) {
      dialog.close();
    }
  }, [open, onSearch]);

  useEffect(() => {
    if (!open) return;
    let alive = true;
    onSearch(query)
      .then((res) => {
        if (alive) {
          setResults(res);
          setActive(0);
        }
      })
      .catch(() => {
        if (alive) setResults([]);
      });
    return () => {
      alive = false;
    };
  }, [query, open, onSearch]);

  return (
    <dialog
      ref={dialogRef}
      className="tenon-dialog"
      style={{ width: 560, marginTop: "12vh" }}
      aria-label="快速跳转文件"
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
          placeholder="搜索文件名或相对路径…"
          className="flex-1 bg-transparent border-0 outline-none text-[14px]"
          style={{ color: "var(--tenon-fg)" }}
          onKeyDown={(e) => {
            if (e.key === "ArrowDown") {
              e.preventDefault();
              setActive((i) => Math.min(results.length - 1, i + 1));
            } else if (e.key === "ArrowUp") {
              e.preventDefault();
              setActive((i) => Math.max(0, i - 1));
            } else if (e.key === "Enter" && results[active]) {
              e.preventDefault();
              onSelect(results[active].path);
              onClose();
            } else if (e.key === "Escape") {
              e.preventDefault();
              onClose();
            }
          }}
        />
        <kbd className="tenon-badge">Esc</kbd>
      </div>

      <div className="tenon-scroll py-1.5" style={{ maxHeight: 360 }}>
        {results.length === 0 ? (
          <div className="px-4 py-8 text-center text-[13px]" style={{ color: "var(--tenon-muted)" }}>
            没有匹配的文件
          </div>
        ) : (
          results.map((item, idx) => {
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
        )}
      </div>
    </dialog>
  );
}
