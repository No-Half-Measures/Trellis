import { useEffect, useImperativeHandle, useState, type MouseEvent, type Ref } from "react";
import { commands } from "../bindings";
import { emptyDraft, loadDraft, saveDraft } from "../lib/commitDraft";
import { shortOid, splitPath } from "../lib/format";
import { listKeys } from "../lib/listKeys";
import { copyPathItems, openFileItems } from "../lib/repoActions";
import { useShortcuts } from "../lib/shortcuts";
import type { DiffSide, Run, StatusFile, WorkingStatus } from "../lib/types";
import type { MenuItem, MenuState } from "./ContextMenu";
import { FileFolder, useFileRows } from "./FileFolder";
import { FileFilter, fileMatcher } from "./FileFilter";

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
  tree: boolean;
  onToggleTree: () => void;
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
  const {
    tree,
    onToggleTree,
    ref,
    sessionId,
    root,
    headOid,
    status,
    busy,
    run,
    onResetSubmodule,
    open,
    onOpen,
    onCommitted,
  } = props;
  const [draft, setDraft] = useState(() => loadDraft(root));
  const { summary, body, amend, signoff, loaded, amendHead } = draft;
  useEffect(() => saveDraft(root, draft), [root, draft]);

  const [filter, setFilter] = useState("");
  const matches = fileMatcher(filter);
  const visible = matches
    ? {
        staged: status.staged.filter(matches),
        unstaged: status.unstaged.filter(matches),
        conflicted: status.conflicted.filter(matches),
      }
    : status;
  const { staged, unstaged, conflicted } = visible;
  const lists = {
    staged: useFileRows(staged, tree, !!matches),
    unstaged: useFileRows(unstaged, tree, !!matches),
  };
  const scope = matches ? "shown" : "all";
  const [selection, setSelection] = useState<{
    preview: WorkingFile;
    anchor: string;
    paths: Set<string>;
  } | null>(null);
  // Closing the diff or opening another file outside this list ends the selection.
  const paths = selection?.preview === open ? selection.paths : new Set(open ? [open.path] : []);
  const selectedFiles = open ? lists[open.side].rendered.filter((f) => paths.has(f.path)) : [];
  const bulkSide = selectedFiles.length > 1 ? open?.side : undefined;
  const count = (side: DiffSide | "conflicted") => {
    if (bulkSide === side) return `${selectedFiles.length} selected`;
    return matches ? `${visible[side].length} of ${status[side].length}` : visible[side].length;
  };
  const hasSubmodule = selectedFiles.some((f) => f.submodule);
  const hiddenOpen =
    open &&
    paths.size > 0 &&
    selectedFiles.length === 0 &&
    status[open.side].some((f) => f.path === open.path) &&
    !lists[open.side].rendered.some((f) => f.path === open.path);
  if (selection && (selection.preview !== open || hiddenOpen)) {
    setSelection(null);
  } else if (selection && selectedFiles.length !== paths.size) {
    // Keep surviving selections across refreshes without reselecting paths that reappear.
    setSelection({ ...selection, paths: new Set(selectedFiles.map((f) => f.path)) });
  }

  const selectFile = (side: DiffSide, i: number, e?: MouseEvent) => {
    const files = lists[side].rendered;
    const file = files[i];
    const sameSide = open?.side === side;
    const toggle = sameSide && (e?.ctrlKey || e?.metaKey);
    const anchor = sameSide ? (selection?.anchor ?? open.path) : null;
    const start = files.findIndex((f) => f.path === anchor);
    const range = e?.shiftKey && start >= 0;
    const next = new Set(toggle ? selectedFiles.map((f) => f.path) : []);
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
    !busy &&
    summary.trim() !== "" &&
    status.conflicted.length === 0 &&
    (amend ? headOid !== null && headOid === amendHead : status.staged.length > 0);

  const leaveAmend = () => {
    setDraft({
      ...emptyDraft,
      signoff,
      ...(loaded !== null && message === loaded.trim() ? {} : { summary, body }),
    });
  };

  if (amend && !busy && headOid !== null && headOid !== amendHead) leaveAmend();

  const toggleAmend = async (on: boolean) => {
    if (!on) return leaveAmend();
    if (!headOid) return;
    setDraft({ ...draft, amend: true, amendHead: headOid });
    if (!summary && !body) {
      const head = await commands.headMessage(sessionId).catch(() => null);
      if (head === null) return;
      const [first, ...rest] = head.split("\n");
      setDraft((current) =>
        current.amendHead === headOid
          ? { ...current, summary: first, body: rest.join("\n").trim(), loaded: head }
          : current,
      );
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
    saveDraft(root, emptyDraft);
    setDraft((current) => ({ ...emptyDraft, signoff: current.signoff }));
    onCommitted(result.oid);
  };

  useImperativeHandle(ref, () => ({
    commit: () => void commit(),
    toggleAmend: () => void toggleAmend(!amend),
  }));
  const shortcuts = useShortcuts();

  const stage = (paths: string[] | null) => {
    if (paths?.length === 0) return;
    return run("Staging", () => commands.stageFiles(sessionId, paths ?? []));
  };
  const unstage = (files: StatusFile[] | null) => {
    if (files?.length === 0) return;
    return run("Unstaging", () =>
      commands.unstageFiles(
        sessionId,
        files?.flatMap((f) => (f.oldPath ? [f.path, f.oldPath] : [f.path])) ?? [],
      ),
    );
  };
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

  const fileMenu = (files: StatusFile[], side: DiffSide, folder?: string): MenuItem[] => {
    const file = files[0];
    const single = !folder && files.length === 1;
    const count = single ? "" : files.length === 1 ? " 1 file" : ` ${files.length} files`;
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
      const { onOpenHead } = props;
      const path = pathAtHead(file, status.staged);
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
    return [...items, "separator", ...copyPathItems(root, folder ? [folder] : names)];
  };

  const fileRow = (
    f: StatusFile,
    side: DiffSide,
    i: number,
    actions: React.ReactNode,
    depth = 0,
    first = i === 0,
  ) => {
    const [dir, name] = splitPath(f.path);
    const [letter, cls] = STATUS[f.status];
    const current = open?.path === f.path && open.side === side;
    const selectable = f.status !== "conflicted";
    const selected = selectable ? open?.side === side && paths.has(f.path) : current;
    const select = (e?: MouseEvent) =>
      selectable ? selectFile(side, i, e) : onOpen({ path: f.path, oldPath: f.oldPath, side });
    return (
      <li
        key={"file:" + f.path}
        style={depth ? { paddingLeft: 14 + depth * 16 } : undefined}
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
          tabIndex={first ? 0 : -1}
          aria-current={current || undefined}
          aria-pressed={selectable ? selected : undefined}
        >
          <bdi>
            {(!tree || !selectable) && <span className="muted">{dir}</span>}
            {tree && selectable && !name ? splitPath(dir.slice(0, -1))[1] + "/" : name}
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

  const fileList = (side: DiffSide, actions: (f: StatusFile) => React.ReactNode) => {
    const { rows, toggle } = lists[side];
    let index = 0;
    return (
      <ul
        className={tree ? "file-list file-tree" : "file-list"}
        onKeyDown={listKeys(".file-path, .file-folder")}
      >
        {rows.map((row, i) => {
          if ("file" in row)
            return fileRow(row.file, side, index++, actions(row.file), row.depth, i === 0);
          return (
            <FileFolder
              key={"folder:" + row.path}
              row={row}
              first={i === 0}
              toggle={toggle}
              onMenu={props.onMenu}
              items={() => fileMenu(row.files, side, row.path)}
            >
              <button
                disabled={busy}
                onClick={() =>
                  side === "staged" ? unstage(row.files) : stage(row.files.map((f) => f.path))
                }
              >
                {side === "staged" ? "Unstage" : "Stage"}
              </button>
            </FileFolder>
          );
        })}
      </ul>
    );
  };

  return (
    <div className="working-panel">
      <div className="working-lists">
        {(matches || staged.length + unstaged.length + conflicted.length > 0) && (
          <FileFilter tree={tree} onToggleTree={onToggleTree} value={filter} onChange={setFilter} />
        )}
        {status.conflicted.length > 0 && (
          <section>
            <h4 className="files-title">
              <span className="error-text">Conflicted ({count("conflicted")})</span>
            </h4>
            <p className="muted small">
              {conflicted.length === 0
                ? "No files match."
                : "Click a file to resolve it here, or fix it in your editor and mark it resolved."}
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
            Unstaged ({count("unstaged")})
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
                  Discard {scope}
                </button>
                <button
                  disabled={busy || unstaged.length === 0}
                  onClick={() => stage(matches ? unstaged.map((f) => f.path) : null)}
                >
                  Stage {scope}
                </button>
              </span>
            )}
          </h4>
          {unstaged.length === 0 && (
            <p className="muted small">
              {status.unstaged.length ? "No files match." : "No unstaged changes."}
            </p>
          )}
          {fileList("unstaged", (f) => (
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
            </>
          ))}
        </section>

        <section>
          <h4 className={bulkSide === "staged" ? "files-title bulk-actions" : "files-title"}>
            Staged ({count("staged")})
            <span className="title-actions">
              <button
                disabled={busy || staged.length === 0}
                onClick={() =>
                  unstage(bulkSide === "staged" ? selectedFiles : matches ? staged : null)
                }
              >
                {bulkSide === "staged" ? "Unstage" : `Unstage ${scope}`}
              </button>
            </span>
          </h4>
          {staged.length === 0 && (
            <p className="muted small">
              {status.staged.length ? "No files match." : "Nothing staged."}
            </p>
          )}
          {fileList("staged", (f) => (
            <button disabled={busy} onClick={() => unstage([f])}>
              Unstage
            </button>
          ))}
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
            onChange={(e) =>
              setDraft({ ...draft, summary: e.currentTarget.value.replace(/\n/g, " ") })
            }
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
          onChange={(e) => setDraft({ ...draft, body: e.currentTarget.value })}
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
              disabled={!amend && !headOid}
              onChange={(e) => void toggleAmend(e.currentTarget.checked)}
            />
            Amend
          </label>
          <label className="toggle">
            <input
              type="checkbox"
              checked={signoff}
              onChange={(e) => setDraft({ ...draft, signoff: e.currentTarget.checked })}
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
            : status.staged.length === 0
              ? "Stage changes to commit"
              : `Commit ${status.staged.length} file${status.staged.length === 1 ? "" : "s"}`}
        </button>
      </form>
    </div>
  );
}
