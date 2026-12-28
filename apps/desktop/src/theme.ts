import type { Theme, ThemeHeading } from "./types";

function fontList(primary: string, fallbacks: string[] = []): string {
  const parts: string[] = [];
  if (primary && primary !== "system") {
    parts.push(`"${primary.replace(/"/g, "")}"`);
  }
  parts.push(
    "-apple-system",
    "BlinkMacSystemFont",
    '"Segoe UI"',
    '"PingFang SC"',
    '"Hiragino Sans GB"',
    ...fallbacks.map((f) => `"${f.replace(/"/g, "")}"`),
    '"Microsoft YaHei UI"',
    '"Noto Sans CJK SC"',
    "sans-serif",
  );
  return parts.join(", ");
}

function setHeading(style: CSSStyleDeclaration, level: number, h: ThemeHeading) {
  style.setProperty(`--tenon-h${level}-size`, `${h.font_size}px`);
  style.setProperty(`--tenon-h${level}-weight`, String(h.font_weight));
  style.setProperty(`--tenon-h${level}-before`, `${h.spacing_before}px`);
  style.setProperty(`--tenon-h${level}-after`, `${h.spacing_after}px`);
}

export function applyThemeToDom(theme: Theme) {
  const root = document.documentElement;
  const s = root.style;
  root.dataset.themeMode = theme.dark ? "dark" : "light";

  s.setProperty("--tenon-app-font", fontList(theme.app.font_family));
  s.setProperty("--tenon-bg", theme.app.background);
  s.setProperty("--tenon-panel", theme.app.panel);
  s.setProperty("--tenon-fg", theme.app.foreground);
  s.setProperty("--tenon-muted", theme.app.muted);
  s.setProperty("--tenon-accent", theme.app.accent);
  s.setProperty("--tenon-accent-fg", theme.app.accent_foreground);
  s.setProperty("--tenon-border", theme.app.border);
  s.setProperty("--tenon-selection", theme.app.selection);

  s.setProperty(
    "--tenon-body-font",
    fontList(theme.markdown.body.font_family, theme.markdown.body.cjk_fallback),
  );
  s.setProperty("--tenon-body-size", `${theme.markdown.body.font_size}px`);
  s.setProperty("--tenon-line-height", String(theme.markdown.body.line_height));
  s.setProperty("--tenon-max-width", `${theme.markdown.body.max_width}px`);
  s.setProperty(
    "--tenon-paragraph-spacing",
    `${theme.markdown.body.paragraph_spacing}px`,
  );

  setHeading(s, 1, theme.markdown.heading.h1);
  setHeading(s, 2, theme.markdown.heading.h2);
  setHeading(s, 3, theme.markdown.heading.h3);
  setHeading(s, 4, theme.markdown.heading.h4);
  setHeading(s, 5, theme.markdown.heading.h5);
  setHeading(s, 6, theme.markdown.heading.h6);

  s.setProperty("--tenon-quote-fg", theme.markdown.quote.foreground);
  s.setProperty("--tenon-quote-border", theme.markdown.quote.border);
  s.setProperty("--tenon-table-border", theme.markdown.table.border);
  s.setProperty("--tenon-table-header-bg", theme.markdown.table.header_background);

  const codeFont =
    theme.markdown.code.font_family && theme.markdown.code.font_family !== "system"
      ? `"${theme.markdown.code.font_family.replace(/"/g, "")}", "JetBrains Mono", ui-monospace, Consolas, monospace`
      : '"Cascadia Code", "JetBrains Mono", ui-monospace, Consolas, monospace';
  s.setProperty("--tenon-code-font", codeFont);
  s.setProperty("--tenon-code-size", `${theme.markdown.code.font_size}px`);
  s.setProperty("--tenon-code-bg", theme.markdown.code.background);
  s.setProperty("--tenon-code-radius", `${theme.markdown.code.radius}px`);
}

