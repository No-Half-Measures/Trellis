import { defaultHighlightStyle, LanguageDescription } from "@codemirror/language";
import { languages } from "@codemirror/language-data";
import { presentableDiff } from "@codemirror/merge";
import { oneDarkHighlightStyle } from "@codemirror/theme-one-dark";
import { highlightTree } from "@lezer/highlight";
import { StyleModule } from "style-mod";
import type { DiffLine, Hunk, WorkingTexts } from "./types";

const maxLine = 2000;
export const languageFor = (path: string) => LanguageDescription.matchFilename(languages, path);

export async function loadSyntax(path: string, texts: WorkingTexts) {
  const support = await languageFor(path)?.load();
  if (!support) return null;
  for (const style of [defaultHighlightStyle, oneDarkHighlightStyle]) {
    if (style.module) StyleModule.mount(document, style.module);
  }
  const parse = (text: string) => {
    const lines = text.split("\n");
    const starts = [0];
    for (let i = 1; i < lines.length; i++) starts.push(starts[i - 1] + lines[i - 1].length + 1);
    return { tree: support.language.parser.parse(text), lines, starts };
  };
  return { old: parse(texts.old), new: parse(texts.new) };
}

export type Syntax = Awaited<ReturnType<typeof loadSyntax>>;
type Range = { from: number; to: number };

export function syntaxSpans(syntax: Syntax | undefined, line: DiffLine, dark: boolean) {
  const spans: (Range & { classes: string })[] = [];
  if (!syntax || !line.text || line.text.length > maxLine) return spans;
  const removed = line.kind === "removed";
  const side = removed ? syntax.old : syntax.new;
  const number = removed ? line.oldLine : line.newLine;
  if (!number || side.lines[number - 1] !== line.text) return spans;
  const start = side.starts[number - 1];
  const end = start + line.text.length;
  highlightTree(
    side.tree,
    dark ? oneDarkHighlightStyle : defaultHighlightStyle,
    (from, to, classes) => {
      spans.push({ from: Math.max(start, from) - start, to: Math.min(end, to) - start, classes });
    },
    start,
    end,
  );
  return spans;
}

const cache = new WeakMap<Hunk, Map<DiffLine, Range[]>>();

function changedWords(hunk: Hunk) {
  const marks = new Map<DiffLine, Range[]>();
  function mark(lines: DiffLine[], ranges: Range[]) {
    let start = 0;
    let i = 0;
    for (const line of lines) {
      const end = start + line.text.length;
      const spans: Range[] = [];
      let cursor = 0;
      let unchanged = false;
      while (i < ranges.length && ranges[i].from < end) {
        const { from, to } = ranges[i];
        if (to > start && from < to) {
          if (/\S/.test(line.text.slice(cursor, Math.max(0, from - start)))) unchanged = true;
          spans.push({ from: Math.max(start, from) - start, to: Math.min(end, to) - start });
          cursor = to - start;
        }
        if (to > end) break;
        i++;
      }
      if (
        line.text.length <= maxLine &&
        spans.length &&
        (unchanged || /\S/.test(line.text.slice(cursor)))
      ) {
        marks.set(line, spans);
      }
      start = end + 1;
    }
  }

  const { lines } = hunk;
  for (let i = 0; i < lines.length;) {
    if (lines[i].kind !== "removed") {
      i++;
      continue;
    }
    const start = i;
    while (lines[i]?.kind === "removed") i++;
    const middle = i;
    while (lines[i]?.kind === "added") i++;
    if (middle === i) continue;
    const removed = lines.slice(start, middle);
    const added = lines.slice(middle, i);
    const a = removed.map((l) => l.text).join("\n");
    const b = added.map((l) => l.text).join("\n");
    if (a.length > 20_000 || b.length > 20_000) continue;
    const changes = presentableDiff(a, b, { scanLimit: 500, timeout: 50 });
    mark(
      removed,
      changes.map((c) => ({ from: c.fromA, to: c.toA })),
    );
    mark(
      added,
      changes.map((c) => ({ from: c.fromB, to: c.toB })),
    );
  }
  return marks;
}

export function wordRanges(hunk: Hunk, line: DiffLine) {
  let marks = cache.get(hunk);
  if (!marks) {
    marks = changedWords(hunk);
    cache.set(hunk, marks);
  }
  return marks.get(line) ?? [];
}
