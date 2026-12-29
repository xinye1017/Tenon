import { useEffect, useState, type ReactNode } from "react";
import { BookOpen, FolderOpen, Plus, X } from "lucide-react";
import { api, isTauriRuntime } from "../../api";
import type {
  AiStateDto,
  DocumentModel,
  OrganizeSnapshotDto,
  ProjectSummary,
  RecentFile,
  Settings,
  WorkspaceDto,
} from "../../types";
import { MarkdownRenderer } from "../MarkdownRenderer";
import { AgentLimits, Heatmap, useActivity } from "./Activity";
import { DeskCat, Pending } from "./MicroWidgets";
import { RecentFiles, RecentProjects } from "./Recents";
import { WidgetGrid, type Tile } from "./WidgetGrid";

const layout = [
  { id: "projects", size: "2x1" },
  { id: "files", size: "2x1" },
  { id: "activity", size: "4x1" },
  { id: "limits", size: "2x1" },
  { id: "pending", size: "1x1" },
  { id: "cat", size: "1x1" },
] as const satisfies readonly Tile<string>[];

interface Props {
  settings: Settings;
  workspace: WorkspaceDto | null;
  projects: ProjectSummary[];
  ai: AiStateDto;
  organize: OrganizeSnapshotDto | null;
  missingPaths: Set<string>;
  homeNote: DocumentModel | null;
  activeDocName?: string;
  onReturn: () => void;
  onFolder: () => void;
  onWorkspace: (path: string) => void;
  onFile: (file: RecentFile) => void;
  onProjects: () => void;
  onOrganize: () => void;
  onSearch: () => void;
  onDrop: () => void;
  onUnpin: () => void;
  onRemove: (kind: "files" | "workspaces", path?: string) => void;
}

export function HomeView(p: Props) {
  const activity = useActivity();
  const [pending, setPending] = useState<number | null>(null);
  const root = p.workspace?.root;
  useEffect(() => {
    let alive = true;
    setPending(null);
    if (root && isTauriRuntime()) {
      api
        .homePending()
        .then((n) => {
          if (alive) setPending(n);
        })
        .catch(() => {});
    } else if (root && p.organize?.ready) {
      setPending(p.organize.notes.filter((n) => !n.decision && n.judgment.kind !== "suggest").length);
    }
    return () => {
      alive = false;
    };
  }, [root, p.organize]);
  const widgets: Record<(typeof layout)[number]["id"], ReactNode> = {
    projects: (
      <RecentProjects
        projects={p.projects}
        workspaces={p.settings.recent_workspaces}
        missing={p.missingPaths}
        onOpen={p.onWorkspace}
        onAll={p.onProjects}
        onRemove={(path) => p.onRemove("workspaces", path)}
      />
    ),
    files: (
      <RecentFiles
        files={p.settings.recent_files}
        missing={p.missingPaths}
        onOpen={p.onFile}
        onSearch={p.onSearch}
        onRemove={(path) => p.onRemove("files", path)}
      />
    ),
    activity: <Heatmap activity={activity.activity} midnights={activity.midnights} />,
    limits: <AgentLimits {...activity} ai={p.ai} />,
    pending: <Pending count={pending} onOpen={p.onOrganize} />,
    cat: <DeskCat />,
  };
  return (
    <div className="hub relative h-full bg-canvas text-ink tabular-nums">
      <div className="h-full overflow-y-auto">
        <div className="hub-body">
          <header className="mb-6 flex min-h-10 flex-wrap items-center gap-x-4 gap-y-2 px-1">
            <h1 className="flex items-center gap-2 text-[26px] font-semibold leading-none tracking-[-0.04em]">
              <span className="hub-mark -ml-1 size-9" aria-hidden />
              Tenon
            </h1>
            <span
              className="flex min-w-0 flex-1 items-center gap-2 truncate text-[12px] text-muted"
              title={root}
            >
              {p.workspace && <span className="size-[6px] shrink-0 rounded-full bg-meter" />}
              <span className="truncate">
                {p.workspace ? `${p.workspace.name} · 本地工作区` : "尚未打开工作区"}
              </span>
            </span>
            {p.activeDocName && (
              <button type="button" className="hub-action hub-return max-w-[36%]" onClick={p.onReturn}>
                <BookOpen size={15} className="shrink-0" />
                <span className="truncate">返回 {p.activeDocName}</span>
              </button>
            )}
            <button
              type="button"
              className="hub-action -mr-2"
              onClick={p.onFolder}
              title="打开文件夹 (Ctrl+O)"
              aria-label="打开文件夹"
            >
              <FolderOpen size={15} />
              <span className="hub-folder-name">打开文件夹</span>
            </button>
          </header>
          <WidgetGrid layout={layout} widgets={widgets} />
          {p.homeNote && (
            <section className="mt-4 rounded-2xl border border-edge bg-panel p-5 shadow-widget">
              <div className="mb-3 flex items-center justify-between">
                <h2 className="font-semibold">主页笔记</h2>
                <button className="hub-action" onClick={p.onUnpin}>
                  <X size={14} />
                  取消固定
                </button>
              </div>
              <MarkdownRenderer model={p.homeNote} />
            </section>
          )}
        </div>
      </div>
      <button
        type="button"
        aria-label="快速投递"
        title="快速投递"
        onClick={p.onDrop}
        className="absolute right-4 bottom-4 flex size-11 items-center justify-center rounded-full border border-edge bg-panel text-secondary shadow-widget transition-colors hover:bg-hover hover:text-ink"
      >
        <Plus strokeWidth={1.7} size={22} />
      </button>
    </div>
  );
}
