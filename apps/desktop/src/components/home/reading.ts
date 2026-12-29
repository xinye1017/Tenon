import type { RecentFile } from "../../types";

export const fileName = (path: string) => path.split(/[\\/]/).filter(Boolean).pop() || path;

export function absolute(file: RecentFile) {
  const sep = file.workspace.includes("\\") ? "\\" : "/";
  return file.workspace.replace(/[\\/]+$/, "") + sep + file.path.replace(/[\\/]/g, sep);
}

// Only a bounded list of UI positions is saved. Never touch the document.
const key = "tenon.reading";
function positions(): [string, number][] {
  try {
    const entries: unknown = JSON.parse(localStorage.getItem(key) ?? "[]");
    return Array.isArray(entries)
      ? entries.filter(
          (entry): entry is [string, number] =>
            Array.isArray(entry) &&
            typeof entry[0] === "string" &&
            Number.isFinite(entry[1]) &&
            entry[1] >= 0 &&
            entry[1] <= 1,
        )
      : [];
  } catch {
    return [];
  }
}

export function progress(path: string) {
  return positions().find(([id]) => id === path)?.[1] ?? 0;
}

export function saveProgress(path?: string, value?: number) {
  try {
    if (!path) return localStorage.removeItem(key);
    const recent = positions().filter(([id]) => id !== path);
    if (value !== undefined) recent.unshift([path, Math.max(0, Math.min(1, value))]);
    localStorage.setItem(key, JSON.stringify(recent.slice(0, 12)));
  } catch {
    /* Web storage may be unavailable in private previews. */
  }
}
