export type HomeModule = "captures" | "workspaces" | "files";

export interface RecentFile {
  workspace: string;
  path: string;
  opened: number;
}

export interface Settings {
  recent_workspaces: string[];
  inbox: string | null;
  home_note: string | null;
  home_modules: HomeModule[];
  excluded_names: string[];
  theme: string;
  tree_visible: boolean;
  tree_width: number;
  assistant_visible: boolean;
  assistant_width: number;
  interactive_blocks: boolean;
  provider: string;
  executables: Record<string, string>;
  recent_files: RecentFile[];
  background: boolean;
  hotkey: boolean;
}

export interface ThemeHeading {
  font_size: number;
  font_weight: number;
  spacing_before: number;
  spacing_after: number;
}

export interface Theme {
  schema_version: number;
  name: string;
  dark: boolean;
  app: {
    font_family: string;
    background: string;
    panel: string;
    foreground: string;
    muted: string;
    accent: string;
    accent_foreground: string;
    border: string;
    selection: string;
  };
  markdown: {
    body: {
      font_family: string;
      cjk_fallback: string[];
      font_size: number;
      line_height: number;
      max_width: number;
      paragraph_spacing: number;
    };
    heading: {
      h1: ThemeHeading;
      h2: ThemeHeading;
      h3: ThemeHeading;
      h4: ThemeHeading;
      h5: ThemeHeading;
      h6: ThemeHeading;
    };
    quote: {
      foreground: string;
      border: string;
    };
    table: {
      border: string;
      header_background: string;
    };
    code: {
      font_family: string;
      font_size: number;
      background: string;
      radius: number;
    };
  };
}

export interface ThemeEntry {
  id: string;
  name: string;
  custom: boolean;
}

export interface ActiveThemeDto {
  setting: string;
  id: string;
  theme: Theme;
  error: string | null;
  themes: ThemeEntry[];
}

export interface TreeRow {
  path: string;
  relative: string;
  name: string;
  kind: "directory" | "markdown" | "file" | "link";
  depth: number;
  expanded: boolean;
}

export interface WorkspaceDto {
  root: string;
  name: string;
  rows: TreeRow[];
}

export interface BootstrapDto {
  version: string;
  settings: Settings;
  theme_id: string;
  theme: Theme;
  theme_error: string | null;
  themes: ThemeEntry[];
  workspace: WorkspaceDto | null;
  startup_path: string | null;
  data_dir: string;
}

export interface QuickOpenResult {
  path: string;
  relative: string;
  name: string;
}

export interface HeadingItem {
  level: number;
  title: string;
  slug: string;
  offset: number;
}

export interface FrontMatter {
  format: string;
  content: string;
}

export interface CompareComponent {
  type: "compare";
  title: string;
  columns: string[];
  rows: { label: string; cells: string[] }[];
}

export interface ExplorerSample {
  at: number | string;
  value: number;
  range: { start: number; end: number } | null;
  note: string;
}

export interface ExplorerComponent {
  type: "explorer";
  title: string;
  parameter: string;
  metric: string;
  unit: string | null;
  items: string[];
  samples: ExplorerSample[];
}

export interface StepperComponent {
  type: "stepper";
  title: string;
  items: string[];
  steps: {
    range: { start: number; end: number };
    values: [string, number | string][];
    note: string;
  }[];
}

export interface QuizComponent {
  type: "quiz";
  title: string;
  question: string;
  options: { text: string; feedback: string }[];
  answer: number;
}

export type InteractiveComponent =
  | CompareComponent
  | ExplorerComponent
  | StepperComponent
  | QuizComponent;

export type Inline =
  | { type: "text"; value: string }
  | { type: "strong"; children: Inline[] }
  | { type: "emphasis"; children: Inline[] }
  | { type: "delete"; children: Inline[] }
  | { type: "inline_code"; value: string }
  | { type: "inline_math"; value: string }
  | { type: "break" }
  | { type: "link"; url: string; title: string | null; wiki: boolean; children: Inline[] }
  | { type: "image"; url: string; alt: string; title: string | null; resolved: boolean }
  | { type: "footnote_reference"; identifier: string; label: string | null };

export interface ListItem {
  checked: boolean | null;
  children: DocBlock[];
}

