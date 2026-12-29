import { memo, useEffect, useMemo, useRef, useState } from "react";
import { Activity, Gauge } from "lucide-react";
import type { AiStateDto, HomeActivity, Quota, UsageDay } from "../../types";
import { api, isTauriRuntime } from "../../api";
import { WidgetTitle } from "./WidgetGrid";

export function calendar(now: Date) {
  const today = new Date(now.getFullYear(), now.getMonth(), now.getDate());
  const days = 52 * 7 + ((today.getDay() + 6) % 7) + 1;
  return Array.from(
    { length: days + 1 },
    (_, i) =>
      new Date(today.getFullYear(), today.getMonth(), today.getDate() + i + 1 - days).getTime() / 1000,
  );
}

// Only the app's browser preview uses fixtures. Never substitute them for missed IPC.
function exampleActivity(midnights: number[]): HomeActivity {
  let seed = 23;
  const random = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
  return {
    days: midnights.slice(1).map((_, i) => {
      const weight = i % 7 > 4 ? 0.24 : 0.74 + 0.26 * Math.sin(i / 15);
      const calls = Math.floor(Math.max(0, random() - 0.2) * 85 * weight);
      return { tokens: calls * 12890, cache: calls * 7480, calls };
    }),
    quotas: {
      Codex: [{ label: "5 小时", remaining: 72, resets_at: Math.floor(Date.now() / 1000) + 9120 }],
      Claude: [{ label: "每周", remaining: 38, resets_at: Math.floor(Date.now() / 1000) + 147600 }],
    },
  };
}

export function useActivity() {
  const [now, setNow] = useState(Date.now);
  const [activity, setActivity] = useState<HomeActivity | null>(null);
  const day = new Date(now).toDateString();
  const midnights = useMemo(() => calendar(new Date()), [day]);
  useEffect(() => {
    const tick = () => setNow(Date.now());
    const id = window.setInterval(tick, 30000);
    window.addEventListener("focus", tick);
    return () => {
      clearInterval(id);
      window.removeEventListener("focus", tick);
    };
  }, []);
  useEffect(() => {
    if (!isTauriRuntime()) {
      setActivity(exampleActivity(midnights));
      return;
    }
    let alive = true;
    let busy = false;
    const refresh = async () => {
      if (busy || document.hidden) return;
      busy = true;
      try {
        const result = await api.homeActivity(midnights);
        if (alive) setActivity(result);
      } catch {
        if (alive) setActivity({ days: null, quotas: {} });
      } finally {
        busy = false;
      }
    };
    void refresh();
    const id = window.setInterval(refresh, 300000);
    document.addEventListener("visibilitychange", refresh);
    return () => {
      alive = false;
      clearInterval(id);
      document.removeEventListener("visibilitychange", refresh);
    };
  }, [midnights]);
  return { activity, midnights, now };
}

const colors = [0, 1, 2, 3, 4].map((i) => `var(--hub-heat-${i})`);
const number = new Intl.NumberFormat("zh-CN");
function summary(t: number, day: UsageDay) {
  return `${new Date(t * 1000).toLocaleDateString("zh-CN")} · ${number.format(day.tokens)} Token · 缓存读取 ${number.format(day.cache)} · ${number.format(day.calls)} 次调用`;
}

