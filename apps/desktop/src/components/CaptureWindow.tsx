import { useState } from "react";
import { ClipboardPaste, Send, X } from "lucide-react";
import { api } from "../api";

export function CaptureWindow() {
  const [text, setText] = useState("");
  const [status, setStatus] = useState<string | null>(null);

  const submit = async () => {
    if (!text.trim()) return;
    try {
      const res = await api.captureSubmitText(text.trim());
      if (res.needs_inbox) {
        setStatus("请先在主窗口选择收件箱。");
        return;
      }
      setText("");
      setStatus(`已加入收藏队列（${res.accepted} 项）。`);
    } catch (e) {
      setStatus(String(e));
    }
  };

  return (
    <div
      className="h-full flex flex-col p-4 gap-3"
      style={{ background: "var(--tenon-bg)", color: "var(--tenon-fg)" }}
    >
      <div className="flex items-center justify-between">
        <span className="text-[13.5px] font-semibold">Tenon 快速收藏</span>
        <button
          type="button"
          className="tenon-btn tenon-btn-icon"
          onClick={() => api.captureHideQuickWindow()}
          aria-label="隐藏收藏小窗"
        >
          <X size={15} />
        </button>
      </div>
      <textarea
        className="flex-1 w-full rounded-lg border p-2.5 text-[13px] resize-none outline-none focus:border-[var(--tenon-accent)]"
        style={{
          borderColor: "var(--tenon-border)",
          background: "var(--tenon-panel)",
          color: "var(--tenon-fg)",
        }}
        placeholder="输入要收藏的笔记片段或粘贴网址…"
        value={text}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
            submit();
          } else if (e.key === "Escape") {
            api.captureHideQuickWindow();
          }
        }}
      />
      <div className="flex items-center justify-between gap-2">
        <span className="text-[12px] truncate" style={{ color: "var(--tenon-muted)" }}>
          {status || "Ctrl+Enter 收藏 · Esc 关闭"}
        </span>
        <div className="flex items-center gap-1.5 shrink-0">
          <button
            type="button"
            className="tenon-btn tenon-btn-outline"
            onClick={async () => {
              try {
                const res = await api.captureClipboard();
                setStatus(
                  res.needs_inbox ? "请先在主窗口选择收件箱。" : `已收藏剪贴板（${res.accepted}）`,
                );
              } catch (e) {
                setStatus(String(e));
              }
            }}
          >
            <ClipboardPaste size={13} />
            剪贴板
          </button>
          <button
            type="button"
            className="tenon-btn tenon-btn-primary"
            disabled={!text.trim()}
            onClick={submit}
          >
            <Send size={13} />
            收藏
          </button>
        </div>
      </div>
    </div>
  );
}
