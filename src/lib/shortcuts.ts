import { useSyncExternalStore } from "react";
import { COMMAND_IDS, COMMANDS, type CommandId } from "./commands";

/** Commands whose shortcuts work in the terminal; it gets all other keys. */
export const TERMINAL_COMMANDS: CommandId[] = [
  "app.palette",
  "app.nextTab",
  "app.previousTab",
  "app.moveTabLeft",
  "app.moveTabRight",
  "view.terminal",
];

/** The commands available right now. */
export type CommandMap = Partial<Record<CommandId, { run: () => void; disabled?: boolean }>>;

/** An entry in the command palette. */
export interface PaletteItem {
  group: string;
  label: string;
  keys?: string;
  run: () => void;
}

const STORAGE_KEY = "trellis.shortcuts";
type Overrides = Partial<Record<CommandId, string[]>>;

function load(): Overrides {
  try {
    const saved = JSON.parse(localStorage.getItem(STORAGE_KEY) ?? "{}") as Record<string, unknown>;
    return Object.fromEntries(
      Object.entries(saved).filter(
        ([id, keys]) =>
          id in COMMANDS && Array.isArray(keys) && keys.every((k) => typeof k === "string"),
      ),
    );
  } catch {
    return {};
  }
}

let overrides = load();
const listeners = new Set<() => void>();

function update(next: Overrides) {
  overrides = next;
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(next));
  } catch {
    // The change still applies until the app closes.
  }
  listeners.forEach((f) => f());
}

const keysFor = (id: CommandId): string[] => overrides[id] ?? COMMANDS[id].keys;

/** Re-renders when shortcuts change. */
export function useShortcuts() {
  const current = useSyncExternalStore(
    (f) => {
      listeners.add(f);
      return () => listeners.delete(f);
    },
    () => overrides,
  );
  return {
    isCustom: (id: CommandId) => id in current,
    anyCustom: Object.keys(current).length > 0,
    /** `Ctrl+Y or Ctrl+Shift+Z`, or an empty string. */
    text: (id: CommandId) => keysFor(id).join(" or "),
    /** `title` with the command's shortcut in brackets. */
    hint: (title: string, id: CommandId) => {
      const keys = keysFor(id).join(" or ");
      return keys ? `${title} (${keys})` : title;
    },
  };
}

export const commandFor = (key: string) => COMMAND_IDS.find((id) => keysFor(id).includes(key));

/** Takes `keys` away from other commands; returns the commands that lost one. */
function release(next: Overrides, id: CommandId, keys: string[]): CommandId[] {
  const losers = COMMAND_IDS.filter(
    (other) => other !== id && (next[other] ?? COMMANDS[other].keys).some((k) => keys.includes(k)),
  );
  for (const other of losers)
    next[other] = (next[other] ?? COMMANDS[other].keys).filter((k) => !keys.includes(k));
  return losers;
}

/** Gives `id` the shortcut `key` (none if null) and returns the commands that lost it. */
export function bind(id: CommandId, key: string | null): CommandId[] {
  const keys = key === null ? [] : [key];
  const next = { ...overrides, [id]: keys };
  const losers = release(next, id, keys);
  update(next);
  return losers;
}

/** Restores the default shortcut of `id` and returns the commands that lost it. */
export function resetShortcut(id: CommandId): CommandId[] {
  const next = { ...overrides };
  delete next[id];
  const losers = release(next, id, COMMANDS[id].keys);
  update(next);
  return losers;
}

export const resetAllShortcuts = () => update({});

const MODIFIERS = ["Control", "Shift", "Alt", "AltGraph", "Meta", "CapsLock", "Dead", "Process"];

/** The pressed shortcut, like `Ctrl+Shift+P`; null for modifiers alone and text input. */
export function keyOf(e: KeyboardEvent): string | null {
  if (MODIFIERS.includes(e.key) || e.metaKey || e.isComposing) return null;
  // AltGr types characters on many layouts, and also reports Ctrl+Alt.
  if (e.getModifierState("AltGraph")) return null;
  let key = e.key === " " ? "Space" : e.key;
  if (key.length === 1) {
    if (/^Digit\d$/.test(e.code)) key = e.code.slice(5);
    // Non-Latin layouts: go by the key's position.
    else if (key > "\x7f" && /^Key[A-Z]$/.test(e.code)) key = e.code.slice(3);
    else key = key.toUpperCase();
  }
  return `${e.ctrlKey ? "Ctrl+" : ""}${e.altKey ? "Alt+" : ""}${e.shiftKey ? "Shift+" : ""}${key}`;
}

const RESERVED = ["Ctrl+A", "Ctrl+C", "Ctrl+V", "Ctrl+X", "Alt+F4", "Alt+Space"];

/** Whether `key` can be a shortcut without breaking typing, copying or the window. */
export const isBindable = (key: string) =>
  /^((Ctrl|Alt)\+.+|(Shift\+)?F\d+)$/.test(key) && !RESERVED.includes(key);

/** Keys that would reload the web view and lose the open tabs. */
export const isReload = (key: string) => /^(Ctrl\+)?(Shift\+)?F5$|^Ctrl\+(Shift\+)?R$/.test(key);

/** Whether a key press edits the focused text field rather than being a shortcut. */
export function editsText(e: KeyboardEvent, key: string) {
  const el = e.target;
  const editable =
    el instanceof HTMLElement &&
    (el.isContentEditable ||
      ["TEXTAREA", "SELECT"].includes(el.tagName) ||
      (el instanceof HTMLInputElement && !["checkbox", "radio"].includes(el.type)));
  return editable && /^Ctrl\+(Shift\+)?(Z|Y|Arrow\w+|Home|End|Backspace|Delete|Insert)$/.test(key);
}
