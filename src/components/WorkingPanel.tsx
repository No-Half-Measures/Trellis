import { useImperativeHandle, useState, type MouseEvent, type Ref } from "react";
import { commands } from "../bindings";
import { shortOid, splitPath } from "../lib/format";
import { listKeys } from "../lib/listKeys";
import { copyPathItems, openFileItems } from "../lib/repoActions";
import { useShortcuts } from "../lib/shortcuts";
import type { DiffSide, Run, StatusFile, WorkingStatus } from "../lib/types";
import type { MenuItem, MenuState } from "./ContextMenu";

const SUMMARY_SOFT = 50;
const SUMMARY_HARD = 72;
const BODY_WIDTH = 72;

const STATUS: Record<StatusFile["status"], [string, string]> = {
  added: ["A", "added"],
  modified: ["M", "modified"],
  deleted: ["D", "deleted"],
  renamed: ["R", "renamed"],
  copied: ["C", "copied"],
  typeChanged: ["T", "modified"],
  untracked: ["+", "added"],
  conflicted: ["!", "deleted"],
};

export interface WorkingFile {
  path: string;
  oldPath: string | null;
  side: DiffSide;
}

/** What commands can do to the commit draft. */
export interface CommitDraft {
  commit: () => void;
  toggleAmend: () => void;
}

interface Props {
  ref: Ref<CommitDraft>;
  sessionId: number;
  root: string;
  headOid: string | null;
  onMenu: (menu: MenuState) => void;
  onSettings: () => void;
  onStashMessage: (files: StatusFile[]) => void;
  onOpenHead: (oid: string, path: string, mode: "history" | "blame") => void;
  status: WorkingStatus;
  busy: boolean;
  run: Run;
  /** Checks out the commit recorded for a submodule; git cannot discard or stash the move. */
  onResetSubmodule: (path: string) => void;
  open: WorkingFile | null;
  onOpen: (file: WorkingFile | null) => void;
  onCommitted: (oid: string) => void;
}

/** An anchored, glob-escaped .gitignore pattern for exactly `path`. */
export const ignorePattern = (path: string) => "/" + path.replace(/[*?[\]\\]/g, "\\$&");

function pathAtHead(file: StatusFile, staged: StatusFile[]): string | null {
  const index = staged.find((f) => f.path === file.path);
  if (file.status === "untracked" || file.status === "added" || index?.status === "added")
    return null;
  return index?.oldPath ?? file.oldPath ?? file.path;
}

