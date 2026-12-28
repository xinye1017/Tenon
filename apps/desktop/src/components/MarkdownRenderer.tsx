import { useEffect, useState } from "react";
import {
  AlertCircle,
  AlertTriangle,
  BookOpen,
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Copy,
  FileCode2,
  HelpCircle,
  Info,
  Lightbulb,
  Quote,
} from "lucide-react";
import type { DocBlock, DocumentModel, Inline } from "../types";
import { api, copyToClipboard, isTauriRuntime } from "../api";
import { InteractiveBlockView } from "./InteractiveBlocks";

const imageCache = new Map<string, string>();

function LocalImage({
  url,
  alt,
  title,
  resolved,
}: {
  url: string;
  alt: string;
  title: string | null;
  resolved: boolean;
}) {
  const [src, setSrc] = useState<string | null>(() => imageCache.get(url) ?? null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!resolved || !isTauriRuntime() || imageCache.has(url)) return;
    let active = true;
    api
      .readLocalImage(url)
      .then((dataUrl) => {
        imageCache.set(url, dataUrl);
        if (active) setSrc(dataUrl);
      })
      .catch((e) => {
        if (active) setError(String(e));
      });
    return () => {
      active = false;
    };
  }, [url, resolved]);

  if (!resolved) {
    return (
      <span className="tenon-badge" title={url}>
        [未加载图片：{alt || url}]
      </span>
    );
  }
  if (error) {
    return (
      <span className="tenon-badge" style={{ color: "var(--tenon-danger)" }}>
        [图片读取失败：{alt || error}]
      </span>
    );
  }
  if (!src) {
    return (
      <span className="tenon-badge">
        [正在加载图片：{alt}]
      </span>
    );
  }
  return <img src={src} alt={alt} title={title ?? undefined} loading="lazy" />;
}

function CodeBlock({
  lang,
  value,
}: {
  lang: string | null;
  value: string;
}) {
  const [copied, setCopied] = useState(false);

  const handleCopy = async () => {
    await copyToClipboard(value);
    setCopied(true);
    setTimeout(() => setCopied(false), 1500);
  };

  return (
    <div
      className="my-4 rounded-lg border overflow-hidden"
      style={{
        borderColor: "var(--tenon-border-subtle)",
        background: "var(--tenon-code-bg)",
      }}
    >
      <div
        className="flex items-center justify-between px-3 py-1.5 border-b text-[11.5px]"
        style={{
          borderColor: "var(--tenon-border-subtle)",
          color: "var(--tenon-muted)",
        }}
      >
        <span className="font-mono uppercase tracking-wide">{lang || "text"}</span>
        <button
          type="button"
          className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded hover:bg-[var(--tenon-surface-hover)]"
          style={{ color: copied ? "var(--tenon-success)" : "var(--tenon-muted)" }}
          onClick={handleCopy}
          aria-label="复制代码"
        >
          {copied ? <Check size={12} /> : <Copy size={12} />}
          {copied ? "已复制" : "复制"}
        </button>
      </div>
      <pre className="tenon-scroll" style={{ borderRadius: 0 }}>
        <code>{value}</code>
      </pre>
    </div>
  );
}

function calloutMeta(kind: string) {
  switch (kind) {
    case "tip":
    case "hint":
    case "important":
      return { color: "var(--tenon-success)", Icon: Lightbulb };
    case "warning":
    case "caution":
    case "attention":
      return { color: "var(--tenon-warning)", Icon: AlertTriangle };
    case "danger":
    case "error":
    case "failure":
    case "bug":
      return { color: "var(--tenon-danger)", Icon: AlertCircle };
    case "success":
      return { color: "var(--tenon-success)", Icon: CheckCircle2 };
    case "question":
      return { color: "var(--tenon-accent)", Icon: HelpCircle };
    case "example":
      return { color: "var(--tenon-accent)", Icon: BookOpen };
    case "quote":
      return { color: "var(--tenon-muted)", Icon: Quote };
    default:
      return { color: "var(--tenon-info)", Icon: Info };
  }
}

function CalloutBlock({
  kind,
  label,
  title,
  collapsible,
  defaultOpen,
  children,
  onLinkClick,
}: {
  kind: string;
  label: string;
  title: string;
  collapsible: boolean;
  defaultOpen: boolean;
  children: DocBlock[];
  onLinkClick?: (url: string) => void;
}) {
  const [open, setOpen] = useState(collapsible ? defaultOpen : true);
  const { color, Icon } = calloutMeta(kind);

  return (
    <aside
      className="my-4 rounded-xl border px-4 py-3"
      style={{
        borderColor: `color-mix(in oklab, ${color} 32%, var(--tenon-border))`,
        background: `color-mix(in oklab, ${color} 7%, var(--tenon-bg))`,
      }}
    >
      <div
        className="flex items-center gap-2 text-[13.5px] font-semibold select-none"
        style={{ color }}
      >
        {collapsible ? (
          <button
            type="button"
            className="inline-flex items-center gap-1.5 w-full text-left"
            style={{ color }}
            aria-expanded={open}
            onClick={() => setOpen((v) => !v)}
          >
            {open ? <ChevronDown size={15} /> : <ChevronRight size={15} />}
            <Icon size={15} />
            <span>{title || label}</span>
          </button>
        ) : (
          <>
            <Icon size={15} />
            <span>{title || label}</span>
          </>
        )}
      </div>
      {open && children.length > 0 && (
        <div className="mt-2.5 text-[0.95em]">
          <BlockList blocks={children} onLinkClick={onLinkClick} />
        </div>
      )}
    </aside>
  );
}

