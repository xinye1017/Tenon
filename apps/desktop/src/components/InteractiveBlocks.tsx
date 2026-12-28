import { useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  ChevronLeft,
  ChevronRight,
  ChevronsLeft,
  ChevronsRight,
  Code2,
  RotateCcw,
  XCircle,
} from "lucide-react";
import type {
  CompareComponent,
  ExplorerComponent,
  InteractiveComponent,
  PanelComponent,
  QuizComponent,
  StepperComponent,
} from "../types";

function BlockShell({
  title,
  badge,
  raw,
  children,
}: {
  title: string;
  badge: string;
  raw: string;
  children: React.ReactNode;
}) {
  const [showSource, setShowSource] = useState(false);

  return (
    <section
      className="tenon-card my-5 overflow-hidden"
      style={{
        borderColor: "var(--tenon-accent-border)",
        background: "var(--tenon-bg)",
      }}
    >
      <div
        className="flex items-center justify-between gap-3 px-4 py-2.5 border-b"
        style={{
          borderColor: "var(--tenon-border-subtle)",
          background: "var(--tenon-panel)",
        }}
      >
        <div className="flex items-center gap-2 min-w-0">
          <h4
            className="text-[14px] font-semibold truncate"
            style={{ margin: 0, color: "var(--tenon-fg)" }}
          >
            {title}
          </h4>
        </div>
        <div className="flex items-center gap-2 shrink-0">
          <span className="tenon-badge">{badge}</span>
          <button
            type="button"
            className="tenon-btn tenon-btn-icon"
            title={showSource ? "返回交互视图" : "查看源码"}
            aria-label={showSource ? "返回交互视图" : "查看源码"}
            onClick={() => setShowSource((v) => !v)}
          >
            <Code2 size={14} />
          </button>
        </div>
      </div>

      <div className="p-4">
        {showSource ? (
          <pre
            className="tenon-scroll text-[12.5px] leading-relaxed rounded-lg p-3"
            style={{ background: "var(--tenon-code-bg)", maxHeight: 320 }}
          >
            <code>{raw}</code>
          </pre>
        ) : (
          children
        )}
      </div>
    </section>
  );
}

