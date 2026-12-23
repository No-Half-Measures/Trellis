import type { IpcError_Serialize } from "../bindings";

/** Lane colors, indexed by the color numbers the graph layout assigns. */
export const LANE_COLORS = [
  "#aa85f5",
  "#e0663a",
  "#44b37a",
  "#c75fc0",
  "#d9a62b",
  "#5f7fe0",
  "#d14d6d",
  "#2fa8a0",
  "#3b9ede",
  "#8aa834",
  "#e08a3a",
  "#6b93a8",
];

export const laneColor = (i: number) => LANE_COLORS[i % LANE_COLORS.length];

export function errorMessage(err: unknown): string {
  const e = err as Partial<IpcError_Serialize> | undefined;
  return e?.message ?? String(err);
}

export const shortOid = (oid: string) => oid.slice(0, 7);

export function relativeTime(seconds: number, now = Date.now() / 1000): string {
  const d = Math.max(0, now - seconds);
  const units: [number, string][] = [
    [31_536_000, "y"],
    [2_592_000, "mo"],
    [604_800, "w"],
    [86_400, "d"],
    [3_600, "h"],
    [60, "m"],
  ];
  for (const [size, label] of units) {
    if (d >= size) return `${Math.floor(d / size)}${label} ago`;
  }
  return "just now";
}

export const fullDate = (seconds: number) => new Date(seconds * 1000).toLocaleString();

export function initials(name: string): string {
  const parts = name.trim().split(/\s+/).filter(Boolean);
  if (parts.length === 0) return "?";
  const last = parts.length > 1 ? parts[parts.length - 1][0] : "";
  return (parts[0][0] + last).toUpperCase();
}

/** A stable color for a person, from their email. */
export function personColor(email: string): string {
  let h = 0;
  for (const ch of email.toLowerCase()) h = (h * 31 + ch.charCodeAt(0)) | 0;
  // Keep white initials readable even on the brightest graph colors.
  return `color-mix(in srgb, ${laneColor(Math.abs(h))} 62%, #100e17)`;
}

export function formatSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}

export function pathKey(p: string) {
  return p
    .replace(/[\\/]+/g, "/")
    .replace(/[/]$/, "")
    .toLowerCase();
}

/** Whether two Windows paths name the same folder, ignoring case and slash direction. */
export function samePath(a: string, b: string) {
  return pathKey(a) === pathKey(b);
}

/** Splits `a/b/c.txt` into `["a/b/", "c.txt"]`. */
export function splitPath(path: string): [string, string] {
  const i = path.lastIndexOf("/");
  return i < 0 ? ["", path] : [path.slice(0, i + 1), path.slice(i + 1)];
}

/** Reads a per-viewer preference; storage can be unavailable. */
export function loadPref<T extends string>(key: string, fallback: T, allowed: readonly T[]): T {
  try {
    const v = localStorage.getItem(key);
    return allowed.includes(v as T) ? (v as T) : fallback;
  } catch {
    return fallback;
  }
}

export function savePref(key: string, value: string) {
  try {
    localStorage.setItem(key, value);
  } catch {
    // Preferences are optional.
  }
}