export const BUILTIN_THEMES: Record<"light" | "dark" | "paper", Theme> = {
  light: {
    schema_version: 1,
    name: "Light",
    dark: false,
    app: {
      font_family: "system",
      background: "#FFFFFF",
      panel: "#F6F8FA",
      foreground: "#1F2328",
      muted: "#656D76",
      accent: "#0969DA",
      accent_foreground: "#FFFFFF",
      border: "#D8DEE4",
      selection: "#0969DA33",
    },
    markdown: {
      body: {
        font_family: "system",
        cjk_fallback: ["Microsoft YaHei UI", "Noto Sans CJK SC"],
        font_size: 16,
        line_height: 1.8,
        max_width: 820,
        paragraph_spacing: 14,
      },
      heading: {
        h1: { font_size: 30, font_weight: 600, spacing_before: 26, spacing_after: 14 },
        h2: { font_size: 23, font_weight: 600, spacing_before: 20, spacing_after: 10 },
        h3: { font_size: 18, font_weight: 600, spacing_before: 14, spacing_after: 6 },
        h4: { font_size: 16, font_weight: 600, spacing_before: 12, spacing_after: 6 },
        h5: { font_size: 16, font_weight: 600, spacing_before: 10, spacing_after: 4 },
        h6: { font_size: 14, font_weight: 600, spacing_before: 10, spacing_after: 4 },
      },
      quote: { foreground: "#59636E", border: "#D0D7DE" },
      table: { border: "#D8DEE4", header_background: "#F6F8FA" },
      code: { font_family: "Cascadia Code", font_size: 14, background: "#F6F8FA", radius: 6 },
    },
  },
  dark: {
    schema_version: 1,
    name: "Dark",
    dark: true,
    app: {
      font_family: "system",
      background: "#191B1F",
      panel: "#202328",
      foreground: "#E6EDF3",
      muted: "#8B949E",
      accent: "#58A6FF",
      accent_foreground: "#0D1117",
      border: "#30363D",
      selection: "#58A6FF40",
    },
    markdown: {
      body: {
        font_family: "system",
        cjk_fallback: ["Microsoft YaHei UI", "Noto Sans CJK SC"],
        font_size: 16,
        line_height: 1.8,
        max_width: 820,
        paragraph_spacing: 14,
      },
      heading: {
        h1: { font_size: 30, font_weight: 600, spacing_before: 26, spacing_after: 14 },
        h2: { font_size: 23, font_weight: 600, spacing_before: 20, spacing_after: 10 },
        h3: { font_size: 18, font_weight: 600, spacing_before: 14, spacing_after: 6 },
        h4: { font_size: 16, font_weight: 600, spacing_before: 12, spacing_after: 6 },
        h5: { font_size: 16, font_weight: 600, spacing_before: 10, spacing_after: 4 },
        h6: { font_size: 14, font_weight: 600, spacing_before: 10, spacing_after: 4 },
      },
      quote: { foreground: "#9CA3AF", border: "#444C56" },
      table: { border: "#30363D", header_background: "#23272E" },
      code: { font_family: "Cascadia Code", font_size: 14, background: "#262A31", radius: 6 },
    },
  },
  paper: {
    schema_version: 1,
    name: "Paper",
    dark: false,
    app: {
      font_family: "system",
      background: "#F8F6F0",
      panel: "#F2EFE7",
      foreground: "#34332F",
      muted: "#77736A",
      accent: "#8A6540",
      accent_foreground: "#FFFFFF",
      border: "#E3DFD4",
      selection: "#C9A87A66",
    },
    markdown: {
      body: {
        font_family: "system",
        cjk_fallback: ["Microsoft YaHei UI", "Noto Sans CJK SC"],
        font_size: 16,
        line_height: 1.8,
        max_width: 820,
        paragraph_spacing: 14,
      },
      heading: {
        h1: { font_size: 30, font_weight: 600, spacing_before: 26, spacing_after: 14 },
        h2: { font_size: 23, font_weight: 600, spacing_before: 20, spacing_after: 10 },
        h3: { font_size: 18, font_weight: 600, spacing_before: 14, spacing_after: 6 },
        h4: { font_size: 16, font_weight: 600, spacing_before: 12, spacing_after: 6 },
        h5: { font_size: 16, font_weight: 600, spacing_before: 10, spacing_after: 4 },
        h6: { font_size: 14, font_weight: 600, spacing_before: 10, spacing_after: 4 },
      },
      quote: { foreground: "#77736A", border: "#CDBFA8" },
      table: { border: "#E3DFD4", header_background: "#F2EFE7" },
      code: { font_family: "Cascadia Code", font_size: 14, background: "#EEECE5", radius: 6 },
    },
  },
};