function FrontMatterCard({ format, content }: { format: string; content: string }) {
  const [open, setOpen] = useState(false);

  return (
    <div
      className="mb-6 rounded-xl border overflow-hidden"
      style={{
        borderColor: "var(--tenon-border-subtle)",
        background: "var(--tenon-panel)",
      }}
    >
      <button
        type="button"
        className="w-full flex items-center justify-between px-3.5 py-2 text-[12px] font-medium hover:bg-[var(--tenon-surface-hover)]"
        style={{ color: "var(--tenon-muted)" }}
        aria-expanded={open}
        onClick={() => setOpen((v) => !v)}
      >
        <span className="inline-flex items-center gap-2">
          <FileCode2 size={13} />
          文档属性（{format.toUpperCase()} Front Matter）
        </span>
        {open ? <ChevronDown size={14} /> : <ChevronRight size={14} />}
      </button>
      {open && (
        <pre
          className="tenon-scroll px-3.5 py-2.5 text-[12px] border-t"
          style={{
            borderColor: "var(--tenon-border-subtle)",
            background: "var(--tenon-code-bg)",
            margin: 0,
            maxHeight: 220,
          }}
        >
          <code>{content}</code>
        </pre>
      )}
    </div>
  );
}

function InlineList({
  inlines,
  onLinkClick,
}: {
  inlines: Inline[];
  onLinkClick?: (url: string) => void;
}) {
  return (
    <>
      {inlines.map((node, i) => {
        switch (node.type) {
          case "text":
            return <span key={i}>{node.value}</span>;
          case "strong":
            return (
              <strong key={i}>
                <InlineList inlines={node.children} onLinkClick={onLinkClick} />
              </strong>
            );
          case "emphasis":
            return (
              <em key={i}>
                <InlineList inlines={node.children} onLinkClick={onLinkClick} />
              </em>
            );
          case "delete":
            return (
              <del key={i}>
                <InlineList inlines={node.children} onLinkClick={onLinkClick} />
              </del>
            );
          case "inline_code":
            return <code key={i}>{node.value}</code>;
          case "inline_math":
            return (
              <code
                key={i}
                style={{
                  background: "var(--tenon-accent-soft)",
                  borderColor: "var(--tenon-accent-border)",
                }}
              >
                ${node.value}$
              </code>
            );
          case "break":
            return <br key={i} />;
          case "link":
            return (
              <a
                key={i}
                href={node.wiki ? `#wiki` : node.url}
                title={node.title ?? (node.wiki ? "内部双链" : node.url)}
                className={node.wiki ? "font-medium" : undefined}
                onClick={(e) => {
                  e.preventDefault();
                  onLinkClick?.(node.url);
                }}
              >
                <InlineList inlines={node.children} onLinkClick={onLinkClick} />
              </a>
            );
          case "image":
            return (
              <LocalImage
                key={i}
                url={node.url}
                alt={node.alt}
                title={node.title}
                resolved={node.resolved}
              />
            );
          case "footnote_reference":
            return (
              <sup key={i}>
                <a
                  href={`#fn-${node.identifier}`}
                  className="text-[0.78em] no-underline px-0.5"
                >
                  [{node.label || node.identifier}]
                </a>
              </sup>
            );
        }
      })}
    </>
  );
}

