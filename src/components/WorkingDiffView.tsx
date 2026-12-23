import { useVirtualizer } from "@tanstack/react-virtual";
import { KeyboardEvent, memo, useId, useRef, useState } from "react";
import { commands } from "../bindings";
import { formatSize } from "../lib/format";
import { languageFor, loadSyntax, syntaxSpans, wordRanges, type Syntax } from "../lib/highlight";
import type { DiffLine, Hunk, HunkSelection, LineAction, Run, WorkingDiff } from "../lib/types";
import { useAsync } from "../lib/useAsync";
import { useDark } from "../lib/useDark";
import { SubmoduleMove } from "./DiffView";
import type { WorkingFile } from "./WorkingPanel";

const ROW_H = 20;

type Row = { hunk: number; header: string } | { hunk: number; index: number; line: DiffLine };

interface Props {
  sessionId: number;
  file: WorkingFile;
  /** Changes whenever the working tree or index may have changed. */
  tick: number;
  busy: boolean;
  run: Run;
  onSide: (side: WorkingFile["side"]) => void;
  onClose: () => void;
}

const lfsSize = (size: number | null) => (size === null ? "not in LFS" : formatSize(size));

/** A selected line, as `hunk:index`. */
const lineKey = (hunk: number, index: number) => `${hunk}:${index}`;

const LineText = memo(function LineText({
  line,
  hunk,
  syntax,
  dark,
}: {
  line: DiffLine;
  hunk: Hunk;
  syntax?: Syntax;
  dark: boolean;
}) {
  const spans = syntaxSpans(syntax, line, dark);
  const words = wordRanges(hunk, line);
  if (!spans.length && !words.length) return line.text;

  const parts = [];
  let i = 0,
    j = 0;
  for (let pos = 0; pos < line.text.length;) {
    const span = spans[i];
    const word = words[j];
    const colored = span && span.from <= pos;
    const changed = word && word.from <= pos;
    const end = Math.min(
      colored ? span.to : (span?.from ?? line.text.length),
      changed ? word.to : (word?.from ?? line.text.length),
    );
    const classes = [colored && span.classes, changed && "changed"].filter(Boolean).join(" ");
    const text = line.text.slice(pos, end);
    parts.push(
      classes ? (
        <span key={pos} className={classes}>
          {text}
        </span>
      ) : (
        text
      ),
    );
    if (span?.to === end) i++;
    if (word?.to === end) j++;
    pos = end;
  }
  return parts;
});

