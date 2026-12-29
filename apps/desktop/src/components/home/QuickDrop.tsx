import { useEffect, useRef, useState, type Dispatch, type SetStateAction } from "react";
import { Check, ClipboardPaste, FolderOpen, Inbox, Paperclip, Sparkles, X } from "lucide-react";
import { api, isTauriRuntime, pickFile, pickFolder } from "../../api";
import type { CaptureJob, CaptureStateDto, Settings } from "../../types";
import { fileName } from "./reading";

type Review = Awaited<ReturnType<typeof api.captureAiReview>> & { id: string };
const phases = {
  done: "已保存",
  failed: "失败",
  cancelled: "已取消",
  accepted: "排队中",
  staged: "准备中",
  extracting: "提取中",
};

export function QuickDrop({
  open,
  showSettings,
  dragging,
  paths,
  setPaths,
  onClose,
  captures,
  setCaptures,
  onOpen,
  settings,
  onSettings,
}: {
  open: boolean;
  showSettings: boolean;
  dragging: boolean;
  paths: string[];
  setPaths: Dispatch<SetStateAction<string[]>>;
  onClose: () => void;
  captures: CaptureStateDto;
  setCaptures: Dispatch<SetStateAction<CaptureStateDto>>;
  onOpen: (path: string) => void;
  settings: Settings;
  onSettings: (patch: Partial<Settings>) => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const input = useRef<HTMLTextAreaElement>(null);
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");
  const [review, setReview] = useState<Review | null>(null);
  const inbox = captures.effective_inbox || captures.inbox;
  const visible = open || dragging;
  useEffect(() => {
    const el = dialog.current;
    if (!el) return;
    if (visible && !el.open) {
      el.showModal();
      if (showSettings) el.querySelector("summary")?.focus();
      else input.current?.focus();
      setMessage("");
      setReview(null);
    } else if (!visible) el.close();
  }, [visible, showSettings]);
  useEffect(() => {
    setReview(null);
  }, [inbox]);
  async function run(task: () => Promise<void>) {
    if (busy) return;
    setMessage("");
    if (!isTauriRuntime()) return setMessage("浏览器示例不写入文件，也不调用 Agent。");
    setBusy(true);
    try {
      await task();
    } catch (e) {
      setMessage(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function submit() {
    if (!inbox) return setMessage("请先选择收件箱。");
    let accepted = 0;
    let skipped = "";
    if (paths.length) {
      const result = await api.captureSubmitPaths(paths);
      accepted += result.accepted;
      setPaths((all) => all.filter((p) => !paths.includes(p)));
      for (const folder of result.folders) {
        if (window.confirm(`复制文件夹「${folder.name}」中的 ${folder.files.length} 个文件到收件箱？`)) {
          accepted += await api.captureConfirmFolderImport(folder.path);
        }
      }
      if (result.skipped.length) skipped = `，跳过 ${result.skipped.length} 项 · ${result.skipped[0]}`;
    }
    if (text.trim()) {
      const result = await api.captureSubmitText(text);
      accepted += result.accepted;
      setText("");
    }
    setMessage(`已加入 ${accepted} 项${skipped}`);
  }

  async function reviewJob(job: CaptureJob, approved?: Review) {
    const data = await api.captureAiReview(job.id, approved && [approved.provider, approved.prompt]);
    const suggestion = data.suggestion;
    if (suggestion) {
      setCaptures((prev) => ({
        ...prev,
        suggestions: [suggestion, ...prev.suggestions.filter((s) => s.job_id !== job.id)],
      }));
      setReview(null);
    } else setReview({ ...data, id: job.id });
  }

  return (
    <dialog
      ref={dialog}
      className="hub-dialog"
      aria-label="快速投递"
      onCancel={(e) => {
        e.preventDefault();
        onClose();
      }}
      onClick={(e) => {
        if (e.target !== dialog.current) return;
        const r = e.currentTarget.getBoundingClientRect();
        if (e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom)
          onClose();
      }}
    >
      <div className="flex flex-col gap-4">
        <div className="flex items-center justify-between">
          <h2 className="text-[16px] font-semibold">{dragging ? "松开以添加文件" : "快速投递"}</h2>
          <button type="button" className="hub-action -mr-2" onClick={onClose} aria-label="关闭投递面板">
            <X size={16} />
          </button>
        </div>
        <form
          onSubmit={(e) => {
            e.preventDefault();
            void run(submit);
          }}
        >
          <div
            className={`hub-compose rounded-xl border p-3 ${dragging ? "border-sage bg-hover" : "border-edge bg-canvas"}`}
          >
            <textarea
              ref={input}
              value={text}
              disabled={busy}
              onChange={(e) => setText(e.target.value)}
              aria-label="链接或文本"
              placeholder="粘贴链接或文本，或拖入文件"
              rows={3}
              className="w-full resize-none bg-transparent placeholder:text-muted"
            />
            {paths.map((path) => (
              <div key={path} className="flex items-center gap-2">
                <Paperclip size={13} />
                <span className="flex-1 truncate" title={path}>
                  {fileName(path)}
                </span>
                <button
                  type="button"
                  className="hub-action"
                  disabled={busy}
                  aria-label={`移除 ${fileName(path)}`}
                  onClick={() => setPaths((prev) => prev.filter((p) => p !== path))}
                >
                  <X size={13} />
                </button>
              </div>
            ))}
            <div className="mt-2 flex items-center gap-1">
              <button
                type="button"
                className="hub-action -ml-2"
                disabled={busy}
                onClick={() =>
                  run(async () => {
                    const file = await pickFile("选择要投递的文件");
                    if (file) setPaths((prev) => [...new Set([...prev, file])]);
                  })
                }
              >
                <Paperclip size={14} />
                文件
              </button>
              <button
                type="button"
                className="hub-action"
                disabled={busy || !inbox}
                onClick={() =>
                  run(async () => {
                    const result = await api.captureClipboard();
                    setMessage(`已从剪贴板投递 ${result.accepted} 项`);
                  })
                }
              >
                <ClipboardPaste size={14} />
                投递剪贴板
              </button>
              <button
                type="submit"
                disabled={busy || !inbox || (!text.trim() && !paths.length)}
                className="ml-auto rounded-lg bg-ink px-4 py-1.5 font-medium text-panel"
              >
                投递
              </button>
            </div>
          </div>
          <p className="mt-2 text-[12px] text-muted">文件按原格式复制，链接和文本保存为 Markdown。</p>
          <button
            type="button"
            disabled={busy}
            className="hub-action -ml-2 mt-1 max-w-full"
            title="更换收件箱"
            onClick={() =>
              run(async () => {
                const folder = await pickFolder("选择收件箱");
                if (folder) setCaptures(await api.captureSetInbox(folder));
              })
            }
          >
            <Inbox size={14} className="shrink-0" />
            <span className="truncate">{inbox || "选择收件箱"}</span>
          </button>
        </form>
        {(busy || message) && (
          <p role="status" className="break-words text-[12px] text-secondary">
            {busy ? "处理中…" : message}
          </p>
        )}
        {!!captures.jobs.length && (
          <section className="border-t border-edge pt-3">
            <div className="mb-1 flex items-center justify-between">
              <h3 className="font-medium">投递记录</h3>
              <button
                type="button"
                disabled={busy}
                className="hub-action -mr-2"
                onClick={() => run(async () => setCaptures(await api.captureClearFinished()))}
              >
                清空已完成
              </button>
            </div>
            <div className="max-h-[32vh] overflow-y-auto">
              {captures.jobs.map((job) => {
                const path = job.article || job.saved;
                const proposal = captures.suggestions.find((s) => s.job_id === job.id);
                const markdown = path && /\.(md|markdown)$/i.test(path);
                return (
                  <div key={job.id} className="py-2">
                    <div className="flex items-center gap-2">
                      <span className="flex-1 truncate" title={job.name}>
                        {job.name}
                      </span>
                      <span className="text-[11px] text-muted">{phases[job.state]}</span>
                      {job.state === "failed" && (
                        <button
                          className="hub-action"
                          disabled={busy}
                          onClick={() => run(() => api.captureRetry(job.id))}
                        >
                          重试
                        </button>
                      )}
                      {["accepted", "staged", "extracting"].includes(job.state) && (
                        <button
                          className="hub-action"
                          disabled={busy}
                          onClick={() => run(() => api.captureCancel(job.id))}
                        >
                          取消
                        </button>
                      )}
                      {path && (
                        <>
                          {markdown && (
                            <button
                              className="hub-action"
                              onClick={() => {
                                onClose();
                                onOpen(path);
                              }}
                            >
                              打开
                            </button>
                          )}
                          <button
                            className="hub-action"
                            aria-label="在文件夹中显示"
                            onClick={() => run(() => api.revealPath(path))}
                          >
                            <FolderOpen size={14} />
                          </button>
                        </>
                      )}
                    </div>
                    {job.error && <p className="break-words text-[12px] text-critical">{job.error}</p>}
                    {proposal && (
                      <div className="my-1 rounded-lg bg-canvas p-2 text-[12px]">
                        <p className="break-all">建议归入 {proposal.target_path}</p>
                        <p className="my-1 break-words text-muted">{proposal.reason}</p>
                        <button
                          type="button"
                          className="hub-action -ml-2"
                          disabled={busy}
                          onClick={() =>
                            run(async () => {
                              setMessage(await api.captureConfirmSuggestion(proposal));
                              const suggestions = await api.captureSuggestions();
                              setCaptures((prev) => ({ ...prev, suggestions }));
                            })
                          }
                        >
                          <Check size={13} />
                          确认归类
                        </button>
                        <span className="text-muted">仅记录，文件仍在收件箱</span>
                      </div>
                    )}
                    {job.state === "done" && markdown && job.inbox === inbox && (
                      <button
                        className="hub-action -ml-2"
                        disabled={busy}
                        onClick={() => run(() => reviewJob(job))}
                      >
                        <Sparkles size={13} />
                        AI 归类建议
                      </button>
                    )}
                    {review?.id === job.id && (
                      <div className="rounded-lg bg-canvas p-3 text-[12px]">
                        <p>将以下片段和类别交给 {review.provider}，仅请求建议。</p>
                        <pre className="my-2 max-h-32 overflow-auto whitespace-pre-wrap break-all">
                          {review.prompt}
                        </pre>
                        <button
                          className="hub-action"
                          disabled={busy}
                          onClick={() => run(() => reviewJob(job, review))}
                        >
                          确认发送
                        </button>
                        <button className="hub-action" onClick={() => setReview(null)}>
                          取消
                        </button>
                      </div>
                    )}
                  </div>
                );
              })}
            </div>
          </section>
        )}
        <details open={showSettings} className="border-t border-edge pt-3 text-[12px] text-secondary">
          <summary className="cursor-pointer">后台与快捷键</summary>
          <label className="mt-3 flex gap-2">
            <input
              type="checkbox"
              checked={settings.background}
              onChange={(e) => onSettings({ background: e.target.checked })}
            />
            关闭窗口时留在系统托盘
          </label>
          <label className="mt-2 flex gap-2">
            <input
              type="checkbox"
              checked={settings.hotkey}
              onChange={(e) => onSettings({ hotkey: e.target.checked })}
            />
            启用全局快捷键 Ctrl+Alt+Space
          </label>
        </details>
      </div>
    </dialog>
  );
}