function BlockList({
  blocks,
  onLinkClick,
}: {
  blocks: DocBlock[];
  onLinkClick?: (url: string) => void;
}) {
  return (
    <>
      {blocks.map((block, i) => {
        switch (block.type) {
          case "heading": {
            const Tag = `h${Math.min(6, Math.max(1, block.level))}` as
              | "h1"
              | "h2"
              | "h3"
              | "h4"
              | "h5"
              | "h6";
            return (
              <Tag key={i} id={block.slug || undefined}>
                <InlineList inlines={block.children} onLinkClick={onLinkClick} />
              </Tag>
            );
          }
          case "paragraph":
            return (
              <p key={i}>
                <InlineList inlines={block.children} onLinkClick={onLinkClick} />
              </p>
            );
          case "blockquote":
            return (
              <blockquote key={i}>
                <BlockList blocks={block.children} onLinkClick={onLinkClick} />
              </blockquote>
            );
          case "callout":
            return (
              <CalloutBlock
                key={i}
                kind={block.kind}
                label={block.label}
                title={block.title}
                collapsible={block.collapsible}
                defaultOpen={block.default_open}
                children={block.children}
                onLinkClick={onLinkClick}
              />
            );
          case "list": {
            const ListTag = block.ordered ? "ol" : "ul";
            return (
              <ListTag key={i} start={block.ordered ? (block.start ?? 1) : undefined}>
                {block.items.map((item, j) =>
                  item.checked !== null ? (
                    <li key={j} className="tenon-task-item">
                      <input
                        type="checkbox"
                        checked={item.checked}
                        readOnly
                        disabled
                        className="mt-1.5 shrink-0"
                        aria-label={item.checked ? "已完成" : "未完成"}
                      />
                      <div className="flex-1 min-w-0">
                        <BlockList blocks={item.children} onLinkClick={onLinkClick} />
                      </div>
                    </li>
                  ) : (
                    <li key={j}>
                      <BlockList blocks={item.children} onLinkClick={onLinkClick} />
                    </li>
                  ),
                )}
              </ListTag>
            );
          }
          case "code":
            return <CodeBlock key={i} lang={block.lang} value={block.value} />;
          case "interactive":
            return (
              <InteractiveBlockView
                key={i}
                raw={block.raw}
                kindLabel={block.kind_label}
                component={block.component}
                problemText={block.problem_text}
              />
            );
          case "table":
            return (
              <div key={i} className="my-4 overflow-x-auto rounded-lg border" style={{ borderColor: "var(--tenon-table-border)" }}>
                <table style={{ border: 0 }}>
                  {block.header.length > 0 && (
                    <thead>
                      <tr>
                        {block.header.map((cell, ci) => (
                          <th
                            key={ci}
                            scope="col"
                            style={{
                              textAlign:
                                block.align[ci] && block.align[ci] !== "none"
                                  ? block.align[ci]
                                  : "left",
                            }}
                          >
                            <InlineList inlines={cell} onLinkClick={onLinkClick} />
                          </th>
                        ))}
                      </tr>
                    </thead>
                  )}
                  <tbody>
                    {block.rows.map((row, ri) => (
                      <tr key={ri}>
                        {row.map((cell, ci) => (
                          <td
                            key={ci}
                            style={{
                              textAlign:
                                block.align[ci] && block.align[ci] !== "none"
                                  ? block.align[ci]
                                  : "left",
                            }}
                          >
                            <InlineList inlines={cell} onLinkClick={onLinkClick} />
                          </td>
                        ))}
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            );
          case "math":
            return (
              <pre
                key={i}
                className="my-4 text-center rounded-lg border"
                style={{
                  background: "var(--tenon-accent-soft)",
                  borderColor: "var(--tenon-accent-border)",
                }}
              >
                <code>{`$$\n${block.value}\n$$`}</code>
              </pre>
            );
          case "thematic_break":
            return <hr key={i} />;
          case "footnote_definition":
            return (
              <div
                key={i}
                id={`fn-${block.identifier}`}
                className="my-2 pl-3 border-l-2 text-[0.9em]"
                style={{
                  borderColor: "var(--tenon-border)",
                  color: "var(--tenon-muted)",
                }}
              >
                <span className="font-semibold mr-2">[{block.label || block.identifier}]</span>
                <BlockList blocks={block.children} onLinkClick={onLinkClick} />
              </div>
            );
          case "unsupported":
            return (
              <pre key={i} className="my-3 text-[12px]">
                <code>{block.raw}</code>
              </pre>
            );
        }
      })}
    </>
  );
}

export function MarkdownRenderer({
  model,
  onLinkClick,
  compact = false,
}: {
  model: DocumentModel;
  onLinkClick?: (url: string) => void;
  compact?: boolean;
}) {
  if (model.plain) {
    return (
      <div className="w-full" style={{ maxWidth: compact ? undefined : "var(--tenon-max-width)", marginInline: "auto" }}>
        <div
          className="mb-3 px-3 py-2 rounded-lg border text-[12.5px] flex items-center gap-2"
          style={{
            borderColor: "color-mix(in oklab, var(--tenon-warning) 40%, var(--tenon-border))",
            background: "color-mix(in oklab, var(--tenon-warning) 8%, var(--tenon-bg))",
            color: "var(--tenon-warning)",
          }}
        >
          <AlertTriangle size={14} />
          大文档或纯文本模式：为控制内存开销，按只读纯文本显示。
        </div>
        <pre
          className="tenon-scroll rounded-lg border p-4 text-[13px] leading-relaxed whitespace-pre-wrap"
          style={{
            borderColor: "var(--tenon-border)",
            background: "var(--tenon-code-bg)",
          }}
        >
          {model.source}
        </pre>
      </div>
    );
  }

  return (
    <article
      className="tenon-prose"
      style={compact ? { fontSize: "13.5px", lineHeight: 1.65, maxWidth: "none" } : undefined}
    >
      {model.frontmatter && (
        <FrontMatterCard
          format={model.frontmatter.format}
          content={model.frontmatter.content}
        />
      )}
      {model.interactive_truncated && (
        <div
          className="mb-4 px-3 py-2 rounded-lg border text-[12.5px]"
          style={{
            borderColor: "var(--tenon-border)",
            background: "var(--tenon-panel)",
            color: "var(--tenon-muted)",
          }}
        >
          本篇包含超过 32 个交互块，超出部分保持源码显示。
        </div>
      )}
      <BlockList blocks={model.blocks} onLinkClick={onLinkClick} />
    </article>
  );
}
