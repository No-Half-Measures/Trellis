import { confirm } from "@tauri-apps/plugin-dialog";
import { KeyboardEvent as ReactKeyboardEvent, useEffect, useRef, useState } from "react";
import { commands, events, type IpcError_Serialize } from "../bindings";
import { errorMessage } from "../lib/format";
import type {
  GraphOptions,
  GraphRow,
  GraphSummary,
  OpenedRepo,
  RefList,
  Run,
  RunOptions,
  StashAction,
  StashRef,
  WorkingStatus,
} from "../lib/types";
import { useAsync } from "../lib/useAsync";
import { CommitPanel } from "./CommitPanel";
import { FileView, OpenFile } from "./FileView";
import { Graph } from "./Graph";
import { Sidebar } from "./Sidebar";
import { Toasts, useToasts } from "./Toasts";
import { WorkingDiffView } from "./WorkingDiffView";
import { WorkingFile, WorkingPanel } from "./WorkingPanel";

const DEFAULT_OPTIONS: GraphOptions = {
  hiddenRefs: [],
  soloRefs: [],
  hideRemotes: false,
  hideTags: false,
  hideStashes: false,
};

interface Search {
  query: string;
  hits: number[];
  index: number;
}

export function RepoView({ repo, active }: { repo: OpenedRepo; active: boolean }) {
  const id = repo.sessionId;
  const [options, setOptions] = useState(DEFAULT_OPTIONS);
  const [reload, setReload] = useState(0);
  const [selected, setSelected] = useState<{ row: number; oid: string } | null>(null);
  const [scrollTo, setScrollTo] = useState<{ row: number; n: number } | null>(null);
  const [file, setFile] = useState<OpenFile | null>(null);
  const [query, setQuery] = useState("");
  const [search, setSearch] = useState<Search | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const searchInput = useRef<HTMLInputElement>(null);
  /** The WIP row (uncommitted changes) is selected instead of a commit. */
  const [wip, setWip] = useState(false);
  const [workFile, setWorkFile] = useState<WorkingFile | null>(null);
  /** Bumped whenever the working tree or index may have changed. */
  const [workTick, setWorkTick] = useState(0);
  const [busy, setBusy] = useState<string | null>(null);
  const { toasts, push, dismiss } = useToasts();

  const graphKey = `${id}:${reload}:${JSON.stringify(options)}`;
  const graph = useAsync<GraphSummary>(graphKey, () => commands.loadGraph(id, options));
  const refs = useAsync<RefList>(`${id}:${reload}`, () => commands.refs(id), String(id));
  const status = useAsync<WorkingStatus>(
    `${id}:${workTick}`,
    () => commands.status(id),
    String(id),
  );
  const changes = status.data
    ? new Set(
        [...status.data.staged, ...status.data.unstaged, ...status.data.conflicted].map(
          (f) => f.path,
        ),
      ).size
    : 0;

  // Changes made outside the app (and by its own writes) arrive from the watcher.
  useEffect(() => {
    const unlisten = events.repoChanged.listen(({ payload }) => {
      if (payload.sessionId !== id) return;
      if (payload.refs) setReload((r) => r + 1);
      if (payload.worktree) setWorkTick((t) => t + 1);
    });
    return () => void unlisten.then((f) => f());
  }, [id]);

  const run: Run = async <T,>(label: string, fn: () => Promise<T>, opts?: RunOptions<T>) => {
    setBusy(label);
    try {
      const result = await fn();
      const done = opts?.success?.(result);
      if (done) push({ kind: "info", ...(typeof done === "string" ? { text: done } : done) });
      return result;
    } catch (err) {
      const e = err as Partial<IpcError_Serialize> | undefined;
      if (e?.kind === "stale") push({ kind: "info", text: errorMessage(err) });
      else
        push({
          kind: "error",
          text: `${label} failed`,
          detail: e?.stderr?.trim() || errorMessage(err),
        });
      return undefined;
    } finally {
      setBusy(null);
      setWorkTick((t) => t + 1);
      if (opts?.refs) setReload((r) => r + 1);
    }
  };

  const stashAction = async (stash: StashRef, action: StashAction) => {
    if (
      action === "drop" &&
      !(await confirm(`Drop stash@{${stash.index}} "${stash.message}"? This cannot be undone.`, {
        title: "Drop stash",
        kind: "warning",
        okLabel: "Drop",
      }))
    )
      return;
    const label = { apply: "Applying stash", pop: "Popping stash", drop: "Dropping stash" }[action];
    await run(label, () => commands.stashAction(id, stash.index, stash.oid, action), {
      refs: true,
    });
  };

  const selectWip = () => {
    setWip(true);
    setSelected(null);
    setFile(null);
  };

  const jumpToRow = (row: number, oid: string) => {
    setWip(false);
    setWorkFile(null);
    setSelected({ row, oid });
    setScrollTo((s) => ({ row, n: (s?.n ?? 0) + 1 }));
  };

  /** Selects `oid` if it is in the current graph. */
  const jumpToOid = async (oid: string) => {
    setFile(null);
    const row = await commands.rowOf(id, oid).catch(() => null);
    if (row === null) {
      setMessage("That commit is not in the graph. It may be hidden by a filter.");
    } else {
      setMessage(null);
      jumpToRow(row, oid);
    }
  };

  // After the graph reloads, keep the selection on the same commit, or start on HEAD.
  const selectedOid = selected?.oid;
  useEffect(() => {
    const data = graph.data;
    if (!data || wip) return;
    let live = true;
    if (selectedOid) {
      commands.rowOf(id, selectedOid).then((row) => {
        if (live) setSelected(row === null ? null : { row, oid: selectedOid });
      });
    } else if (data.headRow !== null) {
      commands.graphRows(id, data.headRow, 1).then(([row]) => {
        if (live && row) jumpToRow(row.row, row.oid);
      });
    }
    return () => {
      live = false;
    };
    // Only re-run when a new graph arrives, not when the selection moves.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [graph.data]);

  const runSearch = async (q: string) => {
    if (!q.trim()) {
      setSearch(null);
      return;
    }
    try {
      const hits = await commands.search(id, q);
      setSearch({ query: q, hits, index: 0 });
      setMessage(hits.length === 0 ? "No matching commits." : null);
      if (hits.length > 0) {
        const [row] = await commands.graphRows(id, hits[0], 1);
        if (row) jumpToRow(row.row, row.oid);
      }
    } catch (err) {
      setMessage(errorMessage(err));
    }
  };

  const stepSearch = async (delta: number) => {
    if (!search || search.hits.length === 0) return;
    const index = (search.index + delta + search.hits.length) % search.hits.length;
    setSearch({ ...search, index });
    const [row] = await commands.graphRows(id, search.hits[index], 1);
    if (row) jumpToRow(row.row, row.oid);
  };

  useEffect(() => {
    if (!active) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "F5") {
        e.preventDefault();
        setReload((r) => r + 1);
        setWorkTick((t) => t + 1);
      } else if (e.ctrlKey && e.key.toLowerCase() === "f") {
        e.preventDefault();
        searchInput.current?.focus();
        searchInput.current?.select();
      } else if (e.key === "Escape" && (file || workFile)) {
        setFile(null);
        setWorkFile(null);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [active, file, workFile]);

  const onSearchKey = (e: ReactKeyboardEvent<HTMLInputElement>) => {
    if (e.key === "Enter") {
      e.preventDefault();
      if (search && search.query === query) stepSearch(e.shiftKey ? -1 : 1);
      else runSearch(query);
    } else if (e.key === "Escape") {
      setQuery("");
      setSearch(null);
      setMessage(null);
    }
  };

  const highlight = search ? new Set(search.hits) : null;
  const filtered = options.soloRefs.length + options.hiddenRefs.length;

  return (
    <div className="repo" style={{ display: active ? undefined : "none" }}>
      <header className="toolbar">
        <button
          onClick={() => {
            setReload((r) => r + 1);
            setWorkTick((t) => t + 1);
          }}
          title="Reload refs, graph and status (F5)"
        >
          ⟳ Refresh
        </button>
        <span className="toolbar-group">
          <button
            disabled={busy !== null || changes === 0}
            title="Stash all changes, including untracked files"
            onClick={() =>
              run("Stashing", () => commands.stashPush(id, { includeUntracked: true }), {
                refs: true,
                success: () => "Stashed changes",
              })
            }
          >
            Stash
          </button>
          <button
            disabled={busy !== null || !refs.data?.stashes.length}
            title="Apply and drop the newest stash"
            onClick={() => refs.data && void stashAction(refs.data.stashes[0], "pop")}
          >
            Pop
          </button>
        </span>
        <span className="toolbar-group">
          {(
            [
              ["hideRemotes", "Remotes"],
              ["hideTags", "Tags"],
              ["hideStashes", "Stashes"],
            ] as const
          ).map(([key, label]) => (
            <label key={key} className="toggle">
              <input
                type="checkbox"
                checked={!options[key]}
                onChange={(e) => setOptions({ ...options, [key]: !e.currentTarget.checked })}
              />
              {label}
            </label>
          ))}
        </span>
        {filtered > 0 && (
          <span className="toolbar-group">
            <span className="muted">
              {options.soloRefs.length > 0 && `Solo ${options.soloRefs.length}`}
              {options.soloRefs.length > 0 && options.hiddenRefs.length > 0 && " · "}
              {options.hiddenRefs.length > 0 && `Hidden ${options.hiddenRefs.length}`}
            </span>
            <button
              className="link"
              onClick={() => setOptions({ ...options, soloRefs: [], hiddenRefs: [] })}
            >
              Reset
            </button>
          </span>
        )}
        <span className="search">
          <input
            ref={searchInput}
            value={query}
            onChange={(e) => setQuery(e.currentTarget.value)}
            onKeyDown={onSearchKey}
            placeholder="Search commits (Ctrl+F): text, author: message: file: change: commit: before: after: @me"
            aria-label="Search commits"
          />
          {search && search.hits.length > 0 && (
            <>
              <span className="muted">
                {search.index + 1}/{search.hits.length}
              </span>
              <button onClick={() => stepSearch(-1)} title="Previous (Shift+Enter)">
                ↑
              </button>
              <button onClick={() => stepSearch(1)} title="Next (Enter)">
                ↓
              </button>
            </>
          )}
        </span>
      </header>

      {refs.data ? (
        <Sidebar
          refs={refs.data}
          options={options}
          onOptions={setOptions}
          onJump={(oid) => void jumpToOid(oid)}
          onStash={(s, action) => void stashAction(s, action)}
          busy={busy !== null}
        />
      ) : (
        <aside className="sidebar">{refs.error && <p className="error">{refs.error}</p>}</aside>
      )}

      <main className="center">
        {message && (
          <div className="banner" role="status">
            {message}
            <button className="link" onClick={() => setMessage(null)}>
              Dismiss
            </button>
          </div>
        )}
        {wip && workFile && (
          <WorkingDiffView
            sessionId={id}
            file={workFile}
            tick={workTick}
            busy={busy !== null}
            run={run}
            onSide={(side) => setWorkFile({ ...workFile, side })}
            onClose={() => setWorkFile(null)}
          />
        )}
        {file && (
          <FileView
            sessionId={id}
            file={file}
            onMode={(mode) => setFile({ ...file, mode })}
            onClose={() => setFile(null)}
            onSelectOid={(oid) => void jumpToOid(oid)}
          />
        )}
        <div
          className="graph-host"
          style={{ display: file || (wip && workFile) ? "none" : undefined }}
        >
          {graph.error && <p className="error">{graph.error}</p>}
          {graph.loading && <p className="hint">Loading history…</p>}
          {graph.data && graph.data.totalRows === 0 && changes === 0 && (
            <p className="hint">No commits yet.</p>
          )}
          {graph.data && (graph.data.totalRows > 0 || changes > 0) && (
            <Graph
              key={graphKey}
              sessionId={id}
              summary={graph.data}
              selectedRow={selected?.row ?? null}
              onSelect={(row: GraphRow) => {
                setWip(false);
                setWorkFile(null);
                setSelected({ row: row.row, oid: row.oid });
              }}
              highlight={highlight}
              scrollTo={scrollTo}
              wip={changes > 0 ? { changes } : null}
              wipSelected={wip}
              onSelectWip={selectWip}
            />
          )}
        </div>
      </main>

      <aside className="details">
        {status.data && (
          // Stays mounted while hidden so a commit message draft survives.
          <div className="details-wip" style={{ display: wip ? undefined : "none" }}>
            <WorkingPanel
              sessionId={id}
              status={status.data}
              busy={busy !== null}
              run={run}
              open={workFile}
              onOpen={setWorkFile}
              onCommitted={(oid) => {
                setWip(false);
                setWorkFile(null);
                setSelected({ row: 0, oid });
              }}
            />
          </div>
        )}
        {status.error && wip && <p className="error">{status.error}</p>}
        {wip ? null : selected ? (
          <CommitPanel
            sessionId={id}
            oid={selected.oid}
            openPath={file?.oid === selected.oid ? file.path : null}
            onSelectOid={(oid) => void jumpToOid(oid)}
            onOpenFile={(f, mode) =>
              setFile({ oid: selected.oid, path: f.path, oldPath: f.oldPath, mode })
            }
          />
        ) : (
          <p className="hint">Select a commit to see its details.</p>
        )}
      </aside>
      {busy && <div className="busy">{busy}…</div>}
      <Toasts toasts={toasts} onDismiss={dismiss} />
    </div>
  );
}
