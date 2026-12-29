import type { ReactNode } from "react";
import { FolderKanban, FolderOpen, House, Inbox, Layers, Settings2 } from "lucide-react";

export function HomeNav({
  children,
  onProjects,
  onOrganize,
  onDrop,
  onSettings,
  onFolder,
  demo,
}: {
  children?: ReactNode;
  onProjects: () => void;
  onOrganize: () => void;
  onDrop: () => void;
  onSettings: () => void;
  onFolder: () => void;
  demo: boolean;
}) {
  return (
    <aside className="hub-chrome flex h-full flex-col bg-canvas text-ink" aria-label="首页侧栏">
      <nav className="mx-3 flex flex-col gap-1 border-b border-edge py-4">
        <span className="hub-action font-medium" aria-current="page">
          <House size={16} />
          首页
        </span>
        {[
          { name: "项目空间", Icon: FolderKanban, action: onProjects },
          { name: "知识整理", Icon: Layers, action: onOrganize },
          { name: "收件箱", Icon: Inbox, action: onDrop },
        ].map(({ name, Icon, action }) => (
          <button type="button" key={name} className="hub-action" onClick={action}>
            <Icon size={16} strokeWidth={1.7} />
            {name}
          </button>
        ))}
      </nav>
      <div className="min-h-0 flex-1 overflow-hidden py-2">
        {children || (
          <button type="button" className="hub-action mx-4 mt-2" onClick={onFolder}>
            <FolderOpen size={15} />
            打开工作区
          </button>
        )}
      </div>
      <div className="mx-3 border-t border-edge py-3">
        {demo && <div className="px-3 pb-2 text-[11px] text-muted">浏览器预览 · 示例数据</div>}
        <button
          className="hub-action w-full !justify-start !gap-3 !px-3"
          type="button"
          onClick={onSettings}
        >
          <Settings2 size={16} />
          后台与快捷键
        </button>
      </div>
    </aside>
  );
}