export const Heatmap = memo(function Heatmap({
  activity,
  midnights,
}: Pick<ReturnType<typeof useActivity>, "activity" | "midnights">) {
  const box = useRef<HTMLDivElement>(null);
  const [weeks, setWeeks] = useState(53);
  const [active, setActive] = useState<number | null>(null);
  const days = activity?.days;
  useEffect(() => {
    if (!box.current) return;
    const observer = new ResizeObserver(([entry]) => {
      const width = entry.contentRect.width;
      setWeeks(width >= 632 ? 53 : width >= 338 ? 26 : 13);
    });
    observer.observe(box.current);
    return () => observer.disconnect();
  }, [days]);
  const first = (53 - weeks) * 7;
  const ceiling = useMemo(() => {
    const sorted =
      days
        ?.map((d) => d.tokens)
        .filter(Boolean)
        .sort((a, b) => a - b) ?? [];
    return sorted[Math.floor(sorted.length * 0.95)] || 1;
  }, [days]);
  const tooltip = days && active !== null && days[active] ? summary(midnights[active], days[active]) : null;
  return (
    <>
      <WidgetTitle icon={Activity} title="本地 Token 消耗">
        <span
          className="flex items-center gap-1 text-[11px] text-muted"
          title="Magpie 本机记录，按本地日历日统计"
        >
          少
          {colors.map((color) => (
            <span className="size-[10px] rounded-[2px]" key={color} style={{ background: color }} />
          ))}
          多
        </span>
      </WidgetTitle>
      {!days ? (
        <div className="my-auto text-center text-muted">
          {activity ? "未找到本机 Magpie 用量记录" : "正在读取本机用量…"}
        </div>
      ) : (
        <div
          ref={box}
          className="relative grid min-h-0 flex-1 gap-x-2 gap-y-[3px] text-[11px] text-muted"
          style={{
            gridTemplateColumns: "24px minmax(0,1fr)",
            gridTemplateRows: "16px repeat(7, minmax(0, 1fr))",
          }}
        >
          {[0, 2, 4, 6].map((n, i) => (
            <span key={n} className="self-center" style={{ gridColumn: 1, gridRow: n + 2 }}>
              周{"一三五日"[i]}
            </span>
          ))}
          <div
            className="col-start-2 row-start-1 grid gap-[3px]"
            style={{ gridTemplateColumns: `repeat(${weeks}, minmax(0,1fr))` }}
          >
            {Array.from({ length: weeks }, (_, w) => {
              const date = new Date(midnights[first + w * 7] * 1000);
              return date.getDate() <= 7 && w < weeks - 1 ? (
                <span key={w} className="whitespace-nowrap" style={{ gridColumn: w + 1 }}>
                  {date.getMonth() + 1}月
                </span>
              ) : null;
            })}
          </div>
          <div
            className="col-start-2 row-start-2 row-end-9 grid grid-flow-col grid-rows-7 gap-[3px]"
            style={{ gridTemplateColumns: `repeat(${weeks}, minmax(0,1fr))` }}
            onMouseLeave={() => setActive(null)}
            onBlur={() => setActive(null)}
          >
            {days.slice(first).map((d, n) => {
              const i = first + n;
              const level = d.tokens ? Math.min(4, Math.ceil((4 * d.tokens) / ceiling)) : 0;
              return (
                <button
                  type="button"
                  key={midnights[i]}
                  aria-label={summary(midnights[i], d)}
                  tabIndex={i === days.length - 1 ? 0 : -1}
                  className="rounded-[3px] hover:outline hover:outline-sage"
                  style={{ backgroundColor: colors[level] }}
                  onFocus={() => setActive(i)}
                  onMouseEnter={() => setActive(i)}
                  onClick={() => setActive(i)}
                  onKeyDown={(event) => {
                    const delta: Record<string, number> = {
                      ArrowLeft: -7,
                      ArrowRight: 7,
                      ArrowUp: -1,
                      ArrowDown: 1,
                    };
                    if (event.key === "Escape") {
                      setActive(null);
                      event.stopPropagation();
                      return;
                    }
                    if (!(event.key in delta)) return;
                    event.preventDefault();
                    const next = event.currentTarget.parentElement?.children[n + delta[event.key]];
                    if (next instanceof HTMLElement) next.focus();
                  }}
                />
              );
            })}
          </div>
          {tooltip && (
            <div
              role="tooltip"
              className="pointer-events-none absolute inset-x-0 bottom-full z-10 mx-auto mb-1 w-fit max-w-full rounded-lg bg-ink px-3 py-2 text-[12px] text-panel"
            >
              {tooltip}
            </div>
          )}
        </div>
      )}
    </>
  );
});

function countdown(reset: number | null, now: number) {
  if (reset === null) return "重置时间未知";
  const mins = Math.ceil((reset * 1000 - now) / 60000);
  if (mins <= 0) return "等待更新";
  const hours = Math.floor(mins / 60);
  const duration =
    hours >= 24
      ? `${Math.floor(hours / 24)} 天 ${hours % 24} 小时`
      : hours
        ? `${hours} 小时 ${mins % 60} 分`
        : `${mins} 分钟`;
  return `${duration}后重置`;
}

export function AgentLimits({ activity, now, ai }: ReturnType<typeof useActivity> & { ai: AiStateDto }) {
  const all: Record<string, Quota[]> = { ...activity?.quotas };
  const live = ai.quotas.length > 0 && ai.status !== "disconnected";
  if (live) all[ai.provider_name] = ai.quotas;
  const rows = Object.entries(all).flatMap(([name, meters]) =>
    meters.filter((m) => m.resets_at === null || m.resets_at * 1000 > now).map((m) => ({ ...m, name })),
  );
  return (
    <>
      <WidgetTitle title="Agent 额度" icon={Gauge}>
        <span className="text-[12px] text-muted">剩余</span>
      </WidgetTitle>
      {rows.length === 0 ? (
        <span className="my-auto text-center text-muted">
          {activity ? "Agent 暂未上报有效额度" : "正在读取额度…"}
        </span>
      ) : (
        <div className="flex min-h-0 flex-1 flex-col justify-evenly gap-2 overflow-y-auto">
          {rows.map(({ name, label, remaining, resets_at }, i) => (
            <div
              key={`${name}-${i}`}
              className="shrink-0 py-1"
              title={`${live && name === ai.provider_name ? "Agent" : "Magpie 本地快照"} · ${label}`}
            >
              <div className="mb-2 flex items-baseline gap-2">
                <span className="shrink-0 font-medium">{name}</span>
                <span className="min-w-0 flex-1 truncate text-[12px] text-muted">{label}</span>
                <span className="shrink-0 text-[11px] text-muted">{countdown(resets_at, now)}</span>
                <span
                  className={`w-11 text-right font-mono text-[13px] ${remaining <= 5 ? "text-critical" : remaining <= 15 ? "text-caution" : "text-ink"}`}
                >
                  {remaining}%
                </span>
              </div>
              <div
                role="meter"
                aria-label={`${name} ${label} 剩余额度`}
                aria-valuemin={0}
                aria-valuemax={100}
                aria-valuenow={remaining}
                className="h-[4px] overflow-hidden rounded-full bg-hover"
              >
                <div
                  className={`h-full rounded-full ${remaining <= 5 ? "bg-critical" : remaining <= 15 ? "bg-caution" : "bg-meter"}`}
                  style={{ width: `${remaining}%` }}
                />
              </div>
            </div>
          ))}
        </div>
      )}
    </>
  );
}