function CompareView({ data, raw }: { data: CompareComponent; raw: string }) {
  const [diffOnly, setDiffOnly] = useState(false);
  const rows = data.rows.filter((r) => {
    if (!diffOnly) return true;
    return r.cells.some((c, i) => i > 0 && c !== r.cells[0]);
  });

  return (
    <BlockShell title={data.title} badge="对照" raw={raw}>
      <div className="flex items-center justify-end mb-3">
        <label className="inline-flex items-center gap-1.5 text-[12px] cursor-pointer select-none" style={{ color: "var(--tenon-muted)" }}>
          <input
            type="checkbox"
            checked={diffOnly}
            onChange={(e) => setDiffOnly(e.target.checked)}
          />
          仅看差异行
        </label>
      </div>
      <div className="overflow-x-auto">
        <table className="w-full border-collapse text-[13.5px]">
          <thead>
            <tr>
              <th
                scope="col"
                className="px-3 py-2 text-left font-medium border"
                style={{
                  borderColor: "var(--tenon-table-border)",
                  background: "var(--tenon-table-header-bg)",
                  color: "var(--tenon-muted)",
                  width: 140,
                }}
              >
                维度
              </th>
              {data.columns.map((col) => (
                <th
                  key={col}
                  scope="col"
                  className="px-3 py-2 text-left font-semibold border"
                  style={{
                    borderColor: "var(--tenon-table-border)",
                    background: "var(--tenon-table-header-bg)",
                  }}
                >
                  {col}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {rows.map((row) => {
              const differs = row.cells.some((c, i) => i > 0 && c !== row.cells[0]);
              return (
                <tr
                  key={row.label}
                  style={differs ? { background: "var(--tenon-accent-soft)" } : undefined}
                >
                  <th
                    scope="row"
                    className="px-3 py-2 text-left font-medium border"
                    style={{
                      borderColor: "var(--tenon-table-border)",
                      color: "var(--tenon-muted)",
                    }}
                  >
                    {row.label}
                  </th>
                  {row.cells.map((cell, idx) => (
                    <td
                      key={idx}
                      className="px-3 py-2 border"
                      style={{ borderColor: "var(--tenon-table-border)" }}
                    >
                      {cell}
                    </td>
                  ))}
                </tr>
              );
            })}
            {rows.length === 0 && (
              <tr>
                <td
                  colSpan={data.columns.length + 1}
                  className="px-3 py-6 text-center text-[13px] border"
                  style={{
                    borderColor: "var(--tenon-table-border)",
                    color: "var(--tenon-muted)",
                  }}
                >
                  各列内容完全一致，没有差异行。
                </td>
              </tr>
            )}
          </tbody>
        </table>
      </div>
    </BlockShell>
  );
}

function ExplorerView({ data, raw }: { data: ExplorerComponent; raw: string }) {
  const [index, setIndex] = useState(Math.min(1, Math.max(0, data.samples.length - 1)));
  const active = data.samples[index] ?? data.samples[0];
  const maxVal = Math.max(...data.samples.map((s) => s.value), 1);

  if (!active) return null;

  const formatVal = (v: number) =>
    data.unit === "%" ? `${v}%` : data.unit ? `${v} ${data.unit}` : String(v);

  return (
    <BlockShell
      title={data.title}
      badge={`给定样本 ${index + 1} / ${data.samples.length}`}
      raw={raw}
    >
      <div className="flex flex-wrap items-baseline gap-4 mb-4 tabular-nums">
        <span className="text-[13px]" style={{ color: "var(--tenon-muted)" }}>
          {data.parameter}{" "}
          <strong className="text-[16px]" style={{ color: "var(--tenon-fg)" }}>
            {active.at}
          </strong>
        </span>
        <span className="text-[13px]" style={{ color: "var(--tenon-muted)" }}>
          {data.metric}{" "}
          <strong className="text-[16px]" style={{ color: "var(--tenon-accent)" }}>
            {formatVal(active.value)}
          </strong>
        </span>
      </div>

      {/* Bar chart */}
      <div className="flex items-end gap-2 h-32 px-2 pt-6 pb-1 border-b" style={{ borderColor: "var(--tenon-border-subtle)" }}>
        {data.samples.map((s, i) => {
          const pct = Math.max(10, Math.round((s.value / maxVal) * 100));
          const isCurrent = i === index;
          return (
            <button
              key={i}
              type="button"
              onClick={() => setIndex(i)}
              className="flex-1 flex flex-col items-center justify-end h-full gap-1.5 group focus-visible:outline-offset-2"
              aria-label={`${data.parameter} = ${s.at}, ${data.metric} = ${formatVal(s.value)}`}
            >
              <span
                className="text-[12px] font-medium tabular-nums"
                style={{ color: isCurrent ? "var(--tenon-accent)" : "var(--tenon-muted)" }}
              >
                {formatVal(s.value)}
              </span>
              <div
                className="w-full rounded-t-md transition-all duration-150"
                style={{
                  height: `${pct}%`,
                  background: isCurrent
                    ? "var(--tenon-accent)"
                    : "color-mix(in oklab, var(--tenon-accent) 26%, var(--tenon-panel))",
                }}
              />
            </button>
          );
        })}
      </div>
      <div className="flex gap-2 px-2 mt-1.5 mb-3">
        {data.samples.map((s, i) => (
          <div
            key={i}
            className="flex-1 text-center text-[12px] tabular-nums"
            style={{
              color: i === index ? "var(--tenon-fg)" : "var(--tenon-muted)",
              fontWeight: i === index ? 700 : 400,
              textDecoration: i === index ? "underline" : "none",
              textUnderlineOffset: 4,
            }}
          >
            {s.at}
          </div>
        ))}
      </div>

      {/* Slider */}
      <div className="mb-4 px-1">
        <input
          type="range"
          className="tenon-range"
          min={0}
          max={data.samples.length - 1}
          step={1}
          value={index}
          aria-label={`调节 ${data.parameter}`}
          onChange={(e) => setIndex(Number(e.target.value))}
        />
      </div>

      {/* Highlighted sequence strip */}
      {data.items.length > 0 && active.range && (
        <div className="mb-3">
          <div className="flex flex-wrap gap-1.5 mb-2">
            {data.items.map((item, i) => {
              const inside = i >= active.range!.start && i < active.range!.end;
              return (
                <div key={i} className="flex flex-col items-center gap-1">
                  <div
                    className="w-9 h-9 rounded-lg flex items-center justify-center text-[14px] font-semibold border transition-colors"
                    style={{
                      background: inside ? "var(--tenon-accent)" : "var(--tenon-bg)",
                      color: inside ? "var(--tenon-accent-fg)" : "var(--tenon-fg)",
                      borderColor: inside ? "var(--tenon-accent)" : "var(--tenon-border)",
                    }}
                  >
                    {item}
                  </div>
                  <span className="text-[11px] tabular-nums" style={{ color: "var(--tenon-muted)" }}>
                    {i}
                  </span>
                </div>
              );
            })}
          </div>
          <span className="tenon-badge">
            范围 [{active.range.start}, {active.range.end})
          </span>
        </div>
      )}

      <p className="text-[13.5px] leading-relaxed" style={{ margin: "10px 0 0", color: "var(--tenon-fg)" }}>
        {active.note}
      </p>
    </BlockShell>
  );
}

function StepperView({ data, raw }: { data: StepperComponent; raw: string }) {
  const [stepIndex, setStepIndex] = useState(0);
  const step = data.steps[stepIndex] ?? data.steps[0];
  if (!step) return null;

  return (
    <BlockShell
      title={data.title}
      badge={`步骤 ${stepIndex + 1} / ${data.steps.length}`}
      raw={raw}
    >
      <div className="flex flex-wrap items-center gap-2 mb-4">
        <button
          type="button"
          className="tenon-btn tenon-btn-outline tenon-btn-icon"
          disabled={stepIndex === 0}
          onClick={() => setStepIndex(0)}
          aria-label="第一步"
        >
          <ChevronsLeft size={14} />
        </button>
        <button
          type="button"
          className="tenon-btn tenon-btn-outline"
          disabled={stepIndex === 0}
          onClick={() => setStepIndex((i) => Math.max(0, i - 1))}
        >
          <ChevronLeft size={14} />
          上一步
        </button>
        <button
          type="button"
          className="tenon-btn tenon-btn-primary"
          disabled={stepIndex >= data.steps.length - 1}
          onClick={() => setStepIndex((i) => Math.min(data.steps.length - 1, i + 1))}
        >
          下一步
          <ChevronRight size={14} />
        </button>
        <button
          type="button"
          className="tenon-btn tenon-btn-outline tenon-btn-icon"
          disabled={stepIndex >= data.steps.length - 1}
          onClick={() => setStepIndex(data.steps.length - 1)}
          aria-label="最后一步"
        >
          <ChevronsRight size={14} />
        </button>
      </div>

      {/* Sequence strip */}
      <div className="flex flex-wrap gap-1.5 mb-4">
        {data.items.map((item, i) => {
          const inside = i >= step.range.start && i < step.range.end;
          return (
            <div key={i} className="flex flex-col items-center gap-1">
              <div
                className="w-9 h-9 rounded-lg flex items-center justify-center text-[14px] font-semibold border transition-colors"
                style={{
                  background: inside ? "var(--tenon-accent)" : "var(--tenon-bg)",
                  color: inside ? "var(--tenon-accent-fg)" : "var(--tenon-fg)",
                  borderColor: inside ? "var(--tenon-accent)" : "var(--tenon-border)",
                }}
              >
                {item}
              </div>
              <span className="text-[11px] tabular-nums" style={{ color: "var(--tenon-muted)" }}>
                {i}
              </span>
            </div>
          );
        })}
      </div>

      {step.values.length > 0 && (
        <div className="flex flex-wrap gap-2 mb-3">
          {step.values.map(([k, v]) => (
            <span
              key={k}
              className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-md border text-[12.5px] tabular-nums"
              style={{
                borderColor: "var(--tenon-border-subtle)",
                background: "var(--tenon-panel)",
              }}
            >
              <span style={{ color: "var(--tenon-muted)" }}>{k}</span>
              <strong>{String(v)}</strong>
            </span>
          ))}
        </div>
      )}

      <p
        className="text-[13.5px] leading-relaxed rounded-lg px-3 py-2.5"
        style={{ margin: 0, background: "var(--tenon-panel)", color: "var(--tenon-fg)" }}
      >
        {step.note}
      </p>
    </BlockShell>
  );
}

function QuizView({ data, raw }: { data: QuizComponent; raw: string }) {
  const [selected, setSelected] = useState<number | null>(null);
  const [submitted, setSubmitted] = useState(false);

  const isCorrect = submitted && selected === data.answer;

  return (
    <BlockShell
      title={data.title}
      badge={submitted ? (isCorrect ? "回答正确" : "再想想") : "请选择一项"}
      raw={raw}
    >
      <p className="text-[14.5px] font-medium mb-3" style={{ marginTop: 0 }}>
        {data.question}
      </p>
      <div className="flex flex-col gap-2 mb-4" role="radiogroup" aria-label={data.question}>
        {data.options.map((opt, idx) => {
          const chosen = selected === idx;
          const showCorrect = submitted && idx === data.answer;
          const showWrong = submitted && chosen && idx !== data.answer;
          const borderColor = showCorrect
            ? "var(--tenon-success)"
            : showWrong
              ? "var(--tenon-danger)"
              : chosen
                ? "var(--tenon-accent)"
                : "var(--tenon-border)";
          const bg = showCorrect
            ? "color-mix(in oklab, var(--tenon-success) 10%, var(--tenon-bg))"
            : showWrong
              ? "color-mix(in oklab, var(--tenon-danger) 10%, var(--tenon-bg))"
              : chosen
                ? "var(--tenon-accent-soft)"
                : "var(--tenon-bg)";

          return (
            <label
              key={idx}
              className="flex items-start gap-2.5 px-3 py-2.5 rounded-lg border cursor-pointer transition-colors"
              style={{ borderColor, background: bg }}
            >
              <input
                type="radio"
                className="mt-0.5"
                name={`quiz-${data.title}`}
                checked={chosen}
                disabled={submitted}
                onChange={() => setSelected(idx)}
              />
              <div className="flex-1 min-w-0">
                <div className="flex items-center gap-2 text-[13.5px]">
                  <span>{opt.text}</span>
                  {showCorrect && <CheckCircle2 size={14} style={{ color: "var(--tenon-success)" }} />}
                  {showWrong && <XCircle size={14} style={{ color: "var(--tenon-danger)" }} />}
                </div>
                {/* 答案与反馈严格只在提交后渲染 */}
                {submitted && chosen && (
                  <p className="text-[12.5px] mt-1 mb-0" style={{ color: "var(--tenon-muted)" }}>
                    {opt.feedback}
                  </p>
                )}
              </div>
            </label>
          );
        })}
      </div>

      <div className="flex items-center gap-2">
        {!submitted ? (
          <button
            type="button"
            className="tenon-btn tenon-btn-primary"
            disabled={selected === null}
            onClick={() => setSubmitted(true)}
          >
            提交答案
          </button>
        ) : (
          <button
            type="button"
            className="tenon-btn tenon-btn-outline"
            onClick={() => {
              setSelected(null);
              setSubmitted(false);
            }}
          >
            <RotateCcw size={13} />
            重置
          </button>
        )}
        {submitted && !isCorrect && (
          <span className="text-[12.5px]" style={{ color: "var(--tenon-muted)" }}>
            正确答案：{data.options[data.answer]?.text}
          </span>
        )}
      </div>
    </BlockShell>
  );
}

function PanelView({ data, raw }: { data: PanelComponent; raw: string }) {
  const [mask, setMask] = useState(0);

  const toggle = (i: number) => setMask((m) => m ^ (1 << i));

  let summary = "";
  const selectedRows = data.rows.filter((_, i) => (mask & (1 << i)) !== 0);
  const selectedSum = selectedRows.reduce((acc, r) => acc + r.value, 0);
  const totalSum = data.rows.reduce((acc, r) => acc + r.value, 0);
  if (data.expression === "sum") {
    summary = `已选合计 ${selectedSum}`;
  } else if (data.expression === "remaining") {
    summary = `剩余合计 ${totalSum - selectedSum}`;
  } else {
    summary = `已选 ${selectedRows.length} / ${data.rows.length}`;
  }

  return (
    <BlockShell title={data.title} badge="数据面板" raw={raw}>
      <div className="flex items-center justify-between mb-3 pb-2 border-b" style={{ borderColor: "var(--tenon-border-subtle)" }}>
        <span className="text-[14px] font-semibold tabular-nums" style={{ color: "var(--tenon-accent)" }}>
          {summary}
        </span>
        <button
          type="button"
          className="tenon-btn"
          style={{ height: 26, fontSize: 12 }}
          onClick={() => setMask(0)}
          disabled={mask === 0}
        >
          清空勾选
        </button>
      </div>
      <div
        className="grid gap-2"
        style={{
          gridTemplateColumns: data.columns === 2 ? "repeat(2, minmax(0, 1fr))" : "1fr",
        }}
      >
        {data.rows.map((row, i) => {
          const checked = (mask & (1 << i)) !== 0;
          return (
            <label
              key={row.label}
              className="flex items-center justify-between gap-2 px-3 py-2 rounded-lg border cursor-pointer transition-colors"
              style={{
                borderColor: checked ? "var(--tenon-accent-border)" : "var(--tenon-border)",
                background: checked ? "var(--tenon-accent-soft)" : "var(--tenon-bg)",
              }}
            >
              <span className="inline-flex items-center gap-2 min-w-0 text-[13.5px]">
                <input type="checkbox" checked={checked} onChange={() => toggle(i)} />
                <span className="truncate">{row.label}</span>
              </span>
              <span className="tenon-badge tabular-nums shrink-0">{row.value}</span>
            </label>
          );
        })}
      </div>
    </BlockShell>
  );
}

export function InteractiveBlockView({
  raw,
  kindLabel,
  component,
  problemText,
}: {
  raw: string;
  kindLabel: string | null;
  component: InteractiveComponent | null;
  problemText: string | null;
}) {
  if (!component) {
    return (
      <section
        className="my-5 rounded-xl border p-4"
        style={{
          borderColor: "color-mix(in oklab, var(--tenon-warning) 45%, var(--tenon-border))",
          background: "color-mix(in oklab, var(--tenon-warning) 7%, var(--tenon-bg))",
        }}
      >
        <div className="flex items-center gap-2 text-[13px] font-semibold mb-2" style={{ color: "var(--tenon-warning)" }}>
          <AlertTriangle size={15} />
          {kindLabel ? `${kindLabel}组件未显示` : "tenon-ui 组件未显示"}
        </div>
        {problemText && (
          <p className="text-[12.5px] mb-2" style={{ color: "var(--tenon-muted)", marginTop: 0 }}>
            {problemText}
          </p>
        )}
        <pre
          className="tenon-scroll text-[12px] rounded-lg p-3"
          style={{ background: "var(--tenon-code-bg)", maxHeight: 220 }}
        >
          <code>{raw}</code>
        </pre>
      </section>
    );
  }

  switch (component.type) {
    case "compare":
      return <CompareView data={component} raw={raw} />;
    case "explorer":
      return <ExplorerView data={component} raw={raw} />;
    case "stepper":
      return <StepperView data={component} raw={raw} />;
    case "quiz":
      return <QuizView data={component} raw={raw} />;
    case "panel":
      return <PanelView data={component} raw={raw} />;
  }
}