export type DocBlock =
  | { type: "heading"; level: number; slug: string; children: Inline[]; offset: number }
  | { type: "paragraph"; children: Inline[]; offset: number }
  | { type: "blockquote"; children: DocBlock[]; offset: number }
  | {
      type: "callout";
      kind: string;
      label: string;
      title: string;
      collapsible: boolean;
      default_open: boolean;
      children: DocBlock[];
      offset: number;
    }
  | { type: "list"; ordered: boolean; start: number | null; items: ListItem[]; offset: number }
  | { type: "code"; lang: string | null; meta: string | null; value: string; offset: number }
  | {
      type: "interactive";
      raw: string;
      kind_label: string | null;
      component: InteractiveComponent | null;
      problem_text: string | null;
      offset: number;
    }
  | {
      type: "table";
      align: ("none" | "left" | "center" | "right")[];
      header: Inline[][];
      rows: Inline[][][];
      offset: number;
    }
  | { type: "math"; value: string; offset: number }
  | { type: "thematic_break"; offset: number }
  | {
      type: "footnote_definition";
      identifier: string;
      label: string | null;
      children: DocBlock[];
      offset: number;
    }
  | { type: "unsupported"; raw: string; offset: number };

export interface DocumentModel {
  id: { workspace: string; path: string };
  revision: string;
  plain: boolean;
  source: string;
  headings: HeadingItem[];
  frontmatter: FrontMatter | null;
  blocks: DocBlock[];
  images: Record<string, string>;
  interactive_truncated: boolean;
}

export interface LoadedDocument {
  path: string;
  relative: string;
  name: string;
  model: DocumentModel;
  is_image: boolean;
  image_data_url: string | null;
}

export type ResolvedLink =
  | { kind: "document"; path: string; heading: string | null }
  | { kind: "heading"; slug: string }
  | { kind: "ambiguous"; candidates: string[] }
  | { kind: "external"; url: string }
  | { kind: "missing"; target: string }
  | { kind: "blocked"; reason: string };

export interface TabItem {
  id: string;
  path: string;
  relative: string;
  name: string;
  doc: LoadedDocument;
  scrollTop: number;
}

export interface QuoteDraft {
  id: string;
  path: string;
  selection: string | null;
  includeDocument: boolean;
  documentSource: string;
}

export interface ProviderDto {
  id: string;
  name: string;
  capabilities: { approvals: boolean; usage: boolean };
  install_command: string | null;
  detection: {
    availability:
      | { state: "ready" }
      | { state: "not_installed"; hint: string }
      | { state: "unauthenticated"; hint: string }
      | { state: "incompatible"; reason: string }
      | { state: "misconfigured"; reason: string }
      | { state: "unknown" };
    version: string | null;
    executable: string | null;
    connection: string | null;
  };
}

export type ConversationItem =
  | { type: "user"; text: string; context?: string | null }
  | { type: "assistant"; text: string; complete: boolean }
  | { type: "tool"; id: string; title: string; state: "running" | "succeeded" | "failed" }
  | { type: "approval"; title: string; decision: "Approve" | "Deny" }
  | { type: "notice"; text: string };

export interface Quota {
  label: string;
  remaining: number;
  resets_at: number | null;
}

export interface UsageDay {
  tokens: number;
  cache: number;
  calls: number;
}

export interface HomeActivity {
  days: UsageDay[] | null;
  quotas: Record<string, Quota[]>;
}

export interface AiStateDto {
  quotas: Quota[];
  provider_id: string;
  provider_name: string;
  status: "connecting" | "idle" | "running" | "disconnected";
  model: string | null;
  usage: { total_tokens: number; context_window: number | null } | null;
  items: ConversationItem[];
  pending_approval: { id: string; title: string; detail: string } | null;
  read_only_history: boolean;
  history_id: string | null;
  workspace_access: boolean;
  status_label: string | null;
}

export interface HistoryEntryDto {
  id: string;
  path: string;
  preview: string;
}

export interface CaptureJob {
  id: string;
  created: number;
  inbox: string;
  folder: string | null;
  name: string;
  origin: { file: string } | "stored" | { url: string };
  state: "accepted" | "staged" | "extracting" | "done" | "failed" | "cancelled";
  saved: string | null;
  article: string | null;
  error: string | null;
}

export interface InboxSuggestionDto {
  job_id: string;
  note_path: string;
  target_id: string;
  target_name: string;
  target_path: string;
  reason: string;
}

export interface CaptureStateDto {
  inbox: string | null;
  effective_inbox: string;
  using_default_inbox: boolean;
  jobs: CaptureJob[];
  suggestions: InboxSuggestionDto[];
}

