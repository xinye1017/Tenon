import { useState } from "react";
import { ArrowUpRight, Layers } from "lucide-react";

export function Pending({ count, onOpen }: { count: number | null; onOpen: () => void }) {
  return (
    <button
      type="button"
      className="group flex h-full flex-col text-left"
      onClick={onOpen}
      aria-label={count === null ? "打开整理页" : `待处理 ${count} 篇，打开整理页`}
    >
      <span className="flex w-full items-center justify-between">
        <span className="flex items-center gap-2 text-[14px] font-semibold">
          <Layers size={16} className="text-secondary" strokeWidth={1.7} />
          待处理
        </span>
        <ArrowUpRight size={15} className="text-muted group-hover:text-sage" />
      </span>
      <span className="my-auto text-[32px] font-medium leading-none tracking-tight">{count ?? "—"}</span>
      <span className="text-[12px] text-muted group-hover:text-ink">
        {count === null ? "打开知识整理" : count === 0 ? "已全部处理" : "篇笔记待判断"}
      </span>
    </button>
  );
}

export function DeskCat() {
  const [awake, setAwake] = useState(false);
  return (
    <button
      type="button"
      className="group flex h-full w-full items-center justify-center text-secondary hover:text-ink"
      onClick={() => setAwake(!awake)}
      aria-label={awake ? "让小猫休息" : "叫醒小猫"}
    >
      <svg
        viewBox="0 0 144 104"
        className="h-full max-h-[116px] w-full max-w-[152px]"
        fill="none"
        stroke="currentColor"
        strokeWidth="2"
        strokeLinecap="round"
        strokeLinejoin="round"
        aria-hidden
      >
        <path d="M12 85h119" opacity=".24" />
        <path d="M54 64c7-24 44-31 55-5 4 9 0 18-8 22H50" />
        <path d="M76 47l3 6m5-8 2 6m6-4 1 5" opacity=".6" />
        <path
          className="hub-cat-tail"
          fill="var(--hub-card)"
          d="M85 76c17 1 31-3 35-15 2-7 10-4 8 3-5 16-24 20-43 19-6 0-6-7 0-7Z"
        />
        <path d="M68 75c6-1 9 6 3 8H30c-6-1-5-8 1-8m15 3v4" />
        <g transform={awake ? "translate(0 -9)" : undefined}>
          <path
            fill="var(--hub-card)"
            d="M27 57l2-17q1-4 4-1l10 9q6-1 12 0l11-9q3-2 3 2l1 17c8 13-4 21-21 21S19 70 27 57Z"
          />
          {awake ? (
            <g className="hub-cat-eye" strokeWidth="3">
              <path d="M37 60v4m23-4v4" />
            </g>
          ) : (
            <path d="M33 62q4 4 8 0m15 0q4 4 8 0" />
          )}
          <path
            d="M47 66h3l-1.5 1.5Zm1.5 2q-2 3-4 1m4-1q2 3 4 1M29 67l-11-2m12 5-11 2m49-5 10-2m-11 5 10 2"
            strokeWidth="1.6"
          />
        </g>
        {awake ? (
          <path d="M88 18v9m0 5v.1" />
        ) : (
          <path d="M69 29h7l-7 7h7m6-21h10L82 25h10" strokeWidth="1.7" opacity=".8" />
        )}
      </svg>
    </button>
  );
}
