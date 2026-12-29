import type { CSSProperties, ReactNode } from "react";
import type { LucideIcon } from "lucide-react";

type Size = "1x1" | "2x1" | "2x2" | "4x1" | "4x2";
export interface Tile<K extends string> {
  id: K;
  size: Size;
}

export function WidgetGrid<K extends string>({
  layout,
  widgets,
}: {
  layout: readonly Tile<K>[];
  widgets: Record<K, ReactNode>;
}) {
  return (
    <div className="hub-grid">
      {layout.map(({ id, size }) => {
        const [cols, rows] = size.split("x");
        return (
          <section
            className="hub-tile"
            data-widget={id}
            key={id}
            style={{ "--cols": cols, "--rows": rows } as CSSProperties}
          >
            {widgets[id]}
          </section>
        );
      })}
    </div>
  );
}

export function WidgetTitle({
  icon: Icon,
  title,
  children,
}: {
  icon: LucideIcon;
  title: string;
  children?: ReactNode;
}) {
  return (
    <div className="mb-2 flex h-5 shrink-0 items-center justify-between gap-2">
      <h2 className="flex items-center gap-2 text-[14px] font-semibold">
        <Icon size={16} strokeWidth={1.7} className="text-secondary" aria-hidden />
        {title}
      </h2>
      {children}
    </div>
  );
}