export interface CaptureIntakeDto {
  accepted: number;
  skipped: string[];
  folders: { path: string; name: string; files: string[]; links: number }[];
  inbox_used: string;
  needs_inbox: boolean;
}

export type ProjectStatus = "active" | "paused" | "done" | "archived";
export type MilestoneState = "todo" | "doing" | "done";

export interface Milestone {
  id: string;
  title: string;
  state: MilestoneState;
  note: string;
}

export interface ProgressLog {
  timestamp: number;
  agent: string;
  summary: string;
  next_step?: string | null;
}

export interface ProjectMeta {
  version: number;
  id: string;
  name: string;
  goal: string;
  status: ProjectStatus;
  updated_at: number;
  tags: string[];
  agents: string[];
  milestones: Milestone[];
  logs: ProgressLog[];
}

export interface ProjectSummary {
  root: string;
  exists: boolean;
  meta: ProjectMeta | null;
  error: string | null;
}

export interface SearchHit {
  path: string;
  relative: string;
  name: string;
  title: string;
  snippet: string;
  score: number;
  modified_secs: number;
  tags: string[];
}

export interface AiSearchContextDto {
  hits: SearchHit[];
  context_text: string;
}

export interface EvidenceDto {
  rule: string;
  target: string;
  field: "filename" | "heading" | "tag";
  text: string;
}

export type JudgmentDto =
  | { kind: "suggest"; target: string; evidence: EvidenceDto[] }
  | { kind: "conflict"; evidence: EvidenceDto[] }
  | { kind: "unknown" };

export interface NoteRowDto {
  path: string;
  name: string;
  headings: string[];
  tags: string[];
  judgment: JudgmentDto;
  decision: { outcome: { target: string } | "keep"; revision: string } | null;
  is_example: boolean;
  example_reason: string | null;
  in_collections: string[];
}

export interface Rule {
  id: string;
  field: "filename" | "heading" | "tag";
  all: string[];
  exclude: string[];
  target: string;
}

export interface Collection {
  name: string;
  filter: {
    directories: string[];
    tags: string[];
    heading: string;
    confirmed: boolean | null;
    targets: string[];
  };
  added?: string[];
  removed?: string[];
}

export interface Scope {
  revision: number;
  sources: { path: string; recursive: boolean }[];
  targets: { id: string; path: string; name: string; new: boolean }[];
  excluded: string[];
}

export interface PlanDto {
  items: { from: string; to: string; movable: boolean; problems: string[] }[];
  folders: string[];
  checked: number;
  unread: number;
  skipped_count: number;
  movable_count: number;
}

export interface BatchProgress {
  done: number;
  total: number;
  current: string | null;
  stopped: string | null;
  is_undo: boolean;
}

export interface OrganizeSnapshotDto {
  ready: boolean;
  workspace_root: string;
  data_dir: string;
  scope: Scope;
  folders: { path: string; name: string; is_dir: boolean }[];
  notes: NoteRowDto[];
  collections: Collection[];
  rules: { version: number; rules: Rule[] };
  rule_version: string;
  has_previous_rules: boolean;
  guidance: string;
  has_previous_guidance: boolean;
  examples: { path: string; reason: string; outcome: { target: string } | "keep" }[];
  suspected_renames: { from: string; to: string[]; revision: string }[];
  skipped_count: number;
  question: { path: string; name: string; related_count: number; targets: [string, string][] } | null;
  plan: PlanDto | null;
  moves: {
    enabled: boolean;
    unsupported_reason: string | null;
    has_pending: boolean;
    done: { plan_id: string; from: string; to: string; is_undo: boolean }[];
    batches: { id: string; count: number; folders: string[] }[];
    batch_running: boolean;
    batch_progress: BatchProgress | null;
  };
  last_error: string | null;
}

export interface ReviewDto {
  passed: boolean;
  regressions: string[];
  changed: { path: string; before: string; after: string }[];
  new_suggestions: number;
  summary: string;
}

export interface MetricsDto {
  held_out_count: number;
  recall_hits: number;
  recall_total: number;
  avg_candidates: number;
  accuracy: number | null;
  precision: number | null;
  coverage: number | null;
  abstention: number | null;
  false_positive: number | null;
  human_review: number;
  elapsed_ms: number;
  rule_version: string;
}

export interface ModelPreviewDto {
  kind: "classify" | "refine";
  count: number;
  bytes: number;
  prompt: string;
  instructions: string;
  note: string;
}
