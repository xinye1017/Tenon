import {
  ChevronDown,
  ChevronRight,
  File,
  FileText,
  Folder,
  FolderOpen,
  Link2,
  RefreshCw,
  Search,
} from "lucide-react";
import type { TreeRow } from "../types";

export function FileTree({
  workspaceName,
  rows,
  activePath,
  onToggleDir,
  onOpenFile,
  onOpenQuickOpen,
  onRefresh,
}: {
  workspaceName: string;
  rows: TreeRow[];
  activePath: string | null;
  onToggleDir: (row: TreeRow) => void;
  onOpenFile: (row: TreeRow) => void;
  onOpenQuickOpen: () => void;
  onRefresh: () => void;
}) {
  return (
    <aside
      className="flex flex-col h-full select-none"
      style={{ background: "var(--tenon-panel)" }}
      aria-label="工作区文件树"
    >
      <div
        className="flex items-center justify-between gap-2 px-3 h-10 shrink-0 border-b"
        style={{ borderColor: "var(--tenon-border-subtle)" }}
      >
        <span className="text-[12px] font-semibold tracking-tight truncate" style={{ color: "var(--tenon-fg)" }}>
          {workspaceName}
        </span>
        <div className="flex items-center gap-0.5 shrink-0">
          <button
            type="button"
            className="tenon-btn tenon-btn-icon"
            style={{ width: 24, height: 24 }}
            onClick={onOpenQuickOpen}
            title="快速跳转 (Ctrl+K)"
            aria-label="快速跳转"
          >
            <Search size={13} />
          </button>
          <button
            type="button"
            className="tenon-btn tenon-btn-icon"
            style={{ width: 24, height: 24 }}
            onClick={onRefresh}
            title="刷新文件树"
            aria-label="刷新文件树"
          >
            <RefreshCw size={12.5} />
          </button>
        </div>
      </div>

      <div className="flex-1 tenon-scroll py-1.5 px-1.5" role="tree">
        {rows.length === 0 ? (
          <div className="px-3 py-8 text-center text-[12px]" style={{ color: "var(--tenon-muted)" }}>
            当前文件夹为空
          </div>
        ) : (
          rows.map((row) => {
            const isActive = activePath === row.path;
            const isDir = row.kind === "directory";
            const Icon = isDir
              ? row.expanded
                ? FolderOpen
                : Folder
              : row.kind === "markdown"
                ? FileText
                : row.kind === "link"
                  ? Link2
                  : File;

            return (
              <button
                key={row.path}
                type="button"
                role="treeitem"
                aria-selected={isActive}
                aria-expanded={isDir ? row.expanded : undefined}
                onClick={() => (isDir ? onToggleDir(row) : onOpenFile(row))}
                className="relative w-full flex items-center gap-1.5 h-[30px] pr-2 rounded-md text-left text-[13px] transition-colors"
                style={{
                  paddingLeft: 8 + row.depth * 14,
                  background: isActive ? "var(--tenon-surface-active)" : "transparent",
                  color: isActive
                    ? "var(--tenon-fg)"
                    : isDir
                      ? "var(--tenon-fg)"
                      : "var(--tenon-fg)",
                  fontWeight: isActive ? 550 : 400,
                }}
                onMouseEnter={(e) => {
                  if (!isActive) e.currentTarget.style.background = "var(--tenon-surface-hover)";
                }}
                onMouseLeave={(e) => {
                  if (!isActive) e.currentTarget.style.background = "transparent";
                }}
              >
                {/* Vertical indent guides */}
                {row.depth > 0 &&
                  Array.from({ length: row.depth }).map((_, d) => (
                    <span
                      key={d}
                      aria-hidden="true"
                      className="absolute inset-y-0 w-px"
                      style={{
                        left: 14 + d * 14,
                        background: "var(--tenon-border-subtle)",
                      }}
                    />
                  ))}
                {/* Active left indicator */}
                {isActive && (
                  <span
                    aria-hidden="true"
                    className="absolute left-0 inset-y-1.5 w-[2.5px] rounded-full"
                    style={{ background: "var(--tenon-accent)" }}
                  />
                )}
                <span className="w-3.5 h-3.5 flex items-center justify-center shrink-0" style={{ color: "var(--tenon-muted)" }}>
                  {isDir &&
                    (row.expanded ? <ChevronDown size={13} /> : <ChevronRight size={13} />)}
                </span>
                <Icon
                  size={14}
                  className="shrink-0"
                  style={{
                    color: isActive
                      ? "var(--tenon-accent)"
                      : isDir
                        ? "var(--tenon-muted)"
                        : "var(--tenon-muted)",
                  }}
                />
                <span className="truncate">{row.name}</span>
              </button>
            );
          })
        )}
      </div>
    </aside>
  );
}
