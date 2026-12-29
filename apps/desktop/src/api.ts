import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { open as openDialog, save as saveDialog } from "@tauri-apps/plugin-dialog";
import { readText, writeText } from "@tauri-apps/plugin-clipboard-manager";
import type {
  ActiveThemeDto,
  AiSearchContextDto,
  AiStateDto,
  BootstrapDto,
  CaptureIntakeDto,
  CaptureStateDto,
  Collection,
  DocumentModel,
  HistoryEntryDto,
  HomeActivity,
  LoadedDocument,
  MetricsDto,
  MilestoneState,
  ModelPreviewDto,
  OrganizeSnapshotDto,
  PlanDto,
  ProjectMeta,
  ProjectStatus,
  ProjectSummary,
  ProviderDto,
  QuickOpenResult,
  QuoteDraft,
  ResolvedLink,
  ReviewDto,
  Rule,
  SearchHit,
  Settings,
  TreeRow,
  WorkspaceDto,
} from "./types";
import { BUILTIN_THEMES } from "./theme";

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export async function onEvent<T>(
  name: string,
  handler: (payload: T) => void,
): Promise<UnlistenFn> {
  if (!isTauriRuntime()) return () => {};
  return listen<T>(name, (event) => handler(event.payload));
}

export async function pickFolder(title = "选择文件夹"): Promise<string | null> {
  if (!isTauriRuntime()) return null;
  const selected = await openDialog({ directory: true, multiple: false, title });
  return typeof selected === "string" ? selected : null;
}

export async function pickFile(
  title = "选择文件",
  extensions?: string[],
): Promise<string | null> {
  if (!isTauriRuntime()) return null;
  const selected = await openDialog({
    directory: false,
    multiple: false,
    title,
    filters: extensions ? [{ name: "Files", extensions }] : undefined,
  });
  return typeof selected === "string" ? selected : null;
}

export async function pickSavePath(
  title: string,
  defaultPath: string,
  extension: string,
): Promise<string | null> {
  if (!isTauriRuntime()) return null;
  return saveDialog({
    title,
    defaultPath,
    filters: [{ name: extension.toUpperCase(), extensions: [extension] }],
  });
}

export async function copyToClipboard(text: string): Promise<void> {
  if (isTauriRuntime()) {
    await writeText(text);
    return;
  }
  await navigator.clipboard?.writeText(text);
}

export async function readFromClipboard(): Promise<string> {
  if (isTauriRuntime()) {
    return (await readText()) ?? "";
  }
  return (await navigator.clipboard?.readText()) ?? "";
}

function toQuoteInputs(quotes: QuoteDraft[]) {
  return quotes.map((q) => ({
    path: q.path,
    selection: q.selection,
    include_document: q.includeDocument,
    document_source: q.includeDocument ? q.documentSource : null,
  }));
}