export function WorkingPanel(props: Props) {
  const { ref, sessionId, status, busy, run, onResetSubmodule, open, onOpen, onCommitted } = props;
  const [summary, setSummary] = useState("");
  const [body, setBody] = useState("");
  const [amend, setAmend] = useState(false);
  const [signoff, setSignoff] = useState(false);
  /** HEAD's message as loaded for amend, to tell whether the user edited it. */
  const [loaded, setLoaded] = useState<string | null>(null);

  const { staged, unstaged, conflicted } = status;
  const [selection, setSelection] = useState<{
    preview: WorkingFile;
    anchor: string;
    paths: Set<string>;
  } | null>(null);
  // Closing the diff or opening another file outside this list ends the selection.
  const paths = selection?.preview === open ? selection.paths : new Set(open ? [open.path] : []);
  const selectedFiles = open ? status[open.side].filter((f) => paths.has(f.path)) : [];
  const bulkSide = selectedFiles.length > 1 ? open?.side : undefined;
  const hasSubmodule = selectedFiles.some((f) => f.submodule);
  if (selection && selection.preview !== open) {
    setSelection(null);
  } else if (selection && selectedFiles.length !== paths.size) {
    // Keep surviving selections across refreshes without reselecting paths that reappear.
    setSelection({ ...selection, paths: new Set(selectedFiles.map((f) => f.path)) });
  }

  const selectFile = (side: DiffSide, i: number, e?: MouseEvent) => {
    const files = status[side];
    const file = files[i];
    const sameSide = open?.side === side;
    const toggle = sameSide && (e?.ctrlKey || e?.metaKey);
    const anchor = sameSide ? (selection?.anchor ?? open.path) : null;
    const start = files.findIndex((f) => f.path === anchor);
    const range = e?.shiftKey && start >= 0;
    const next = new Set(toggle ? paths : []);
    if (range) {
      for (const f of files.slice(Math.min(start, i), Math.max(start, i) + 1)) next.add(f.path);
    } else if (!next.delete(file.path)) {
      next.add(file.path);
    }
    const focus = next.has(file.path) ? file : selectedFiles.find((f) => next.has(f.path));
    if (!focus) {
      setSelection(null);
      onOpen(null);
      return;
    }
    const preview: WorkingFile = { path: focus.path, oldPath: focus.oldPath, side };
    setSelection({ preview, anchor: range ? files[start].path : focus.path, paths: next });
    onOpen(preview);
  };
  const discardable = unstaged.filter((f) => !f.submodule);
  const message = body.trim() ? `${summary.trim()}\n\n${body.trimEnd()}` : summary.trim();
  const longLines = body.split("\n").filter((l) => l.length > BODY_WIDTH).length;
  const canCommit =
    !busy && summary.trim() !== "" && conflicted.length === 0 && (amend || staged.length > 0);

  const toggleAmend = async (on: boolean) => {
    setAmend(on);
    if (on && !summary && !body) {
      const head = await commands.headMessage(sessionId).catch(() => null);
      if (head === null) return;
      const [first, ...rest] = head.split("\n");
      setSummary(first);
      setBody(rest.join("\n").trim());
      setLoaded(head);
    } else if (!on && loaded !== null) {
      if (message === loaded.trim()) {
        setSummary("");
        setBody("");
      }
      setLoaded(null);
    }
  };

  const commit = async () => {
    if (!canCommit) return;
    const result = await run(
      amend ? "Amending commit" : "Committing",
      () => commands.createCommit(sessionId, message, { amend, signoff }),
      {
        refs: true,
        success: (r) => ({ text: `Committed ${shortOid(r.oid)}`, detail: r.output }),
      },
    );
    if (!result) return;
    setSummary("");
    setBody("");
    setAmend(false);
    setLoaded(null);
    onCommitted(result.oid);
  };

  useImperativeHandle(ref, () => ({
    commit: () => void commit(),
    toggleAmend: () => void toggleAmend(!amend),
  }));
  const shortcuts = useShortcuts();

  const stage = (paths: string[]) => run("Staging", () => commands.stageFiles(sessionId, paths));
  const unstage = (files: StatusFile[]) =>
    run("Unstaging", () =>
      commands.unstageFiles(
        sessionId,
        files.flatMap((f) => (f.oldPath ? [f.path, f.oldPath] : [f.path])),
      ),
    );
  const discard = (files: StatusFile[]) =>
    run("Discarding", () => commands.discardFiles(sessionId, files));
  const ignore = (path: string) =>
    run("Ignoring", () => commands.ignorePath(sessionId, ignorePattern(path)));

  const stash = (files: StatusFile[]) =>
    run(
      "Stashing",
      () =>
        commands.stashPush(sessionId, {
          paths: files.map((f) => f.path),
          includeUntracked: files.some((f) => f.status === "untracked"),
        }),
      { refs: true },
    );

  const fileMenu = (files: StatusFile[], side: DiffSide): MenuItem[] => {
    const file = files[0];
    const single = files.length === 1;
    const count = single ? "" : ` ${files.length} files`;
    const names = files.map((f) => f.path);
    const items: MenuItem[] = [];
    if (file.status === "conflicted") {
      items.push({ label: "Mark resolved", disabled: busy, onSelect: () => stage(names) });
    } else if (side === "staged") {
      items.push({ label: `Unstage${count}`, disabled: busy, onSelect: () => unstage(files) });
    } else {
      items.push({ label: `Stage${count}`, disabled: busy, onSelect: () => stage(names) });
      if (!files.some((f) => f.submodule)) {
        items.push(
          { label: `Stash${count}`, disabled: busy, onSelect: () => stash(files) },
          {
            label: `Stash${count} with a message…`,
            disabled: busy,
            onSelect: () => props.onStashMessage(files),
          },
          {
            label: `Discard${count}`,
            danger: true,
            disabled: busy,
            onSelect: () => discard(files),
          },
        );
      } else if (single) {
        items.push({
          label: "Reset to recorded commit",
          disabled: busy,
          onSelect: () => onResetSubmodule(file.path),
        });
      }
      if (single && file.status === "untracked") {
        items.push({ label: "Ignore", disabled: busy, onSelect: () => ignore(file.path) });
      }
    }
    if (single) {
      const { headOid, onOpenHead } = props;
      const path = pathAtHead(file, staged);
      const openHead = (mode: "history" | "blame") => {
        if (headOid && path) onOpenHead(headOid, path, mode);
      };
      items.push(
        "separator",
        { label: "History", disabled: !headOid || !path, onSelect: () => openHead("history") },
        {
          label: "Blame",
          disabled: !headOid || !path || file.submodule,
          onSelect: () => openHead("blame"),
        },
        "separator",
        ...openFileItems(props, file),
      );
    }
    return [...items, "separator", ...copyPathItems(props.root, names)];
  };

  const fileRow = (f: StatusFile, side: DiffSide, i: number, actions: React.ReactNode) => {
    const [dir, name] = splitPath(f.path);
    const [letter, cls] = STATUS[f.status];
    const current = open?.path === f.path && open.side === side;
    const selectable = f.status !== "conflicted";
    const selected = selectable ? open?.side === side && paths.has(f.path) : current;
    const select = (e?: MouseEvent) =>
      selectable ? selectFile(side, i, e) : onOpen({ path: f.path, oldPath: f.oldPath, side });
    return (
      <li
        key={f.path}
        className={selected ? "selected" : undefined}
        title={f.oldPath ? `${f.oldPath} → ${f.path}` : f.path}
        onClick={select}
        onContextMenu={(e) => {
          e.preventDefault();
          const bulk = selectable && selected && bulkSide === side;
          if (!bulk) select();
          props.onMenu({
            x: e.clientX,
            y: e.clientY,
            items: fileMenu(bulk ? selectedFiles : [f], side),
          });
        }}
      >
        <span className={`status ${cls}`} title={f.status} role="img" aria-label={f.status}>
          {letter}
        </span>
        <button
          className="row-button file-path"
          tabIndex={i === 0 ? 0 : -1}
          aria-current={current || undefined}
          aria-pressed={selectable ? selected : undefined}
        >
          <bdi>
            <span className="muted">{dir}</span>
            {name}
          </bdi>
        </button>
        {!(selectable && bulkSide === side) && (
          <span className="file-actions" onClick={(e) => e.stopPropagation()}>
            {actions}
          </span>
        )}
      </li>
    );
  };

  return (
    <div className="working-panel">
      <div className="working-lists">
        {conflicted.length > 0 && (
          <section>
            <h4 className="files-title">
              <span className="error-text">Conflicted ({conflicted.length})</span>
            </h4>
            <p className="muted small">
              Click a file to resolve it here, or fix it in your editor and mark it resolved.
            </p>
            <ul className="file-list" onKeyDown={listKeys(".file-path")}>
              {conflicted.map((f, i) =>
                fileRow(
                  f,
                  "unstaged",
                  i,
                  <button disabled={busy} onClick={() => stage([f.path])}>
                    Mark resolved
                  </button>,
                ),
              )}
            </ul>
          </section>
        )}

        <section>
          <h4 className={bulkSide === "unstaged" ? "files-title bulk-actions" : "files-title"}>
            Unstaged (
            {bulkSide === "unstaged" ? `${selectedFiles.length} selected` : unstaged.length})
            {bulkSide === "unstaged" ? (
              <span
                className="title-actions"
                title={hasSubmodule ? "Submodule changes can only be staged or reset" : undefined}
              >
                <button disabled={busy || hasSubmodule} onClick={() => stash(selectedFiles)}>
                  Stash
                </button>
                <button disabled={busy || hasSubmodule} onClick={() => discard(selectedFiles)}>
                  Discard
                </button>
                <button disabled={busy} onClick={() => stage(selectedFiles.map((f) => f.path))}>
                  Stage
                </button>
              </span>
            ) : (
              <span className="title-actions">
                <button
                  disabled={busy || discardable.length === 0}
                  onClick={() => void discard(discardable)}
                >
                  Discard all
                </button>
                <button disabled={busy || unstaged.length === 0} onClick={() => stage([])}>
                  Stage all
                </button>
              </span>
            )}
          </h4>
          {unstaged.length === 0 && <p className="muted small">No unstaged changes.</p>}
          <ul className="file-list" onKeyDown={listKeys(".file-path")}>
            {unstaged.map((f, i) =>
              fileRow(
                f,
                "unstaged",
                i,
                <>
                  {f.status === "untracked" && (
                    <button
                      disabled={busy}
                      title={`Add ${ignorePattern(f.path)} to .gitignore`}
                      onClick={() => ignore(f.path)}
                    >
                      Ignore
                    </button>
                  )}
                  {f.submodule ? (
                    <button
                      disabled={busy}
                      title="Check out the recorded commit"
                      onClick={() => onResetSubmodule(f.path)}
                    >
                      Reset
                    </button>
                  ) : (
                    <>
                      <button disabled={busy} title="Stash this file" onClick={() => stash([f])}>
                        Stash
                      </button>
                      <button disabled={busy} onClick={() => void discard([f])}>
                        Discard
                      </button>
                    </>
                  )}
                  <button disabled={busy} onClick={() => stage([f.path])}>
                    Stage
                  </button>
                </>,
              ),
            )}
          </ul>
        </section>

        <section>
          <h4 className={bulkSide === "staged" ? "files-title bulk-actions" : "files-title"}>
            Staged ({bulkSide === "staged" ? `${selectedFiles.length} selected` : staged.length})
            <span className="title-actions">
              <button
                disabled={busy || staged.length === 0}
                onClick={() => unstage(bulkSide === "staged" ? selectedFiles : [])}
              >
                {bulkSide === "staged" ? "Unstage" : "Unstage all"}
              </button>
            </span>
          </h4>
          {staged.length === 0 && <p className="muted small">Nothing staged.</p>}
          <ul className="file-list" onKeyDown={listKeys(".file-path")}>
            {staged.map((f, i) =>
              fileRow(
                f,
                "staged",
                i,
                <button disabled={busy} onClick={() => unstage([f])}>
                  Unstage
                </button>,
              ),
            )}
          </ul>
        </section>
      </div>

      <form
        className="commit-editor"
        onSubmit={(e) => {
          e.preventDefault();
          void commit();
        }}
      >
        <div className="summary-row">
          <input
            value={summary}
            onChange={(e) => setSummary(e.currentTarget.value.replace(/\n/g, " "))}
            placeholder="Summary"
            aria-label="Commit summary"
          />
          <span
            className={`counter${summary.length > SUMMARY_HARD ? " error-text" : summary.length > SUMMARY_SOFT ? " warn" : ""}`}
            title={`Keep summaries under ${SUMMARY_SOFT} characters (${SUMMARY_HARD} at most)`}
          >
            {SUMMARY_SOFT - summary.length}
          </span>
        </div>
        <textarea
          value={body}
          onChange={(e) => setBody(e.currentTarget.value)}
          placeholder="Description"
          aria-label="Commit description"
          rows={5}
        />
        {longLines > 0 && (
          <p className="warn small">
            {longLines} line{longLines === 1 ? "" : "s"} over {BODY_WIDTH} characters
          </p>
        )}
        <div className="commit-options">
          <label className="toggle">
            <input
              type="checkbox"
              checked={amend}
              onChange={(e) => void toggleAmend(e.currentTarget.checked)}
            />
            Amend
          </label>
          <label className="toggle">
            <input
              type="checkbox"
              checked={signoff}
              onChange={(e) => setSignoff(e.currentTarget.checked)}
            />
            Sign off
          </label>
        </div>
        <button
          type="submit"
          className="primary"
          disabled={!canCommit}
          title={shortcuts.text("changes.commit")}
        >
          {amend
            ? "Amend previous commit"
            : staged.length === 0
              ? "Stage changes to commit"
              : `Commit ${staged.length} file${staged.length === 1 ? "" : "s"}`}
        </button>
      </form>
    </div>
  );
}
