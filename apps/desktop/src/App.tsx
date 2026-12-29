import { useCallback, useEffect, useRef, useState } from "react";
import {
  AlertTriangle,
  ArrowLeft,
  ArrowRight,
  Check,
  ChevronDown,
  FileText,
  FolderGit2,
  FolderOpen,
  Home,
  LayoutGrid,
  Maximize2,
  Minimize2,
  Palette,
  PanelLeft,
  PanelRight,
  Search,
  Sparkles,
  X,
} from "lucide-react";
import type {
  ActiveThemeDto,
  AiStateDto,
  CaptureStateDto,
  DocumentModel,
  LoadedDocument,
  OrganizeSnapshotDto,
  ProjectSummary,
  ProviderDto,
  QuoteDraft,
  SearchHit,
  Settings,
  TabItem,
  Theme,
  ThemeEntry,
  TreeRow,
  WorkspaceDto,
} from "./types";
import {
  api,
  createBrowserPreviewData,
  isTauriRuntime,
  onEvent,
  pickFile,
  pickFolder,
  pickSavePath,
} from "./api";
import { applyThemeToDom, BUILTIN_THEMES } from "./theme";
import { FileTree } from "./components/FileTree";
import { QuickOpenDialog } from "./components/QuickOpen";
import { HomeView } from "./components/HomeView";
import { ReaderView } from "./components/ReaderView";
import { OrganizeView } from "./components/OrganizeView";
import { ProjectsView } from "./components/ProjectsView";
import { AssistantSidebar } from "./components/AssistantSidebar";
import { CaptureWindow } from "./components/CaptureWindow";
import { WindowControls, isWindowsTauriRuntime } from "./components/WindowControls";

type CenterView = "home" | "reader" | "organize" | "projects";

const MAX_TABS = 12;

export function App() {
  const isCaptureMini =
    typeof window !== "undefined" &&
    new URLSearchParams(window.location.search).get("window") === "capture";

  if (isCaptureMini) {
    return <CaptureWindow />;
  }

  return <MainShell />;
}