export const api = {
  // Workspace & Shell
  getBootstrap: (prefersDark?: boolean) =>
    invoke<BootstrapDto>("get_bootstrap", { prefersDark }),
  openWorkspace: (path: string) => invoke<WorkspaceDto>("open_workspace", { path }),
  closeWorkspace: () => invoke<void>("close_workspace"),
  listTree: () => invoke<TreeRow[]>("list_tree"),
  expandDirectory: (path: string) => invoke<TreeRow[]>("expand_directory", { path }),
  collapseDirectory: (path: string) => invoke<TreeRow[]>("collapse_directory", { path }),
  recordRecentFile: (workspace: string, path: string) =>
    invoke<Settings>("record_recent_file", { workspace, path }),
  quickOpenScan: () => invoke<number>("quick_open_scan"),
  quickOpenQuery: (query: string, limit = 40) =>
    invoke<QuickOpenResult[]>("quick_open_query", { query, limit }),
  updateSettings: (patch: Partial<Settings>) =>
    invoke<Settings>("update_settings", { patch }),
  checkRecentPaths: () => invoke<{ missing: string[] }>("check_recent_paths"),
  removeRecentWorkspace: (path: string) =>
    invoke<Settings>("remove_recent_workspace", { path }),
  removeRecentFile: (path: string) => invoke<Settings>("remove_recent_file", { path }),
  clearRecentWorkspaces: () => invoke<Settings>("clear_recent_workspaces"),
  clearRecentFiles: () => invoke<Settings>("clear_recent_files"),
  revealPath: (path: string) => invoke<void>("reveal_path", { path }),
  openExternalUrl: (url: string) => invoke<void>("open_external_url", { url }),
  openFolderContaining: (filePath: string) =>
    invoke<WorkspaceDto>("open_folder_containing", { filePath }),

  // Documents (strictly read-only reader, ADR 0012)
  readDocument: (path: string) => invoke<LoadedDocument>("read_document", { path }),
  readLocalImage: (url: string) => invoke<string>("read_local_image", { url }),
  searchInDocument: (text: string, query: string) =>
    invoke<{ start: number; end: number }[]>("search_in_document", { text, query }),
  resolveLink: (documentPath: string, url: string) =>
    invoke<ResolvedLink>("resolve_link", { documentPath, url }),
  loadHomeNote: () => invoke<DocumentModel | null>("load_home_note"),

  // Full-text search
  searchVault: (query: string, limit = 30) =>
    invoke<SearchHit[]>("search_vault", { query, limit }),
  searchRecent: (limit = 20) =>
    invoke<SearchHit[]>("search_recent", { limit }),
  searchContextForAi: (query: string, limit = 6) =>
    invoke<AiSearchContextDto>("search_context_for_ai", { query, limit }),

  // Projects & multi-Agent progress sync
  projectList: () => invoke<ProjectSummary[]>("project_list"),
  projectInit: (path: string, name: string, goal: string, tags?: string[]) =>
    invoke<ProjectMeta>("project_init", { path, name, goal, tags }),
  projectRegister: (path: string) => invoke<string>("project_register", { path }),
  projectRemove: (path: string) => invoke<void>("project_remove", { path }),
  projectStatus: (path: string) => invoke<ProjectMeta>("project_status", { path }),
  projectUpdate: (
    path: string,
    payload: {
      agent: string;
      summary: string;
      next_step?: string;
      status?: ProjectStatus;
      goal?: string;
      tags?: string[];
    },
  ) =>
    invoke<ProjectMeta>("project_update", {
      path,
      agent: payload.agent,
      summary: payload.summary,
      nextStep: payload.next_step ?? null,
      status: payload.status ?? null,
      goal: payload.goal ?? null,
      tags: payload.tags ?? null,
    }),
  projectSetMilestone: (
    path: string,
    payload: { id?: string; title: string; state: MilestoneState; note?: string },
  ) =>
    invoke<ProjectMeta>("project_set_milestone", {
      path,
      id: payload.id ?? null,
      title: payload.title,
      state: payload.state,
      note: payload.note ?? null,
    }),

  // Themes
  listThemes: () => invoke<ActiveThemeDto["themes"]>("list_themes"),
  getActiveTheme: (prefersDark?: boolean) =>
    invoke<ActiveThemeDto>("get_active_theme", { prefersDark }),
  selectTheme: (id: string, prefersDark?: boolean) =>
    invoke<ActiveThemeDto>("select_theme", { id, prefersDark }),
  clearThemeError: () => invoke<void>("clear_theme_error"),
  customizeTheme: (baseId: string) => invoke<ActiveThemeDto>("customize_theme", { baseId }),
  importTheme: (path: string) => invoke<ActiveThemeDto>("import_theme", { path }),
  exportTheme: (id: string, targetPath: string) =>
    invoke<void>("export_theme", { id, targetPath }),
  openThemeFile: (id: string) => invoke<void>("open_theme_file", { id }),

  homeActivity: (midnights: number[]) => invoke<HomeActivity>("home_activity", { midnights }),
  homePending: () => invoke<number | null>("home_pending"),

  // Captures
  captureList: () => invoke<CaptureStateDto>("capture_list"),
  captureSetInbox: (path: string) => invoke<CaptureStateDto>("capture_set_inbox", { path }),
  captureSubmitPaths: (paths: string[]) =>
    invoke<CaptureIntakeDto>("capture_submit_paths", { paths }),
  captureConfirmFolderImport: (folderPath: string) =>
    invoke<number>("capture_confirm_folder_import", { folderPath }),
  captureSubmitText: (text: string, html?: string, origin?: string) =>
    invoke<CaptureIntakeDto>("capture_submit_text", { text, html, origin }),
  captureClipboard: () => invoke<CaptureIntakeDto>("capture_clipboard"),
  captureCancel: (id: string) => invoke<void>("capture_cancel", { id }),
  captureRetry: (id: string) => invoke<void>("capture_retry", { id }),
  captureClearFinished: () => invoke<CaptureStateDto>("capture_clear_finished"),
  captureSuggestions: () => invoke<CaptureStateDto["suggestions"]>("capture_suggestions"),
  captureAiReview: (jobId: string, approved?: [string, string]) =>
    invoke<{ prompt: string; provider: string; suggestion: CaptureStateDto["suggestions"][number] | null }>(
      "capture_ai_review", { jobId, approved },
    ),
  captureConfirmSuggestion: (item: CaptureStateDto["suggestions"][number]) =>
    invoke<string>("capture_confirm_suggestion", {
      jobId: item.job_id, notePath: item.note_path, targetId: item.target_id, targetPath: item.target_path,
    }),
  captureHideQuickWindow: () => invoke<void>("capture_hide_quick_window"),

  // AI Assistant
  aiListProviders: () => invoke<ProviderDto[]>("ai_list_providers"),
  aiSetExecutable: (providerId: string, path: string | null) =>
    invoke<void>("ai_set_executable", { providerId, path }),
  aiGetState: () => invoke<AiStateDto>("ai_get_state"),
  aiPreviewContext: (quotes: QuoteDraft[]) =>
    invoke<{
      total_bytes: number;
      budget: "ready" | "needs_confirmation" | "exceeded";
      summaries: string[];
      previews: string[];
    }>("ai_preview_context", { quotes: toQuoteInputs(quotes) }),
  aiNewSession: () => invoke<AiStateDto>("ai_new_session"),
  aiStartOrSend: (
    prompt: string,
    providerId: string | null,
    workspaceAccess: boolean,
    quotes: QuoteDraft[],
  ) =>
    invoke<AiStateDto>("ai_start_or_send", {
      prompt,
      providerId,
      workspaceAccess,
      quotes: toQuoteInputs(quotes),
    }),
  aiCancel: () => invoke<void>("ai_cancel"),
  aiRespondApproval: (approve: boolean) =>
    invoke<AiStateDto>("ai_respond_approval", { approve }),
  aiListHistory: () => invoke<HistoryEntryDto[]>("ai_list_history"),
  aiOpenHistory: (path: string) => invoke<AiStateDto>("ai_open_history", { path }),

  // Organize
  orgLoad: () => invoke<OrganizeSnapshotDto>("org_load"),
  orgRescan: () => invoke<OrganizeSnapshotDto>("org_rescan"),
  orgSaveScope: (
    sources: [string, boolean][],
    targets: string[],
    newTarget: string | null,
    excluded: string[],
  ) =>
    invoke<OrganizeSnapshotDto>("org_save_scope", {
      sources,
      targets,
      newTarget,
      excluded,
    }),
  orgRemoveTarget: (targetId: string) =>
    invoke<OrganizeSnapshotDto>("org_remove_target", { targetId }),
  orgConfirm: (
    path: string,
    targetId: string | null,
    learn: boolean,
    reason: string | null,
  ) => invoke<OrganizeSnapshotDto>("org_confirm", { path, targetId, learn, reason }),
  orgWithdraw: (path: string) => invoke<OrganizeSnapshotDto>("org_withdraw", { path }),
  orgForgetExample: (path: string) =>
    invoke<OrganizeSnapshotDto>("org_forget_example", { path }),
  orgSaveCollection: (name: string, filter: Collection["filter"]) =>
    invoke<OrganizeSnapshotDto>("org_save_collection", { name, filter }),
  orgDeleteCollection: (name: string) =>
    invoke<OrganizeSnapshotDto>("org_delete_collection", { name }),
  orgPreviewRules: (rules: Rule[]) => invoke<ReviewDto>("org_preview_rules", { rules }),
  orgEnableRules: (rules: Rule[]) => invoke<OrganizeSnapshotDto>("org_enable_rules", { rules }),
  orgRollbackRules: () => invoke<OrganizeSnapshotDto>("org_rollback_rules"),
  orgSaveGuidance: (text: string) => invoke<OrganizeSnapshotDto>("org_save_guidance", { text }),
  orgEvaluateMetrics: () => invoke<MetricsDto>("org_evaluate_metrics"),
  orgBuildPlan: () => invoke<PlanDto>("org_build_plan"),
  orgSetMovesEnabled: (enabled: boolean) =>
    invoke<OrganizeSnapshotDto>("org_set_moves_enabled", { enabled }),
  orgMoveSingle: (fromPath: string) =>
    invoke<OrganizeSnapshotDto>("org_move_single", { fromPath }),
  orgUndoSingle: (planId: string) => invoke<OrganizeSnapshotDto>("org_undo_single", { planId }),
  orgMoveBatch: () => invoke<void>("org_move_batch"),
  orgCancelBatch: () => invoke<void>("org_cancel_batch"),
  orgUndoBatch: (batchId: string) => invoke<void>("org_undo_batch", { batchId }),
  orgModelClassifyPreview: (paths: string[]) =>
    invoke<ModelPreviewDto>("org_model_classify_preview", { paths }),
  orgModelRefinePreview: () => invoke<ModelPreviewDto>("org_model_refine_preview"),
  orgRunModelClassify: (paths: string[]) =>
    invoke<string>("org_run_model_classify", { paths }),
  orgExportData: () => invoke<string>("org_export_data"),
  orgClearData: () => invoke<OrganizeSnapshotDto>("org_clear_data"),
  orgOpenDataDir: () => invoke<void>("org_open_data_dir"),
};

