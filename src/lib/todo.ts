/** Reading and writing git's interactive rebase todo list. */

export const TODO_ACTIONS = ["pick", "reword", "edit", "squash", "fixup", "drop"] as const;
export type TodoAction = (typeof TODO_ACTIONS)[number];

const ABBREVIATIONS: Record<string, TodoAction> = {
  p: "pick",
  r: "reword",
  e: "edit",
  s: "squash",
  f: "fixup",
  d: "drop",
};

export type TodoLine =
  | { kind: "commit"; action: TodoAction; oid: string; rest: string }
  /** Anything else (label, reset, merge, exec, update-ref, …), kept as written. */
  | { kind: "other"; line: string };

export interface Todo {
  lines: TodoLine[];
  /** Git's explanatory comment lines, without the comment character. */
  comments: string[];
}

export function parseTodo(text: string): Todo {
  const lines: TodoLine[] = [];
  const comments: string[] = [];
  for (const raw of text.split(/\r?\n/)) {
    const line = raw.trim();
    if (line === "") continue;
    if (line.startsWith("#")) {
      comments.push(line.replace(/^#\s?/, ""));
      continue;
    }
    const m = /^(\S+)\s+(\S+)\s*(.*)$/.exec(line);
    const action = m && (ABBREVIATIONS[m[1]] ?? TODO_ACTIONS.find((a) => a === m[1]));
    // `fixup -C <oid>` and the like carry options; keep those as written.
    if (m && action && !m[2].startsWith("-")) {
      lines.push({ kind: "commit", action, oid: m[2], rest: m[3] });
    } else {
      lines.push({ kind: "other", line });
    }
  }
  return { lines, comments };
}

export function serializeTodo(lines: TodoLine[]): string {
  return lines
    .map((l) => (l.kind === "commit" ? `${l.action} ${l.oid} ${l.rest}`.trimEnd() : l.line))
    .join("\n")
    .concat("\n");
}

/** Commits can be reordered only in a flat list; labels and merges tie them to positions. */
export const canReorder = (lines: TodoLine[]) => lines.every((l) => l.kind === "commit");

/** Why the list cannot be run as it is, or null. */
export function todoProblem(lines: TodoLine[]): string | null {
  if (!canReorder(lines)) return null;
  const first = lines.find((l) => l.kind === "commit" && l.action !== "drop");
  if (first?.kind === "commit" && (first.action === "squash" || first.action === "fixup"))
    return "The first commit has no earlier commit to squash or fix up into.";
  return null;
}

/** Message text without git's comment lines, plus those comments. */
export function splitMessage(text: string): { message: string; comments: string[] } {
  const message: string[] = [];
  const comments: string[] = [];
  for (const line of text.split(/\r?\n/)) {
    if (line.startsWith("#")) comments.push(line.replace(/^#\s?/, ""));
    else message.push(line);
  }
  return { message: message.join("\n").trim(), comments };
}