function MainShell() {
  const [ready, setReady] = useState(false);
  const [browserDemo, setBrowserDemo] = useState(false);
  const [settings, setSettings] = useState<Settings | null>(null);
  const [themeId, setThemeId] = useState("light");
  const [themeSetting, setThemeSetting] = useState("light");
  const [theme, setTheme] = useState<Theme>(BUILTIN_THEMES.light);
  const [themes, setThemes] = useState<ThemeEntry[]>([]);
  const [themeError, setThemeError] = useState<string | null>(null);
  const [themeMenuOpen, setThemeMenuOpen] = useState(false);

  const [workspace, setWorkspace] = useState<WorkspaceDto | null>(null);
  const [tabs, setTabs] = useState<TabItem[]>([]);
  const [activeTabId, setActiveTabId] = useState<string | null>(null);
  const [view, setView] = useState<CenterView>("home");
  const [historyStack, setHistoryStack] = useState<string[]>([]);
  const [historyPos, setHistoryPos] = useState(-1);
  const [focusMode, setFocusMode] = useState(false);
  const [windowFocused, setWindowFocused] = useState(true);
  const showWindowControls = isWindowsTauriRuntime();

  const [findOpen, setFindOpen] = useState(false);
  const [tocOpen, setTocOpen] = useState(true);
  const [quickOpen, setQuickOpen] = useState(false);
  const [dragHover, setDragHover] = useState(false);

  const [captures, setCaptures] = useState<CaptureStateDto>({
    inbox: null,
    effective_inbox: "",
    using_default_inbox: true,
    jobs: [],
    suggestions: [],
  });
  const [missingPaths, setMissingPaths] = useState<Set<string>>(new Set());
  const [homeNote, setHomeNote] = useState<DocumentModel | null>(null);

  const [projects, setProjects] = useState<ProjectSummary[]>([]);
  const [demoSearchHits, setDemoSearchHits] = useState<SearchHit[]>([]);
  const [organize, setOrganize] = useState<OrganizeSnapshotDto | null>(null);
  const [providers, setProviders] = useState<ProviderDto[]>([]);
  const [ai, setAi] = useState<AiStateDto>({
    provider_id: "",
    provider_name: "",
    status: "idle",
    model: null,
    usage: null,
    items: [],
    pending_approval: null,
    read_only_history: false,
    history_id: null,
    workspace_access: false,
    status_label: null,
  });
  const [quotes, setQuotes] = useState<QuoteDraft[]>([]);

  const [notice, setNotice] = useState<string | null>(null);
  const [ambiguousLinks, setAmbiguousLinks] = useState<string[] | null>(null);
  const ambiguousDialogRef = useRef<HTMLDialogElement>(null);
  const themeMenuRef = useRef<HTMLDivElement>(null);
  const resizeRef = useRef<{ side: "left" | "right"; startX: number; startW: number } | null>(
    null,
  );

  const showNotice = useCallback((message: string) => {
    setNotice(message);
  }, []);

  useEffect(() => {
    if (!notice) return;
    const t = window.setTimeout(() => setNotice(null), 4200);
    return () => window.clearTimeout(t);
  }, [notice]);

  const activeTab = tabs.find((t) => t.id === activeTabId) ?? null;

  useEffect(() => {
    applyThemeToDom(theme);
  }, [theme]);

  useEffect(() => {
    if (!themeMenuOpen) return;
    const onDown = (e: MouseEvent) => {
      if (themeMenuRef.current && !themeMenuRef.current.contains(e.target as Node)) {
        setThemeMenuOpen(false);
      }
    };
    window.addEventListener("mousedown", onDown);
    return () => window.removeEventListener("mousedown", onDown);
  }, [themeMenuOpen]);

  useEffect(() => {
    const onMove = (e: PointerEvent) => {
      const r = resizeRef.current;
      if (!r || !settings) return;
      const dx = e.clientX - r.startX;
      if (r.side === "left") {
        const next = Math.max(180, Math.min(520, r.startW + dx));
        setSettings((prev) => (prev ? { ...prev, tree_width: next } : prev));
      } else {
        const next = Math.max(260, Math.min(640, r.startW - dx));
        setSettings((prev) => (prev ? { ...prev, assistant_width: next } : prev));
      }
    };
    const onUp = () => {
      if (!resizeRef.current || !settings) return;
      const side = resizeRef.current.side;
      resizeRef.current = null;
      if (isTauriRuntime()) {
        api
          .updateSettings(
            side === "left"
              ? { tree_width: settings.tree_width }
              : { assistant_width: settings.assistant_width },
          )
          .catch(() => {});
      }
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
    return () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
    };
  }, [settings]);

  const refreshProjects = useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      setProjects(await api.projectList());
    } catch (e) {
      showNotice(String(e));
    }
  }, [showNotice]);

  // Bootstrap application
  useEffect(() => {
    const prefersDark = window.matchMedia?.("(prefers-color-scheme: dark)").matches ?? false;
    if (!isTauriRuntime()) {
      const demo = createBrowserPreviewData();
      setBrowserDemo(true);
      setSettings(demo.bootstrap.settings);
      setThemeId(demo.bootstrap.theme_id);
      setThemeSetting(demo.bootstrap.settings.theme);
      setTheme(demo.bootstrap.theme);
      setThemes(demo.bootstrap.themes);
      setWorkspace(demo.bootstrap.workspace);
      setCaptures(demo.captures);
      setOrganize(demo.organize);
      setProviders(demo.providers);
      setAi(demo.ai);
      setProjects(demo.projects);
      setDemoSearchHits(demo.searchHits);
      setTabs([
        {
          id: demo.doc.path,
          path: demo.doc.path,
          relative: demo.doc.relative,
          name: demo.doc.name,
          doc: demo.doc,
          scrollTop: 0,
        },
      ]);
      setActiveTabId(demo.doc.path);
      setView("reader");
      setReady(true);
      return;
    }

    (async () => {
      try {
        const boot = await api.getBootstrap(prefersDark);
        setSettings(boot.settings);
        setThemeId(boot.theme_id);
        setThemeSetting(boot.settings.theme);
        setTheme(boot.theme);
        setThemes(boot.themes);
        setThemeError(boot.theme_error);
        if (boot.workspace) setWorkspace(boot.workspace);

        const [cap, prov, aiState, recentCheck, note, projList] = await Promise.all([
          api.captureList().catch(() => ({
            inbox: null,
            effective_inbox: "",
            using_default_inbox: true,
            jobs: [],
            suggestions: [],
          })),
          api.aiListProviders().catch(() => []),
          api.aiGetState().catch(() => null),
          api.checkRecentPaths().catch(() => ({ missing: [] })),
          api.loadHomeNote().catch(() => null),
          api.projectList().catch(() => []),
        ]);
        setCaptures(cap);
        setProviders(prov);
        if (aiState) setAi(aiState);
        setMissingPaths(new Set(recentCheck.missing));
        setHomeNote(note);
        setProjects(projList);

        if (boot.startup_path) {
          try {
            const ws = await api.openWorkspace(boot.startup_path);
            setWorkspace(ws);
          } catch {
            try {
              const ws = await api.openFolderContaining(boot.startup_path);
              setWorkspace(ws);
              await openDocument(boot.startup_path, true, ws.root);
            } catch (err) {
              showNotice(String(err));
            }
          }
        }
      } catch (e) {
        showNotice(`初始化失败：${String(e)}`);
      } finally {
        setReady(true);
      }
    })();
  }, []);

  // Listen to backend Tauri events
  useEffect(() => {
    if (!isTauriRuntime()) return;
    const unlisteners: (() => void)[] = [];
    onEvent<ActiveThemeDto>("tenon:theme-changed", (dto) => {
      setThemeId(dto.id);
      setThemeSetting(dto.setting);
      setTheme(dto.theme);
      setThemes(dto.themes);
      setThemeError(dto.error);
    }).then((u) => unlisteners.push(u));

    onEvent<CaptureStateDto>("tenon:captures-changed", (dto) => {
      setCaptures(dto);
      api
        .captureSuggestions()
        .then((s) => setCaptures((prev) => ({ ...prev, suggestions: s })))
        .catch(() => {});
    }).then((u) => unlisteners.push(u));

    onEvent<AiStateDto>("tenon:ai-updated", (dto) => setAi(dto)).then((u) =>
      unlisteners.push(u),
    );

    onEvent<OrganizeSnapshotDto>("tenon:organize-updated", (dto) => setOrganize(dto)).then(
      (u) => unlisteners.push(u),
    );

    onEvent("tenon:fs-changed", () => {
      api
        .listTree()
        .then((rows) => setWorkspace((w) => (w ? { ...w, rows } : w)))
        .catch(() => {});
    }).then((u) => unlisteners.push(u));

    onEvent<{ paths?: string[] }>("tauri://drag-drop", async (payload) => {
      setDragHover(false);
      if (!payload.paths || payload.paths.length === 0) return;
      try {
        const intake = await api.captureSubmitPaths(payload.paths);
        if (intake.accepted > 0) {
          showNotice(`已加入 ${intake.accepted} 项收藏任务 → ${intake.inbox_used}`);
        }
        for (const folder of intake.folders) {
          if (
            window.confirm(
              `检测到文件夹「${folder.name}」（含 ${folder.files.length} 个文件）。点击确定导入收件箱副本，取消跳过。`,
            )
          ) {
            await api.captureConfirmFolderImport(folder.path);
          }
        }
        if (intake.skipped.length > 0) {
          showNotice(`跳过 ${intake.skipped.length} 项：${intake.skipped[0]}`);
        }
      } catch (e) {
        showNotice(String(e));
      }
    }).then((u) => unlisteners.push(u));

    onEvent("tauri://drag-enter", () => setDragHover(true)).then((u) =>
      unlisteners.push(u),
    );
    onEvent("tauri://drag-leave", () => setDragHover(false)).then((u) =>
      unlisteners.push(u),
    );

    return () => {
      unlisteners.forEach((fn) => fn());
    };
  }, [showNotice]);

  useEffect(() => {
    if (themeSetting !== "system") return;
    const mq = window.matchMedia("(prefers-color-scheme: dark)");
    const handler = (e: MediaQueryListEvent) => {
      if (isTauriRuntime()) {
        api.selectTheme("system", e.matches).catch(() => {});
      } else {
        setTheme(e.matches ? BUILTIN_THEMES.dark : BUILTIN_THEMES.light);
      }
    };
    mq.addEventListener("change", handler);
    return () => mq.removeEventListener("change", handler);
  }, [themeSetting]);

  const updateSettings = useCallback(
    async (patch: Partial<Settings>) => {
      setSettings((prev) => (prev ? { ...prev, ...patch } : prev));
      if (isTauriRuntime()) {
        try {
          const next = await api.updateSettings(patch);
          setSettings(next);
        } catch (e) {
          showNotice(String(e));
        }
      }
    },
    [showNotice],
  );

  const openDocument = useCallback(
    async (path: string, pushHistory = true, wsRoot?: string) => {
      if (!isTauriRuntime()) {
        setView("reader");
        return;
      }
      try {
        const existing = tabs.find((t) => t.path === path);
        if (existing) {
          setActiveTabId(existing.id);
          setView("reader");
        } else {
          const loaded: LoadedDocument = await api.readDocument(path);
          const item: TabItem = {
            id: loaded.path,
            path: loaded.path,
            relative: loaded.relative,
            name: loaded.name,
            doc: loaded,
            scrollTop: 0,
          };
          setTabs((prev) => {
            const next = [...prev.filter((t) => t.path !== loaded.path), item];
            return next.slice(-MAX_TABS);
          });
          setActiveTabId(item.id);
          setView("reader");
          const root = wsRoot ?? workspace?.root;
          if (root) {
            api
              .recordRecentFile(root, loaded.path)
              .then(setSettings)
              .catch(() => {});
          }
        }
        if (pushHistory) {
          setHistoryStack((stack) => {
            const trimmed = stack.slice(0, historyPos + 1);
            if (trimmed[trimmed.length - 1] === path) return trimmed;
            const next = [...trimmed, path];
            setHistoryPos(next.length - 1);
            return next;
          });
        }
      } catch (e) {
        showNotice(String(e));
      }
    },
    [tabs, workspace?.root, historyPos, showNotice],
  );

  const openWorkspaceByPath = useCallback(
    async (path: string) => {
      if (!isTauriRuntime()) {
        showNotice(`浏览器预览模式：切换工作区 ${path}`);
        return;
      }
      try {
        const ws = await api.openWorkspace(path);
        setWorkspace(ws);
        setTabs([]);
        setActiveTabId(null);
        setOrganize(null);
        setHistoryStack([]);
        setHistoryPos(-1);
        setView("home");
        api.quickOpenScan().catch(() => {});
        const [boot, cap] = await Promise.all([
          api.getBootstrap(),
          api.captureList().catch(() => null),
        ]);
        setSettings(boot.settings);
        if (cap) setCaptures(cap);
        showNotice(`已打开工作区「${ws.name}」`);
      } catch (e) {
        showNotice(String(e));
      }
    },
    [showNotice],
  );

  const handleOpenFolderDialog = useCallback(async () => {
    const path = await pickFolder("选择工作区或 Obsidian 笔记库");
    if (path) await openWorkspaceByPath(path);
  }, [openWorkspaceByPath]);

  const handleLinkClick = useCallback(
    async (url: string) => {
      if (!activeTab || !isTauriRuntime()) {
        showNotice(`链接：${url}`);
        return;
      }
      try {
        const res = await api.resolveLink(activeTab.path, url);
        if (res.kind === "document") {
          await openDocument(res.path);
        } else if (res.kind === "heading") {
          document.getElementById(res.slug)?.scrollIntoView({ behavior: "smooth" });
        } else if (res.kind === "ambiguous") {
          setAmbiguousLinks(res.candidates);
          ambiguousDialogRef.current?.showModal();
        } else if (res.kind === "external") {
          if (window.confirm(`确认在系统浏览器中打开外部链接？\n${res.url}`)) {
            await api.openExternalUrl(res.url);
          }
        } else if (res.kind === "missing") {
          showNotice(`未找到目标笔记：${res.target}`);
        } else {
          showNotice(`已阻止链接：${res.reason}`);
        }
      } catch (e) {
        showNotice(String(e));
      }
    },
    [activeTab, openDocument, showNotice],
  );

  const handleQuoteSelection = useCallback(
    (selection: string) => {
      if (!activeTab) return;
      const draft: QuoteDraft = {
        id: `${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
        path: activeTab.relative,
        selection,
        includeDocument: false,
        documentSource: activeTab.doc.model.source,
      };
      setQuotes((prev) => [...prev, draft]);
      updateSettings({ assistant_visible: true });
      showNotice("已加入 AI 引用草稿");
    },
    [activeTab, updateSettings, showNotice],
  );

  const handleAttachVaultSearch = useCallback(
    async (query: string) => {
      if (!isTauriRuntime()) {
        const q = query.trim().toLowerCase();
        const matches = demoSearchHits.filter(
          (h) =>
            !q ||
            h.title.toLowerCase().includes(q) ||
            h.snippet.toLowerCase().includes(q) ||
            h.tags.some((t) => t.toLowerCase().includes(q)),
        );
        if (matches.length === 0) {
          showNotice("未检索到匹配笔记");
          return;
        }
        const ctx = matches
          .map((h, i) => `${i + 1}. ${h.title} (${h.relative})\n   摘要：${h.snippet}`)
          .join("\n");
        setQuotes((prev) => [
          ...prev,
          {
            id: `search-${Date.now()}`,
            path: query ? `库内检索：${query}` : "最近更新笔记",
            selection: ctx,
            includeDocument: false,
            documentSource: "",
          },
        ]);
        showNotice(`已附带 ${matches.length} 篇相关笔记摘要`);
        return;
      }
      try {
        const res = await api.searchContextForAi(query, 6);
        if (res.hits.length === 0 || !res.context_text) {
          showNotice("未检索到匹配笔记");
          return;
        }
        setQuotes((prev) => [
          ...prev,
          {
            id: `search-${Date.now()}`,
            path: query ? `库内检索：${query}` : "最近更新笔记",
            selection: res.context_text,
            includeDocument: false,
            documentSource: "",
          },
        ]);
        showNotice(`已附带 ${res.hits.length} 篇相关笔记摘要`);
      } catch (e) {
        showNotice(String(e));
      }
    },
    [demoSearchHits, showNotice],
  );

  const handleQuickOpenFiles = useCallback(
    async (query: string) => {
      if (!isTauriRuntime()) {
        const q = query.trim().toLowerCase();
        return (workspace?.rows ?? [])
          .filter((r) => r.kind !== "directory")
          .filter((r) => !q || r.relative.toLowerCase().includes(q))
          .map((r) => ({ path: r.path, relative: r.relative, name: r.name }));
      }
      return api.quickOpenQuery(query, 40);
    },
    [workspace?.rows],
  );

  const handleQuickOpenFulltext = useCallback(
    async (query: string) => {
      if (!isTauriRuntime()) {
        const q = query.trim().toLowerCase();
        return demoSearchHits.filter(
          (h) =>
            !q ||
            h.title.toLowerCase().includes(q) ||
            h.snippet.toLowerCase().includes(q) ||
            h.relative.toLowerCase().includes(q) ||
            h.tags.some((t) => t.toLowerCase().includes(q)),
        );
      }
      return api.searchVault(query, 30);
    },
    [demoSearchHits],
  );

  const handleSelectTheme = async (id: string) => {
    setThemeMenuOpen(false);
    const prefersDark = window.matchMedia?.("(prefers-color-scheme: dark)").matches ?? false;
    if (!isTauriRuntime()) {
      setThemeSetting(id);
      const resolved = id === "system" ? (prefersDark ? "dark" : "light") : id;
      setThemeId(resolved);
      if (resolved in BUILTIN_THEMES) {
        setTheme(BUILTIN_THEMES[resolved as "light" | "dark" | "paper"]);
      }
      return;
    }
    try {
      const dto = await api.selectTheme(id, prefersDark);
      setThemeSetting(dto.setting);
      setThemeId(dto.id);
      setTheme(dto.theme);
      setThemes(dto.themes);
      setThemeError(dto.error);
    } catch (e) {
      showNotice(String(e));
    }
  };

  // Global keyboard shortcuts
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const mod = e.ctrlKey || e.metaKey;
      if (mod && e.key.toLowerCase() === "p") {
        e.preventDefault();
        if (workspace && isTauriRuntime()) api.quickOpenScan().catch(() => {});
        setQuickOpen(true);
      } else if (mod && e.key.toLowerCase() === "o" && !e.shiftKey) {
        e.preventDefault();
        handleOpenFolderDialog();
      } else if (mod && e.key.toLowerCase() === "b") {
        e.preventDefault();
        if (settings) updateSettings({ tree_visible: !settings.tree_visible });
      } else if (mod && e.key.toLowerCase() === "j") {
        e.preventDefault();
        if (settings) updateSettings({ assistant_visible: !settings.assistant_visible });
      } else if (mod && e.key.toLowerCase() === "f" && view === "reader") {
        e.preventDefault();
        setFindOpen(true);
      } else if (mod && e.key.toLowerCase() === "l" && view === "reader") {
        const text = window.getSelection()?.toString().trim();
        if (text) {
          e.preventDefault();
          handleQuoteSelection(text);
        }
      } else if (e.altKey && e.key === "ArrowLeft" && historyPos > 0) {
        e.preventDefault();
        const prevPath = historyStack[historyPos - 1];
        setHistoryPos(historyPos - 1);
        openDocument(prevPath, false);
      } else if (e.altKey && e.key === "ArrowRight" && historyPos < historyStack.length - 1) {
        e.preventDefault();
        const nextPath = historyStack[historyPos + 1];
        setHistoryPos(historyPos + 1);
        openDocument(nextPath, false);
      } else if (e.key === "Escape" && view === "home" && activeTab) {
        setView("reader");
      } else if (mod && e.key.toLowerCase() === "v" && view === "home") {
        const target = e.target as HTMLElement | null;
        if (target && ["INPUT", "TEXTAREA"].includes(target.tagName)) return;
        e.preventDefault();
        if (isTauriRuntime()) {
          api
            .captureClipboard()
            .then((res) => showNotice(`已从剪贴板收藏 ${res.accepted} 项 → ${res.inbox_used}`))
            .catch((err) => showNotice(String(err)));
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    workspace,
    settings,
    view,
    historyPos,
    historyStack,
    activeTab,
    handleOpenFolderDialog,
    updateSettings,
    handleQuoteSelection,
    openDocument,
    showNotice,
  ]);

  const openOrganizeView = async () => {
    setView("organize");
    if (!workspace) return;
    if (isTauriRuntime()) {
      try {
        const snap = await api.orgLoad();
        setOrganize(snap);
      } catch (e) {
        showNotice(String(e));
      }
    }
  };

  const openProjectsView = async () => {
    setView("projects");
    await refreshProjects();
  };

  if (!ready || !settings) {
    return (
      <div className="h-full flex items-center justify-center text-[13px]" style={{ color: "var(--tenon-muted)" }}>
        正在启动 Tenon…
      </div>
    );
  }

  const showTree = Boolean(workspace) && settings.tree_visible && !focusMode;
  const showAssistant = settings.assistant_visible && !focusMode;

  return (
    <div
      className="h-full w-full flex flex-col overflow-hidden select-text"
      style={{ background: "var(--tenon-bg)", color: "var(--tenon-fg)" }}
    >
      {/* Top Toolbar / Integrated Titlebar (Windows frameless via tauri.windows.conf.json) */}
      <header
        data-tauri-drag-region
        data-window-focused={windowFocused ? "true" : "false"}
        className={`h-[44px] shrink-0 border-b flex items-center gap-2 select-none ${
          showWindowControls ? "pl-2.5 pr-0" : "px-2.5"
        }`}
        style={{
          borderColor: "var(--tenon-border-subtle)",
          background: "var(--tenon-panel)",
        }}
      >
        {/* Left cluster */}
        <div className="flex items-center gap-1 min-w-0 shrink tenon-header-dim" data-tauri-drag-region>
          <button
            type="button"
            className="tenon-btn tenon-btn-icon"
            style={{
              background: view === "home" ? "var(--tenon-surface-active)" : undefined,
              color: view === "home" ? "var(--tenon-accent)" : undefined,
            }}
            onClick={() => {
              if (view === "home" && activeTab) setView("reader");
              else {
                setView("home");
                if (isTauriRuntime()) {
                  api
                    .captureSuggestions()
                    .then((s) => setCaptures((prev) => ({ ...prev, suggestions: s })))
                    .catch(() => {});
                }
              }
            }}
            title="主页"
            aria-label="主页"
          >
            <Home size={15} />
          </button>

          {workspace && (
            <>
              <button
                type="button"
                className="tenon-btn tenon-btn-icon"
                style={{
                  background: showTree ? "var(--tenon-surface-active)" : undefined,
                }}
                onClick={() => updateSettings({ tree_visible: !settings.tree_visible })}
                title="切换文件树 (Ctrl+B)"
                aria-label="切换文件树"
              >
                <PanelLeft size={15} />
              </button>
              <button
                type="button"
                className="tenon-btn tenon-btn-icon"
                disabled={historyPos <= 0}
                onClick={() => {
                  const p = historyStack[historyPos - 1];
                  setHistoryPos(historyPos - 1);
                  openDocument(p, false);
                }}
                title="后退 (Alt+←)"
                aria-label="后退"
              >
                <ArrowLeft size={14} />
              </button>
              <button
                type="button"
                className="tenon-btn tenon-btn-icon"
                disabled={historyPos >= historyStack.length - 1}
                onClick={() => {
                  const p = historyStack[historyPos + 1];
                  setHistoryPos(historyPos + 1);
                  openDocument(p, false);
                }}
                title="前进 (Alt+→)"
                aria-label="前进"
              >
                <ArrowRight size={14} />
              </button>

              <div
                className="flex items-center gap-1.5 ml-1 min-w-0 text-[13px]"
                data-tauri-drag-region
              >
                <span
                  className="font-semibold truncate max-w-[120px] xl:max-w-[160px]"
                  data-tauri-drag-region
                >
                  {workspace.name}
                </span>
                {activeTab && view === "reader" && (
                  <>
                    <span
                      className="hidden sm:inline"
                      style={{ color: "var(--tenon-muted)" }}
                      data-tauri-drag-region
                    >
                      /
                    </span>
                    <span
                      className="hidden sm:inline truncate max-w-[160px] xl:max-w-[240px]"
                      style={{ color: "var(--tenon-muted)" }}
                      data-tauri-drag-region
                    >
                      {activeTab.relative}
                    </span>
                  </>
                )}
              </div>
            </>
          )}

          {!workspace && (
            <div className="flex items-center gap-2 ml-1" data-tauri-drag-region>
              <span className="text-[13.5px] font-semibold" data-tauri-drag-region>
                Tenon · 榫
              </span>
            </div>
          )}

          {browserDemo && (
            <span
              className="tenon-badge ml-2 shrink-0"
              style={{
                color: "var(--tenon-accent)",
                borderColor: "var(--tenon-accent-border)",
                background: "var(--tenon-accent-soft)",
              }}
            >
              浏览器预览模式
            </span>
          )}
        </div>

        {/* Left drag spacer guarantees draggable blank area in all window states */}
        <div className="flex-1 min-w-2 self-stretch" data-tauri-drag-region aria-hidden="true" />

        {/* Center Quick Open + Fulltext Search trigger (hidden below lg so 800x600 stays clean) */}
        {workspace && (
          <>
            <button
              type="button"
              className="hidden lg:flex items-center justify-between gap-3 px-3 h-7 rounded-lg border text-[12px] min-w-[180px] xl:min-w-[215px] shrink-0 transition-colors hover:border-[var(--tenon-accent-border)] tenon-header-dim"
              style={{
                borderColor: "var(--tenon-border)",
                background: "var(--tenon-bg)",
                color: "var(--tenon-muted)",
              }}
              onClick={() => {
                if (isTauriRuntime()) api.quickOpenScan().catch(() => {});
                setQuickOpen(true);
              }}
            >
              <span className="inline-flex items-center gap-1.5">
                <Search size={12.5} />
                跳转 / 全文检索…
              </span>
              <kbd className="text-[10.5px] opacity-75">Ctrl+P</kbd>
            </button>
            <div
              className="hidden lg:block flex-1 min-w-2 self-stretch"
              data-tauri-drag-region
              aria-hidden="true"
            />
          </>
        )}

        {/* Right cluster */}
        <div className="flex items-center gap-1 shrink-0 tenon-header-dim">
          <button
            type="button"
            className="tenon-btn"
            style={{
              height: 28,
              fontSize: 12.5,
              paddingInline: 8,
              background: view === "projects" ? "var(--tenon-surface-active)" : undefined,
              color: view === "projects" ? "var(--tenon-accent)" : undefined,
            }}
            onClick={openProjectsView}
            title="项目"
            aria-label="项目"
          >
            <FolderGit2 size={13.5} />
            <span className="hidden lg:inline">项目</span>
          </button>

          {workspace && (
            <>
              <button
                type="button"
                className="tenon-btn"
                style={{
                  height: 28,
                  fontSize: 12.5,
                  paddingInline: 8,
                  background: view === "organize" ? "var(--tenon-surface-active)" : undefined,
                  color: view === "organize" ? "var(--tenon-accent)" : undefined,
                }}
                onClick={openOrganizeView}
                title="异常队列"
                aria-label="异常队列"
              >
                <LayoutGrid size={13.5} />
                <span className="hidden lg:inline">异常队列</span>
              </button>
              <button
                type="button"
                className="tenon-btn tenon-btn-icon"
                title={focusMode ? "退出专注模式" : "专注阅读"}
                aria-label="切换专注模式"
                onClick={() => setFocusMode((v) => !v)}
              >
                {focusMode ? <Minimize2 size={14} /> : <Maximize2 size={14} />}
              </button>
            </>
          )}

          {/* Theme dropdown */}
          <div className="relative" ref={themeMenuRef}>
            <button
              type="button"
              className="tenon-btn"
              style={{ height: 28, paddingInline: 8 }}
              onClick={() => setThemeMenuOpen((v) => !v)}
              title="切换主题"
              aria-label="切换主题"
              aria-expanded={themeMenuOpen}
            >
              <Palette size={14} />
              <ChevronDown size={11} />
            </button>
            {themeMenuOpen && (
              <div
                role="menu"
                className="absolute right-0 top-[calc(100%+6px)] z-50 w-48 rounded-xl border p-1.5 flex flex-col gap-0.5"
                style={{
                  background: "var(--tenon-bg)",
                  borderColor: "var(--tenon-border)",
                  boxShadow: "var(--tenon-shadow-lg)",
                }}
              >
                <button
                  type="button"
                  className="tenon-btn justify-between w-full"
                  style={{ height: 28, fontSize: 12.5 }}
                  onClick={() => handleSelectTheme("system")}
                >
                  <span>跟随系统</span>
                  {themeSetting === "system" && <Check size={13} />}
                </button>
                <div className="my-1 border-t" style={{ borderColor: "var(--tenon-border-subtle)" }} />
                {themes.map((t) => (
                  <button
                    key={t.id}
                    type="button"
                    className="tenon-btn justify-between w-full"
                    style={{ height: 28, fontSize: 12.5 }}
                    onClick={() => handleSelectTheme(t.id)}
                  >
                    <span className="truncate">{t.name}</span>
                    {themeSetting === t.id && <Check size={13} />}
                  </button>
                ))}
                {isTauriRuntime() && (
                  <>
                    <div className="my-1 border-t" style={{ borderColor: "var(--tenon-border-subtle)" }} />
                    <button
                      type="button"
                      className="tenon-btn justify-start w-full"
                      style={{ height: 27, fontSize: 12 }}
                      onClick={async () => {
                        setThemeMenuOpen(false);
                        const dto = await api.customizeTheme(themeId);
                        setTheme(dto.theme);
                        setThemes(dto.themes);
                        setThemeId(dto.id);
                        setThemeSetting(dto.setting);
                        showNotice("已创建自定义主题副本");
                      }}
                    >
                      复制当前主题并编辑
                    </button>
                    <button
                      type="button"
                      className="tenon-btn justify-start w-full"
                      style={{ height: 27, fontSize: 12 }}
                      onClick={async () => {
                        setThemeMenuOpen(false);
                        const file = await pickFile("导入 TOML 主题", ["toml"]);
                        if (file) {
                          try {
                            const dto = await api.importTheme(file);
                            setTheme(dto.theme);
                            setThemes(dto.themes);
                            setThemeId(dto.id);
                            setThemeSetting(dto.setting);
                            showNotice("已导入主题");
                          } catch (e) {
                            showNotice(String(e));
                          }
                        }
                      }}
                    >
                      导入主题…
                    </button>
                    <button
                      type="button"
                      className="tenon-btn justify-start w-full"
                      style={{ height: 27, fontSize: 12 }}
                      onClick={async () => {
                        setThemeMenuOpen(false);
                        const dst = await pickSavePath("导出主题", `${themeId}.toml`, "toml");
                        if (dst) {
                          await api.exportTheme(themeId, dst);
                          showNotice("已导出主题");
                        }
                      }}
                    >
                      导出当前主题…
                    </button>
                  </>
                )}
              </div>
            )}
          </div>

          <button
            type="button"
            className="tenon-btn"
            style={{ height: 28, fontSize: 12.5, paddingInline: 8 }}
            onClick={handleOpenFolderDialog}
            title="打开文件夹"
            aria-label="打开文件夹"
          >
            <FolderOpen size={14} />
            <span className="hidden lg:inline">打开文件夹</span>
          </button>

          <button
            type="button"
            className="tenon-btn tenon-btn-icon"
            style={{
              background: showAssistant ? "var(--tenon-surface-active)" : undefined,
              color: showAssistant ? "var(--tenon-accent)" : undefined,
            }}
            onClick={() => updateSettings({ assistant_visible: !settings.assistant_visible })}
            title="AI 助手 (Ctrl+J)"
            aria-label="切换 AI 助手"
          >
            <PanelRight size={15} />
          </button>
        </div>

        {/* Flush top-right Windows caption controls (renders null outside Windows Tauri) */}
        <WindowControls onFocusChange={setWindowFocused} />
      </header>

      {/* Theme error banner */}
      {themeError && (
        <div
          className="px-4 py-2 border-b text-[12.5px] flex items-center justify-between gap-3 shrink-0"
          style={{
            borderColor: "color-mix(in oklab, var(--tenon-danger) 35%, var(--tenon-border))",
            background: "color-mix(in oklab, var(--tenon-danger) 8%, var(--tenon-bg))",
            color: "var(--tenon-danger)",
          }}
        >
          <span className="inline-flex items-center gap-2 min-w-0 truncate">
            <AlertTriangle size={14} />
            主题加载失败（已保留上一可用主题）：{themeError}
          </span>
          <button
            type="button"
            className="tenon-btn tenon-btn-icon"
            style={{ width: 22, height: 22 }}
            onClick={() => {
              setThemeError(null);
              if (isTauriRuntime()) api.clearThemeError().catch(() => {});
            }}
            aria-label="关闭主题错误提示"
          >
            <X size={13} />
          </button>
        </div>
      )}

      {/* Main 3-pane body */}
      <div className="flex-1 flex min-h-0 overflow-hidden">
        {showTree && workspace && (
          <>
            <div style={{ width: settings.tree_width }} className="shrink-0 h-full overflow-hidden">
              <FileTree
                workspaceName={workspace.name}
                rows={workspace.rows}
                activePath={activeTab?.path ?? null}
                onToggleDir={async (row: TreeRow) => {
                  if (!isTauriRuntime()) return;
                  const rows = row.expanded
                    ? await api.collapseDirectory(row.path)
                    : await api.expandDirectory(row.path);
                  setWorkspace((w) => (w ? { ...w, rows } : w));
                }}
                onOpenFile={(row: TreeRow) => openDocument(row.path)}
                onOpenQuickOpen={() => {
                  if (isTauriRuntime()) api.quickOpenScan().catch(() => {});
                  setQuickOpen(true);
                }}
                onRefresh={() => {
                  if (isTauriRuntime()) {
                    api
                      .listTree()
                      .then((rows) => setWorkspace((w) => (w ? { ...w, rows } : w)))
                      .catch(() => {});
                  }
                }}
              />
            </div>
            <div
              className="tenon-resize-handle"
              onPointerDown={(e) => {
                resizeRef.current = {
                  side: "left",
                  startX: e.clientX,
                  startW: settings.tree_width,
                };
              }}
            />
          </>
        )}

        {/* Center workspace stage */}
        <main className="flex-1 min-w-0 h-full flex flex-col overflow-hidden">
          {view === "reader" && tabs.length >= 2 && (
            <div
              className="h-[34px] shrink-0 border-b flex items-center overflow-x-auto px-1 gap-0.5 select-none"
              style={{
                borderColor: "var(--tenon-border-subtle)",
                background: "var(--tenon-panel)",
              }}
              role="tablist"
            >
              {tabs.map((t) => {
                const active = t.id === activeTabId;
                return (
                  <div
                    key={t.id}
                    role="tab"
                    aria-selected={active}
                    className="group relative flex items-center gap-1.5 h-full px-3 text-[12.5px] shrink-0 cursor-pointer transition-colors"
                    style={{
                      background: active ? "var(--tenon-bg)" : "transparent",
                      color: active ? "var(--tenon-fg)" : "var(--tenon-muted)",
                      fontWeight: active ? 550 : 400,
                      maxWidth: 190,
                    }}
                    onClick={() => setActiveTabId(t.id)}
                  >
                    <FileText size={12.5} className="shrink-0" />
                    <span className="truncate">{t.name}</span>
                    <button
                      type="button"
                      className="ml-1 p-0.5 rounded opacity-50 hover:opacity-100 hover:bg-[var(--tenon-surface-hover)]"
                      aria-label={`关闭 ${t.name}`}
                      onClick={(e) => {
                        e.stopPropagation();
                        setTabs((prev) => {
                          const next = prev.filter((item) => item.id !== t.id);
                          if (activeTabId === t.id) {
                            setActiveTabId(next[next.length - 1]?.id ?? null);
                            if (next.length === 0) setView("home");
                          }
                          return next;
                        });
                      }}
                    >
                      <X size={11.5} />
                    </button>
                    {active && (
                      <span
                        aria-hidden="true"
                        className="absolute bottom-0 inset-x-0 h-[2px]"
                        style={{ background: "var(--tenon-accent)" }}
                      />
                    )}
                  </div>
                );
              })}
            </div>
          )}

          <div className="flex-1 min-h-0 overflow-hidden">
            {view === "home" && (
              <HomeView
                settings={settings}
                captures={captures}
                missingPaths={missingPaths}
                homeNote={homeNote}
                canReturnToDoc={Boolean(activeTab)}
                activeDocName={activeTab?.name ?? null}
                onReturnToDoc={() => setView("reader")}
                onOpenFolder={handleOpenFolderDialog}
                onOpenWorkspace={openWorkspaceByPath}
                onOpenRecentFile={async (wsRoot, rel) => {
                  const sep = wsRoot.includes("\\") ? "\\" : "/";
                  await openWorkspaceByPath(wsRoot);
                  await openDocument(`${wsRoot}${sep}${rel}`, true, wsRoot);
                }}
                onRemoveRecentWorkspace={async (path) => {
                  if (isTauriRuntime()) setSettings(await api.removeRecentWorkspace(path));
                }}
                onRemoveRecentFile={async (path) => {
                  if (isTauriRuntime()) setSettings(await api.removeRecentFile(path));
                }}
                onClearRecentWorkspaces={async () => {
                  if (isTauriRuntime()) setSettings(await api.clearRecentWorkspaces());
                }}
                onClearRecentFiles={async () => {
                  if (isTauriRuntime()) setSettings(await api.clearRecentFiles());
                }}
                onPickInbox={async () => {
                  const folder = await pickFolder("选择收件箱文件夹");
                  if (folder && isTauriRuntime()) {
                    try {
                      setCaptures(await api.captureSetInbox(folder));
                      showNotice("已设置收件箱");
                    } catch (e) {
                      showNotice(String(e));
                    }
                  }
                }}
                onCaptureClipboard={async () => {
                  if (!isTauriRuntime()) return showNotice("浏览器预览模式不执行写盘收藏");
                  try {
                    const res = await api.captureClipboard();
                    showNotice(`已从剪贴板收藏 ${res.accepted} 项 → ${res.inbox_used}`);
                  } catch (e) {
                    showNotice(String(e));
                  }
                }}
                onSubmitText={async (text) => {
                  if (!isTauriRuntime()) return showNotice("浏览器预览模式不执行写盘收藏");
                  try {
                    const res = await api.captureSubmitText(text);
                    showNotice(`已加入收藏队列（${res.accepted} 项）→ ${res.inbox_used}`);
                  } catch (e) {
                    showNotice(String(e));
                  }
                }}
                onCancelJob={(id) => api.captureCancel(id).catch(() => {})}
                onRetryJob={(id) => api.captureRetry(id).catch(() => {})}
                onClearFinishedJobs={() =>
                  api.captureClearFinished().then(setCaptures).catch(() => {})
                }
                onConfirmSuggestion={async (jobId) => {
                  const msg = await api.captureConfirmSuggestion(jobId);
                  showNotice(msg);
                  const s = await api.captureSuggestions().catch(() => []);
                  setCaptures((prev) => ({ ...prev, suggestions: s }));
                }}
                onRevealPath={(path) => api.revealPath(path).catch(() => {})}
                onOpenPathInWorkspace={async (path) => {
                  if (!isTauriRuntime()) return;
                  if (workspace && path.startsWith(workspace.root)) {
                    await openDocument(path);
                  } else {
                    const ws = await api.openFolderContaining(path);
                    setWorkspace(ws);
                    await openDocument(path, true, ws.root);
                  }
                }}
                onUpdateSettings={updateSettings}
                onOpenQuickOpen={() => setQuickOpen(true)}
                onDragOverHint={dragHover}
              />
            )}

            {view === "reader" && activeTab && (
              <ReaderView
                tab={activeTab}
                findOpen={findOpen}
                onToggleFind={setFindOpen}
                tocOpen={tocOpen}
                onToggleToc={() => setTocOpen((v) => !v)}
                onLinkClick={handleLinkClick}
                onQuoteSelection={handleQuoteSelection}
                onRevealPath={(path) =>
                  isTauriRuntime()
                    ? api.revealPath(path).catch(() => {})
                    : showNotice(`浏览器预览模式：定位 ${path}`)
                }
                onNotify={showNotice}
              />
            )}

            {view === "reader" && !activeTab && (
              <div className="h-full flex flex-col items-center justify-center gap-3" style={{ color: "var(--tenon-muted)" }}>
                <Sparkles size={24} style={{ opacity: 0.4 }} />
                <div className="text-[14px]">从左侧文件树选择一篇笔记，或按 Ctrl+P 快速跳转与全文检索</div>
              </div>
            )}

            {view === "projects" && (
              <ProjectsView
                projects={projects}
                onRefresh={refreshProjects}
                onInitProject={async (name, goal) => {
                  if (!isTauriRuntime()) return showNotice("浏览器预览模式不创建项目目录");
                  const dir = await pickFolder("选择要初始化为项目空间的目录");
                  if (!dir) return;
                  try {
                    await api.projectInit(dir, name, goal);
                    await refreshProjects();
                    showNotice("已初始化项目空间并生成 PROGRESS.md");
                  } catch (e) {
                    showNotice(String(e));
                  }
                }}
                onRegisterProject={async () => {
                  if (!isTauriRuntime()) return showNotice("浏览器预览模式不修改项目注册表");
                  const dir = await pickFolder("选择已有 .tenon/project.json 的目录");
                  if (!dir) return;
                  try {
                    await api.projectRegister(dir);
                    await refreshProjects();
                    showNotice("已登记项目空间");
                  } catch (e) {
                    showNotice(String(e));
                  }
                }}
                onRemoveProject={async (root) => {
                  if (!isTauriRuntime()) {
                    setProjects((prev) => prev.filter((p) => p.root !== root));
                    return;
                  }
                  await api.projectRemove(root);
                  await refreshProjects();
                  showNotice("已从注册表移除（磁盘文件未改动）");
                }}
                onOpenWorkspace={openWorkspaceByPath}
                onUpdateProgress={async (root, payload) => {
                  if (!isTauriRuntime()) {
                    setProjects((prev) =>
                      prev.map((p) =>
                        p.root === root && p.meta
                          ? {
                              ...p,
                              meta: {
                                ...p.meta,
                                status: payload.status ?? p.meta.status,
                                updated_at: Math.floor(Date.now() / 1000),
                                logs: [
                                  {
                                    timestamp: Math.floor(Date.now() / 1000),
                                    agent: payload.agent,
                                    summary: payload.summary,
                                    next_step: payload.next_step,
                                  },
                                  ...p.meta.logs,
                                ],
                              },
                            }
                          : p,
                      ),
                    );
                    showNotice("浏览器预览模式：已模拟同步进度");
                    return;
                  }
                  try {
                    await api.projectUpdate(root, payload);
                    await refreshProjects();
                    showNotice("已更新进度并同步 PROGRESS.md");
                  } catch (e) {
                    showNotice(String(e));
                  }
                }}
                onSetMilestone={async (root, payload) => {
                  if (!isTauriRuntime()) {
                    setProjects((prev) =>
                      prev.map((p) => {
                        if (p.root !== root || !p.meta) return p;
                        const exists = p.meta.milestones.some((m) => m.id === payload.id);
                        const milestones = exists
                          ? p.meta.milestones.map((m) =>
                              m.id === payload.id ? { ...m, state: payload.state } : m,
                            )
                          : [
                              ...p.meta.milestones,
                              {
                                id: `m${p.meta.milestones.length + 1}`,
                                title: payload.title,
                                state: payload.state,
                                note: payload.note ?? "",
                              },
                            ];
                        return { ...p, meta: { ...p.meta, milestones } };
                      }),
                    );
                    return;
                  }
                  try {
                    await api.projectSetMilestone(root, payload);
                    await refreshProjects();
                  } catch (e) {
                    showNotice(String(e));
                  }
                }}
              />
            )}

            {view === "organize" && (
              <OrganizeView
                snapshot={organize}
                onReload={openOrganizeView}
                onUpdate={setOrganize}
                onOpenNote={async (relPath) => {
                  if (!workspace) return;
                  const sep = workspace.root.includes("\\") ? "\\" : "/";
                  await openDocument(`${workspace.root}${sep}${relPath}`);
                }}
                onNotify={showNotice}
              />
            )}
          </div>
        </main>

        {/* Right AI Sidebar */}
        {showAssistant && (
          <>
            <div
              className="tenon-resize-handle"
              onPointerDown={(e) => {
                resizeRef.current = {
                  side: "right",
                  startX: e.clientX,
                  startW: settings.assistant_width,
                };
              }}
            />
            <div
              style={{ width: settings.assistant_width }}
              className="shrink-0 h-full overflow-hidden"
            >
              <AssistantSidebar
                ai={ai}
                providers={providers}
                selectedProvider={settings.provider}
                quotes={quotes}
                workspaceOpen={Boolean(workspace)}
                onSelectProvider={(id) => updateSettings({ provider: id })}
                onToggleQuoteDoc={(id) =>
                  setQuotes((prev) =>
                    prev.map((q) =>
                      q.id === id ? { ...q, includeDocument: !q.includeDocument } : q,
                    ),
                  )
                }
                onRemoveQuote={(id) => setQuotes((prev) => prev.filter((q) => q.id !== id))}
                onClearQuotes={() => setQuotes([])}
                onAttachVaultSearch={handleAttachVaultSearch}
                onSend={async (prompt, wsAccess) => {
                  if (!isTauriRuntime()) {
                    return showNotice("浏览器预览模式不启动本地 AI Agent 进程");
                  }
                  try {
                    const dto = await api.aiStartOrSend(
                      prompt,
                      settings.provider || null,
                      wsAccess,
                      quotes,
                    );
                    setAi(dto);
                    setQuotes([]);
                  } catch (e) {
                    showNotice(String(e));
                  }
                }}
                onCancel={() => api.aiCancel().catch(() => {})}
                onRespondApproval={async (approve) => {
                  const dto = await api.aiRespondApproval(approve);
                  setAi(dto);
                }}
                onNewSession={async () => {
                  if (isTauriRuntime()) setAi(await api.aiNewSession());
                }}
                onRefreshProviders={() => {
                  if (isTauriRuntime()) api.aiListProviders().then(setProviders).catch(() => {});
                }}
                onOpenHistory={async (path) => {
                  const dto = await api.aiOpenHistory(path);
                  setAi(dto);
                }}
                onNotify={showNotice}
                onClose={() => updateSettings({ assistant_visible: false })}
              />
            </div>
          </>
        )}
      </div>

      {/* Quick Open + Full-Text Search Palette */}
      <QuickOpenDialog
        open={quickOpen}
        onClose={() => setQuickOpen(false)}
        onSearchFiles={handleQuickOpenFiles}
        onSearchFulltext={handleQuickOpenFulltext}
        onSelect={(path) => openDocument(path)}
      />

      {/* Ambiguous wikilink chooser dialog */}
      <dialog
        ref={ambiguousDialogRef}
        className="tenon-dialog"
        style={{ width: 460 }}
        onClick={(e) => {
          if (e.target === ambiguousDialogRef.current) ambiguousDialogRef.current?.close();
        }}
      >
        <div className="px-5 py-3.5 border-b flex items-center justify-between" style={{ borderColor: "var(--tenon-border-subtle)" }}>
          <h2 className="text-[14.5px] font-semibold" style={{ margin: 0 }}>
            存在多个同名笔记，请选择目标
          </h2>
          <button
            type="button"
            className="tenon-btn tenon-btn-icon"
            onClick={() => ambiguousDialogRef.current?.close()}
            aria-label="关闭"
          >
            <X size={14} />
          </button>
        </div>
        <div className="p-3 flex flex-col gap-1">
          {ambiguousLinks?.map((p) => (
            <button
              key={p}
              type="button"
              className="tenon-btn justify-start w-full text-left"
              onClick={() => {
                ambiguousDialogRef.current?.close();
                openDocument(p);
              }}
            >
              <FileText size={13} />
              <span className="truncate">{p}</span>
            </button>
          ))}
        </div>
      </dialog>

      {/* Toast notification */}
      {notice && (
        <div
          role="status"
          aria-live="polite"
          className="fixed bottom-4 left-1/2 -translate-x-1/2 z-50 px-4 py-2 rounded-full border text-[12.5px] font-medium flex items-center gap-2"
          style={{
            background: "var(--tenon-fg)",
            color: "var(--tenon-bg)",
            borderColor: "transparent",
            boxShadow: "var(--tenon-shadow-lg)",
          }}
        >
          <span>{notice}</span>
          <button
            type="button"
            onClick={() => setNotice(null)}
            className="opacity-70 hover:opacity-100"
            aria-label="关闭提示"
          >
            <X size={12} />
          </button>
        </div>
      )}
    </div>
  );
}
