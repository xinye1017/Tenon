import { useState } from "react";
import { ArrowUpRight, BookOpen, ChevronRight, Clock3, FileText, Folder, Folders, X } from "lucide-react";
import type { ProjectSummary, RecentFile } from "../../types";
import { WidgetTitle } from "./WidgetGrid";
import { absolute, fileName, progress } from "./reading";

function when(opened: number) {
  const d = Math.max(0, Math.floor(Date.now() / 1000) - opened);
  if (d < 60) return "刚刚";
  if (d < 3600) return `${Math.floor(d / 60)} 分钟前`;
  if (d < 86400) return `${Math.floor(d / 3600)} 小时前`;
  return new Date(opened * 1000).toLocaleDateString("zh-CN", { month: "short", day: "numeric" });
}

type ListProps = { missing: Set<string>; onRemove: (path?: string) => void };

function Remove({ name, onClick }: { name: string; onClick: () => void }) {
  return (
    <button
      type="button"
      className="absolute right-0 flex size-6 items-center justify-center rounded-md bg-hover text-muted opacity-0 hover:text-ink group-hover:opacity-100 focus-visible:opacity-100"
      aria-label={`移除 ${name}`}
      onClick={onClick}
    >
      <X size={14} />
    </button>
  );
}

export function RecentProjects({
  projects,
  workspaces,
  missing,
  onOpen,
  onAll,
  onRemove,
}: ListProps & {
  projects: ProjectSummary[];
  workspaces: string[];
  onOpen: (path: string) => void;
  onAll: () => void;
}) {
  const registered = new Map(
    [...projects]
      .sort((a, b) => (b.meta?.updated_at ?? 0) - (a.meta?.updated_at ?? 0))
      .map((p) => [p.root, p]),
  );
  const roots = [...new Set([...registered.keys(), ...workspaces])];
  return (
    <>
      <WidgetTitle title="最近项目" icon={Folders}>
        <button type="button" onClick={onAll} className="hub-action -mr-2" aria-label="全部项目">
          全部 <ChevronRight size={13} />
        </button>
      </WidgetTitle>
      {roots.length === 0 ? (
        <button type="button" className="hub-action my-auto self-center" onClick={onAll}>
          添加项目
        </button>
      ) : (
        <div className="min-h-0 flex-1 overflow-y-auto">
          {roots.map((root) => {
            const project = registered.get(root);
            const name = project?.meta?.name || fileName(root);
            const absent = missing.has(root) || project?.exists === false;
            return (
              <div className="group relative flex h-1/3 min-h-[36px] items-center" key={root}>
                <button
                  type="button"
                  className="flex h-full w-full items-center gap-3 rounded-lg text-left hover:bg-hover"
                  title={root}
                  onClick={() => onOpen(root)}
                  disabled={absent}
                >
                  <Folder size={16} strokeWidth={1.6} className="ml-1 shrink-0 text-sage" />
                  <span className="min-w-0 flex-1 truncate font-medium">{name}</span>
                  <span className="mr-1 max-w-[44%] truncate text-[12px] text-muted group-hover:pr-5">
                    {absent ? "路径不存在" : project?.meta ? when(project.meta.updated_at) : root}
                  </span>
                </button>
                {!project && <Remove name={name} onClick={() => onRemove(root)} />}
              </div>
            );
          })}
          {workspaces.length > 0 && roots.some((p) => !registered.has(p)) && (
            <button type="button" className="hub-action" onClick={() => onRemove()}>
              清空工作区记录
            </button>
          )}
        </div>
      )}
    </>
  );
}

export function RecentFiles({
  files,
  missing,
  onOpen,
  onRemove,
  onSearch,
}: ListProps & {
  files: RecentFile[];
  onOpen: (f: RecentFile) => void;
  onSearch: () => void;
}) {
  const [manage, setManage] = useState(false);
  return (
    <>
      <WidgetTitle title="最近打开" icon={Clock3}>
        {files.length > 0 && (
          <button className="hub-action -mr-2" onClick={() => setManage((v) => !v)} type="button">
            {manage ? "完成" : "管理"}
          </button>
        )}
      </WidgetTitle>
      {files.length === 0 ? (
        <button className="hub-action my-auto self-center" type="button" onClick={onSearch}>
          查找文件 <ArrowUpRight size={14} />
        </button>
      ) : (
        <div className="min-h-0 flex-1 overflow-y-auto">
          {files.map((file) => {
            const name = fileName(file.path);
            const path = absolute(file);
            const absent = missing.has(path);
            const percent = Math.round(progress(path) * 100);
            const Icon = percent ? BookOpen : FileText;
            return (
              <div className="group relative flex h-1/4 min-h-[25px] items-center" key={path}>
                <button
                  type="button"
                  onClick={() => onOpen(file)}
                  disabled={absent}
                  title={path}
                  className="flex h-full w-full items-center gap-3 rounded-lg pr-1 text-left hover:bg-hover"
                >
                  <Icon
                    size={15}
                    strokeWidth={1.6}
                    className={`ml-1 shrink-0 ${percent ? "text-sage" : "text-muted"}`}
                  />
                  <span className="flex-1 truncate">{name}</span>
                  {!manage && (
                    <span className={`shrink-0 text-[12px] ${percent ? "text-sage" : "text-muted"}`}>
                      {absent ? "文件不存在" : percent ? `续读 ${percent}%` : when(file.opened)}
                    </span>
                  )}
                </button>
                {manage && (
                  <button
                    type="button"
                    className="hub-action"
                    onClick={() => onRemove(path)}
                    aria-label={`移除 ${name}`}
                  >
                    <X size={14} />
                  </button>
                )}
              </div>
            );
          })}
          {manage && (
            <button
              type="button"
              className="hub-action"
              onClick={() => {
                setManage(false);
                onRemove();
              }}
            >
              清空阅读记录
            </button>
          )}
        </div>
      )}
    </>
  );
}