export function WorkingDiffView({ sessionId, file, tick, busy, run, onSide, onClose }: Props) {
  const { path, oldPath, side } = file;
  const fileKey = `${sessionId}:${side}:${path}:${oldPath}`;
  const { data: diff, error } = useAsync<WorkingDiff>(
    `${fileKey}:${tick}`,
    () => commands.workingDiff(sessionId, side, path, oldPath),
    fileKey,
  );

  const dark = useDark();
  const { data: syntax } = useAsync(
    diff?.hunks.length && languageFor(path) ? `${fileKey}:${diff.diffId}` : null,
    async () => {
      const texts = await commands.workingTexts(sessionId, side, path, oldPath);
      return texts && loadSyntax(path, texts);
    },
    fileKey,
  );

  const [sel, setSel] = useState<{ diffId: string; keys: Set<string>; anchor: string | null }>({
    diffId: "",
    keys: new Set(),
    anchor: null,
  });
  const selected = diff && sel.diffId === diff.diffId ? sel.keys : new Set<string>();

  const rows: Row[] = [];
  diff?.hunks.forEach((h, hunk) => {
    rows.push({ hunk, header: h.header });
    h.lines.forEach((line, index) => rows.push({ hunk, index, line }));
  });

  const scrollRef = useRef<HTMLDivElement>(null);
  const virt = useVirtualizer({
    count: rows.length,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => ROW_H,
    overscan: 30,
  });

  const listId = useId();
  /** The row the keyboard is on. */
  const [cursor, setCursor] = useState(0);
  const isChange = (row: Row | undefined) =>
    row !== undefined && "line" in row && row.line.kind !== "context";

  /** Arrow keys go from change to change; Space selects like a click. */
  const onKeyDown = (e: KeyboardEvent) => {
    if (e.target !== e.currentTarget) return;
    const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
    if (step) {
      e.preventDefault();
      let next = cursor + step;
      while (next >= 0 && next < rows.length && !isChange(rows[next])) next += step;
      if (!isChange(rows[next])) return;
      setCursor(next);
      virt.scrollToIndex(next, { align: "auto" });
    } else if (e.key === " ") {
      e.preventDefault();
      const row = rows[cursor];
      if (row && "line" in row && isChange(row)) toggleLine(e, row.hunk, row.index);
    }
  };

  const toggleLine = (e: { shiftKey: boolean }, hunk: number, index: number) => {
    if (!diff) return;
    const key = lineKey(hunk, index);
    const keys = new Set(selected);
    const anchor = sel.diffId === diff.diffId ? sel.anchor : null;
    const [aHunk, aIndex] = anchor?.split(":").map(Number) ?? [];
    if (e.shiftKey && anchor && aHunk === hunk) {
      // Select the changed lines between the anchor and here.
      const [from, to] = [Math.min(aIndex, index), Math.max(aIndex, index)];
      diff.hunks[hunk].lines.forEach((l, i) => {
        if (i >= from && i <= to && l.kind !== "context") keys.add(lineKey(hunk, i));
      });
    } else if (keys.has(key)) {
      keys.delete(key);
    } else {
      keys.add(key);
    }
    setSel({ diffId: diff.diffId, keys, anchor: key });
  };

  const apply = async (action: LineAction, selection: HunkSelection[]) => {
    if (!diff) return;
    const label = { stage: "Staging", unstage: "Unstaging", discard: "Discarding" }[action];
    await run(label, () =>
      commands.applyLines(sessionId, path, oldPath, action, selection, diff.diffId),
    );
  };

  const applySelected = (action: LineAction) => {
    const byHunk = new Map<number, number[]>();
    for (const key of selected) {
      const [h, i] = key.split(":").map(Number);
      byHunk.set(h, [...(byHunk.get(h) ?? []), i]);
    }
    const selection = [...byHunk].map(([hunk, lines]) => ({ hunk, lines }));
    void apply(action, selection);
  };

  const fileActions =
    side === "unstaged" ? (
      <>
        {!diff?.submodule && (
          <button
            disabled={busy}
            onClick={async () => {
              const untracked = diff?.untracked ?? false;
              await run("Discarding", () =>
                commands.discardFiles(sessionId, [
                  { path, oldPath, status: untracked ? "untracked" : "modified", submodule: false },
                ]),
              );
            }}
          >
            Discard file
          </button>
        )}
        <button
          disabled={busy}
          onClick={() => run("Staging", () => commands.stageFiles(sessionId, [path]))}
        >
          Stage file
        </button>
      </>
    ) : (
      <button
        disabled={busy}
        onClick={() =>
          run("Unstaging", () =>
            commands.unstageFiles(sessionId, oldPath ? [path, oldPath] : [path]),
          )
        }
      >
        Unstage file
      </button>
    );

  const empty =
    diff &&
    !diff.submodule &&
    !diff.lfs &&
    !diff.binary &&
    !diff.tooLarge &&
    diff.hunks.length === 0;
  const lineActions = diff && !diff.untracked;

  return (
    <div className="file-view">
      <div className="file-toolbar">
        <button onClick={onClose} title="Back to graph (Esc)">
          ← Graph
        </button>
        <span className="file-title" title={oldPath ? `${oldPath} → ${path}` : path}>
          {path}
        </span>
        <span className="segmented">
          {(["unstaged", "staged"] as const).map((s) => (
            <button key={s} aria-pressed={side === s} onClick={() => onSide(s)}>
              {s === "unstaged" ? "Unstaged" : "Staged"}
            </button>
          ))}
        </span>
        {fileActions}
      </div>

      {selected.size > 0 && (
        <div className="selection-bar">
          <span>
            {selected.size} line{selected.size === 1 ? "" : "s"} selected
          </span>
          {side === "unstaged" ? (
            <>
              <button className="primary" disabled={busy} onClick={() => applySelected("stage")}>
                Stage lines
              </button>
              {lineActions && (
                <button disabled={busy} onClick={() => applySelected("discard")}>
                  Discard lines
                </button>
              )}
            </>
          ) : (
            <button className="primary" disabled={busy} onClick={() => applySelected("unstage")}>
              Unstage lines
            </button>
          )}
          <button
            className="link"
            onClick={() => setSel({ diffId: "", keys: new Set(), anchor: null })}
          >
            Clear
          </button>
        </div>
      )}

      <div className="file-body">
        {error && <p className="error">{error}</p>}
        {!diff && !error && <p className="hint">Loading…</p>}
        {diff?.submodule && <SubmoduleMove {...diff.submodule} />}
        {diff?.lfs && (
          <p className="placeholder">
            LFS file, {lfsSize(diff.lfs.oldSize)} → {lfsSize(diff.lfs.newSize)}. Stage or discard it
            as a whole.
          </p>
        )}
        {diff?.binary && (
          <p className="placeholder">Binary file; stage or discard it as a whole.</p>
        )}
        {diff?.tooLarge && (
          <p className="placeholder">This diff is too large to show; stage or discard the file.</p>
        )}
        {empty && (
          <p className="placeholder">
            No {side} changes in this file.{" "}
            <button
              className="link"
              onClick={() => onSide(side === "staged" ? "unstaged" : "staged")}
            >
              Show {side === "staged" ? "unstaged" : "staged"} changes
            </button>
          </p>
        )}
        {diff && rows.length > 0 && (
          <div
            className="hunks"
            ref={scrollRef}
            tabIndex={0}
            role="group"
            aria-label="Changed lines. Arrow keys move, Space selects."
            aria-activedescendant={isChange(rows[cursor]) ? `${listId}-${cursor}` : undefined}
            onKeyDown={onKeyDown}
          >
            <div style={{ height: virt.getTotalSize(), position: "relative" }}>
              {virt.getVirtualItems().map((item) => {
                const row = rows[item.index];
                const style = { transform: `translateY(${item.start}px)` };
                if ("header" in row) {
                  const all = [{ hunk: row.hunk, lines: null }];
                  return (
                    <div key={item.index} className="hunk-header" style={style}>
                      <code>{row.header}</code>
                      <span className="hunk-actions">
                        {side === "unstaged" ? (
                          <>
                            {lineActions && (
                              <button disabled={busy} onClick={() => void apply("discard", all)}>
                                Discard hunk
                              </button>
                            )}
                            <button disabled={busy} onClick={() => void apply("stage", all)}>
                              Stage hunk
                            </button>
                          </>
                        ) : (
                          <button disabled={busy} onClick={() => void apply("unstage", all)}>
                            Unstage hunk
                          </button>
                        )}
                      </span>
                    </div>
                  );
                }
                const { line, hunk, index } = row;
                const changed = line.kind !== "context";
                const isSel = selected.has(lineKey(hunk, index));
                return (
                  <div
                    key={item.index}
                    id={`${listId}-${item.index}`}
                    role={changed ? "checkbox" : undefined}
                    aria-checked={changed ? isSel : undefined}
                    className={`diff-line ${line.kind}${isSel ? " picked" : ""}${item.index === cursor ? " cursor" : ""}`}
                    style={style}
                    onClick={
                      changed
                        ? (e) => {
                            setCursor(item.index);
                            toggleLine(e, hunk, index);
                          }
                        : undefined
                    }
                    title={changed ? "Click to select; Shift+click selects a range" : undefined}
                  >
                    <span className="ln">{line.oldLine ?? ""}</span>
                    <span className="ln">{line.newLine ?? ""}</span>
                    <span className="sign">
                      {line.kind === "added" ? "+" : line.kind === "removed" ? "−" : " "}
                    </span>
                    <span className="text">
                      <LineText line={line} hunk={diff.hunks[hunk]} syntax={syntax} dark={dark} />
                      {line.noNewline && <span className="muted"> ⏎̸ no newline at end</span>}
                    </span>
                  </div>
                );
              })}
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