/**
 * 仅在浏览器预览 Vite（非 Tauri 容器）时提供的只读演示数据，用于视觉验收与截图。
 * 真实桌面运行中永远走 Tauri Rust IPC。
 */
export function createBrowserPreviewData(): {
  bootstrap: BootstrapDto;
  doc: LoadedDocument;
  captures: CaptureStateDto;
  organize: OrganizeSnapshotDto;
  providers: ProviderDto[];
  ai: AiStateDto;
  projects: ProjectSummary[];
  searchHits: SearchHit[];
} {
  const sampleDoc: LoadedDocument = {
    path: "/demo/Notebook/两条规则.md",
    relative: "两条规则.md",
    name: "两条规则.md",
    is_image: false,
    image_data_url: null,
    model: {
      id: { workspace: "/demo/Notebook", path: "两条规则.md" },
      revision: "demo01",
      plain: false,
      source: "# 两条规则\n\n滑动窗口的演示与对照。",
      headings: [
        { level: 1, title: "两条规则", slug: "两条规则", offset: 0 },
        { level: 2, title: "对照", slug: "对照", offset: 40 },
        { level: 2, title: "改变 K", slug: "改变-k", offset: 120 },
        { level: 2, title: "逐步演示", slug: "逐步演示", offset: 220 },
        { level: 2, title: "自测", slug: "自测", offset: 320 },
      ],
      frontmatter: { format: "yaml", content: "tags: [算法, 滑动窗口]\nupdated: 2026-12-28" },
      images: {},
      interactive_truncated: false,
      blocks: [
        {
          type: "heading",
          level: 1,
          slug: "两条规则",
          offset: 0,
          children: [{ type: "text", value: "两条规则" }],
        },
        {
          type: "paragraph",
          offset: 12,
          children: [
            { type: "text", value: "以 " },
            { type: "inline_code", value: "abaccc" },
            { type: "text", value: " 为例，对比两种常见子串规则，并拖动 " },
            { type: "strong", children: [{ type: "text", value: "K" }] },
            { type: "text", value: " 观察窗口变化。也可跳转到 " },
            {
              type: "link",
              url: "wiki:滑动窗口",
              title: null,
              wiki: true,
              children: [{ type: "text", value: "滑动窗口" }],
            },
            { type: "text", value: "。" },
          ],
        },
        {
          type: "callout",
          kind: "tip",
          label: "提示",
          title: "保持窗口不变量",
          collapsible: true,
          default_open: true,
          offset: 28,
          children: [
            {
              type: "paragraph",
              offset: 30,
              children: [
                {
                  type: "text",
                  value: "每向右移动一次右指针，只需要在违反条件时持续收缩左边界即可维持 O(n) 均摊复杂度。",
                },
              ],
            },
          ],
        },
        {
          type: "heading",
          level: 2,
          slug: "对照",
          offset: 40,
          children: [{ type: "text", value: "对照" }],
        },
        {
          type: "interactive",
          offset: 50,
          raw: "{}",
          kind_label: "对照",
          problem_text: null,
          component: {
            type: "compare",
            title: "两种子串约束对比",
            columns: ["无重复字符", "至多 K 种字符"],
            rows: [
              { label: "状态记录", cells: ["字符集合 Set", "字符频次表 Map"] },
              { label: "收缩条件", cells: ["当前字符已在 Set 中", "Map.size > K"] },
              { label: "复杂度", cells: ["O(n)", "O(n)"] },
            ],
          },
        },
        {
          type: "heading",
          level: 2,
          slug: "改变-k",
          offset: 120,
          children: [{ type: "text", value: "改变 K" }],
        },
        {
          type: "interactive",
          offset: 130,
          raw: "{}",
          kind_label: "参数图解",
          problem_text: null,
          component: {
            type: "explorer",
            title: "至多含 K 种字符的最长连续子串",
            parameter: "K",
            metric: "最长长度",
            unit: null,
            items: ["a", "b", "a", "c", "c", "c"],
            samples: [
              { at: 1, value: 3, range: { start: 3, end: 6 }, note: "只能保留一种字符，最长为 ccc。" },
              { at: 2, value: 4, range: { start: 2, end: 6 }, note: "允许 a 和 c，窗口可以向左扩一位。" },
              { at: 3, value: 6, range: { start: 0, end: 6 }, note: "全串恰好 3 种字符，覆盖整个输入。" },
            ],
          },
        },
        {
          type: "heading",
          level: 2,
          slug: "逐步演示",
          offset: 220,
          children: [{ type: "text", value: "逐步演示" }],
        },
        {
          type: "interactive",
          offset: 230,
          raw: "{}",
          kind_label: "逐步演示",
          problem_text: null,
          component: {
            type: "stepper",
            title: "窗口右扩与左缩回放（K = 2）",
            items: ["a", "b", "a", "c", "c", "c"],
            steps: [
              { range: { start: 0, end: 3 }, values: [["left", 0], ["right", 2], ["kinds", 2]], note: "纳入 aba，仅含 a、b 两种字符，长度 3。" },
              { range: { start: 2, end: 4 }, values: [["left", 2], ["right", 3], ["kinds", 2]], note: "读入 c 后超限，左指针移至 2 移出 b。" },
              { range: { start: 2, end: 6 }, values: [["left", 2], ["right", 5], ["kinds", 2]], note: "连续纳入 c，得到最长合法子串 accc。" },
            ],
          },
        },
        {
          type: "heading",
          level: 2,
          slug: "自测",
          offset: 320,
          children: [{ type: "text", value: "自测" }],
        },
        {
          type: "interactive",
          offset: 330,
          raw: "{}",
          kind_label: "自测",
          problem_text: null,
          component: {
            type: "quiz",
            title: "换一个输入再试试",
            question: "aab 中至多含 2 种字符的最长连续子串有多长？",
            options: [
              { text: "1", feedback: "不只一个字符，窗口可继续扩展。" },
              { text: "2", feedback: "a 和 b 只有两种字符，整串合法。" },
              { text: "3", feedback: "正确：a 与 b 共 2 种字符，整串 aab 长度为 3。" },
            ],
            answer: 2,
          },
        },
      ],
    },
  };

  return {
    bootstrap: {
      version: "0.2.0-alpha",
      theme_id: "dark",
      theme: BUILTIN_THEMES.dark,
      theme_error: null,
      themes: [
        { id: "light", name: "Light", custom: false },
        { id: "dark", name: "Dark", custom: false },
        { id: "paper", name: "Paper", custom: false },
      ],
      startup_path: null,
      data_dir: "/demo/.config/Tenon",
      settings: {
        recent_workspaces: ["/demo/Notebook", "/demo/算法笔记", "/demo/设计资料"],
        inbox: "/demo/Notebook/收件箱",
        home_note: null,
        home_modules: ["captures", "workspaces", "files"],
        excluded_names: ["node_modules"],
        theme: "dark",
        tree_visible: true,
        tree_width: 224,
        assistant_visible: false,
        assistant_width: 340,
        interactive_blocks: true,
        provider: "codex",
        executables: {},
        recent_files: [
          { workspace: "/demo/Notebook", path: "两条规则.md", opened: Math.floor(Date.now() / 1000) - 60 },
          { workspace: "/demo/Notebook", path: "算法/滑动窗口.md", opened: Math.floor(Date.now() / 1000) - 3600 },
          { workspace: "/demo/Notebook", path: "计算机网络/拥塞控制.md", opened: Math.floor(Date.now() / 1000) - 7200 },
          { workspace: "/demo/Notebook", path: "双指针.md", opened: Math.floor(Date.now() / 1000) - 90000 },
        ],
        background: false,
        hotkey: false,
      },
      workspace: {
        root: "/demo/Notebook",
        name: "Notebook",
        rows: [
          { path: "/demo/Notebook/收件箱", relative: "收件箱", name: "收件箱", kind: "directory", depth: 0, expanded: false },
          { path: "/demo/Notebook/算法", relative: "算法", name: "算法", kind: "directory", depth: 0, expanded: true },
          { path: "/demo/Notebook/算法/滑动窗口.md", relative: "算法/滑动窗口.md", name: "滑动窗口.md", kind: "markdown", depth: 1, expanded: false },
          { path: "/demo/Notebook/计算机网络", relative: "计算机网络", name: "计算机网络", kind: "directory", depth: 0, expanded: false },
          { path: "/demo/Notebook/两条规则.md", relative: "两条规则.md", name: "两条规则.md", kind: "markdown", depth: 0, expanded: false },
          { path: "/demo/Notebook/双指针.md", relative: "双指针.md", name: "双指针.md", kind: "markdown", depth: 0, expanded: false },
        ],
      },
    },
    doc: sampleDoc,
    captures: {
      inbox: "/demo/Notebook/收件箱",
      effective_inbox: "/demo/Notebook/收件箱",
      using_default_inbox: false,
      jobs: [
        {
          id: "j1",
          created: Math.floor(Date.now() / 1000) - 120,
          inbox: "/demo/Notebook/收件箱",
          folder: null,
          name: "接收窗口与缓冲区.md",
          origin: { url: "https://example.org/tcp-window" },
          state: "done",
          saved: "/demo/Notebook/收件箱/接收窗口与缓冲区.md",
          article: "/demo/Notebook/收件箱/接收窗口与缓冲区.md",
          error: null,
        },
      ],
      suggestions: [
        {
          job_id: "j1",
          note_path: "收件箱/接收窗口与缓冲区.md",
          target_id: "t_net",
          target_name: "计算机网络",
          target_path: "计算机网络",
          reason: "文件名「接收窗口」命中规则 r_tcp",
        },
      ],
    },
    organize: {
      ready: true,
      workspace_root: "/demo/Notebook",
      data_dir: "/demo/.config/Tenon/organize/demo",
      scope: {
        revision: 2,
        sources: [{ path: "收件箱", recursive: true }],
        targets: [
          { id: "t_algo", path: "算法", name: "算法", new: false },
          { id: "t_net", path: "计算机网络", name: "计算机网络", new: false },
        ],
        excluded: [],
      },
      folders: [
        { path: "收件箱", name: "收件箱", is_dir: true },
        { path: "算法", name: "算法", is_dir: true },
        { path: "计算机网络", name: "计算机网络", is_dir: true },
      ],
      notes: [
        {
          path: "收件箱/最长无重复子串.md",
          name: "最长无重复子串",
          headings: ["思路", "复杂度"],
          tags: ["算法"],
          judgment: {
            kind: "suggest",
            target: "t_algo",
            evidence: [{ rule: "r_algo", target: "t_algo", field: "tag", text: "算法" }],
          },
          decision: null,
          is_example: false,
          example_reason: null,
          in_collections: ["待整理"],
        },
        {
          path: "收件箱/ACK 如何推进.md",
          name: "ACK 如何推进",
          headings: ["累计确认"],
          tags: [],
          judgment: { kind: "unknown" },
          decision: null,
          is_example: false,
          example_reason: null,
          in_collections: ["待整理"],
        },
        {
          path: "收件箱/接收窗口与缓冲区.md",
          name: "接收窗口与缓冲区",
          headings: ["流量控制"],
          tags: ["TCP"],
          judgment: {
            kind: "suggest",
            target: "t_net",
            evidence: [{ rule: "r_tcp", target: "t_net", field: "filename", text: "接收窗口" }],
          },
          decision: { outcome: { target: "t_net" }, revision: "abc" },
          is_example: true,
          example_reason: "涉及 TCP 接收窗口",
          in_collections: ["已确认"],
        },
      ],
      collections: [
        {
          name: "待整理",
          filter: { directories: [], tags: [], heading: "", confirmed: false, targets: [] },
        },
        {
          name: "已确认",
          filter: { directories: [], tags: [], heading: "", confirmed: true, targets: [] },
        },
      ],
      rules: {
        version: 1,
        rules: [
          { id: "r_algo", field: "tag", all: ["算法"], exclude: [], target: "t_algo" },
          { id: "r_tcp", field: "filename", all: ["接收窗口"], exclude: [], target: "t_net" },
        ],
      },
      rule_version: "7b9a4c2f",
      has_previous_rules: true,
      guidance: "优先依据标题与标签区分算法题解和计算机网络协议笔记。",
      has_previous_guidance: false,
      examples: [],
      suspected_renames: [],
      skipped_count: 0,
      question: {
        path: "收件箱/ACK 如何推进.md",
        name: "ACK 如何推进",
        related_count: 1,
        targets: [
          ["t_algo", "算法"],
          ["t_net", "计算机网络"],
        ],
      },
      plan: null,
      moves: {
        enabled: false,
        unsupported_reason: "受控移动仅在 Windows 本地 NTFS 卷可用",
        has_pending: false,
        done: [],
        batches: [],
        batch_running: false,
        batch_progress: null,
      },
      last_error: null,
    },
    providers: [
      {
        id: "codex",
        name: "Codex",
        capabilities: { approvals: true, usage: true },
        install_command: "npm i -g @openai/codex",
        detection: {
          availability: { state: "unknown" },
          version: "0.180.0",
          executable: "codex",
          connection: "Codex CLI (App Server)",
        },
      },
      {
        id: "claude",
        name: "Claude",
        capabilities: { approvals: true, usage: true },
        install_command: "npm i -g @zed-industries/claude-agent-acp",
        detection: {
          availability: { state: "not_installed", hint: "请安装 claude-agent-acp 或手动指定路径" },
          version: null,
          executable: null,
          connection: null,
        },
      },
    ],
    ai: {
      provider_id: "codex",
      provider_name: "Codex",
      status: "idle",
      model: null,
      usage: null,
      quotas: [],
      items: [],
      pending_approval: null,
      read_only_history: false,
      history_id: null,
      workspace_access: false,
      status_label: "就绪",
    },
    projects: [
      {
        root: "/demo/Notebook",
        exists: true,
        error: null,
        meta: {
          version: 1,
          id: "tenon-workbench",
          name: "Tenon 工作台",
          goal: "完成严格只读阅读器、项目空间同步与纯 Rust CJK 全文检索（M-A ~ M-C）",
          status: "active",
          updated_at: Math.floor(Date.now() / 1000) - 90,
          tags: ["Rust", "Tauri", "AI"],
          agents: ["antigravity", "codex"],
          milestones: [
            { id: "m-a", title: "M-A 减法清理（只读阅读器）", state: "done", note: "移除 CodeMirror 6 与编辑写盘" },
            { id: "m-b", title: "M-B 项目空间与 CLI 同步", state: "done", note: ".tenon/project.json + PROGRESS.md" },
            { id: "m-c", title: "M-C CJK 全文检索", state: "doing", note: "接入 Quick Open 与 AI 上下文" },
            { id: "m-d", title: "M-D 分级自动归档与自定义 Provider", state: "todo", note: "后续阶段实现" },
          ],
          logs: [
            {
              timestamp: Math.floor(Date.now() / 1000) - 90,
              agent: "antigravity",
              summary: "完成纯 Rust CJK bigram 增量索引与 tenon project CLI",
              next_step: "完成前端联调与浏览器视觉验收",
            },
            {
              timestamp: Math.floor(Date.now() / 1000) - 2400,
              agent: "codex",
              summary: "完成 ADR 0012 与只读阅读边界审查",
              next_step: "移除桌面端 CodeMirror 依赖",
            },
          ],
        },
      },
    ],
    searchHits: [
      {
        path: "/demo/Notebook/算法/滑动窗口.md",
        relative: "算法/滑动窗口.md",
        name: "滑动窗口.md",
        title: "滑动窗口模板",
        snippet: "…用滑窗维护最长无重复子串，右指针扩张、左指针在频次超限时收缩，时间复杂度 O(n)…",
        score: 26,
        modified_secs: Math.floor(Date.now() / 1000) - 600,
        tags: ["算法", "双指针"],
      },
      {
        path: "/demo/Notebook/计算机网络/拥塞控制.md",
        relative: "计算机网络/拥塞控制.md",
        name: "拥塞控制.md",
        title: "TCP 接收窗口与拥塞控制",
        snippet: "…流量控制通过接收窗口通知发送端剩余缓冲区空间，滑动窗口协议避免队头阻塞…",
        score: 18,
        modified_secs: Math.floor(Date.now() / 1000) - 3600,
        tags: ["网络", "TCP"],
      },
    ],
  };
}
