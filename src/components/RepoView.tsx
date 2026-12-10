import { Channel } from "@tauri-apps/api/core";
import { confirm } from "@tauri-apps/plugin-dialog";
import { KeyboardEvent as ReactKeyboardEvent, useEffect, useRef, useState } from "react";
import { commands, events, type IpcError_Serialize } from "../bindings";
import { errorMessage, savePref, shortOid } from "../lib/format";
import type { DragItem, DropTarget } from "../lib/dnd";
import { nextOpId } from "../lib/network";
import {
  checkout,
  commitMenu,
  dropMenu,
  fetchRemote,
  pull,
  PULL_MODE_KEY,
  pullModePref,
  pushBranch,
  refMenu,
  remoteMenu,
  remoteName,
  type ActionContext,
} from "../lib/repoActions";
import type {
  GraphOptions,
  GraphRow,
  GraphSummary,
  OpControl,
  OpOutcome,
  OpState,
  OpenedRepo,
  Profile,
  Progress,
  PullMode,
  RefList,
  Remote,
  RepoProfile,
  Run,
  RunNetwork,
  RunOptions,
  StashAction,
  StashRef,
  UndoState,
  WorkingStatus,
} from "../lib/types";
import { useAsync } from "../lib/useAsync";
import { CommitPanel } from "./CommitPanel";
import { ContextMenu, type MenuState } from "./ContextMenu";
import { FileView, OpenFile } from "./FileView";
import { Graph } from "./Graph";
import { MergeEditor } from "./MergeEditor";
import { OP_NAMES, OpBanner } from "./OpBanner";
import { ProfilesDialog } from "./ProfilesDialog";
import { RepoDialog, type DialogSpec } from "./RepoDialog";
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

/** How often remotes are fetched in the background. */
const AUTO_FETCH_MS = 10 * 60 * 1000;

const PULL_LABELS: Record<PullMode, string> = {
  fastForwardOnly: "Fast-forward only",
  merge: "Merge",
  rebase: "Rebase",
};

interface NetworkOp {
  label: string;
  opId: number;
  progress: Progress | null;
}

interface Search {
  query: string;
  hits: number[];
  index: number;
}

/** Whether a key press belongs to a text field rather than the app. */
const isEditable = (target: EventTarget | null) =>
  target instanceof HTMLElement &&
  (target.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(target.tagName));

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
  const [menu, setMenu] = useState<MenuState | null>(null);
  const [dialog, setDialog] = useState<DialogSpec | null>(null);
  const [network, setNetwork] = useState<NetworkOp | null>(null);
  const [pullMode, setPullMode] = useState(pullModePref);

  const [profilesOpen, setProfilesOpen] = useState(false);
  const [profileTick, setProfileTick] = useState(0);

  const graphKey = `${id}:${reload}:${JSON.stringify(options)}`;
  const graph = useAsync<GraphSummary>(graphKey, () => commands.loadGraph(id, options));
  const refs = useAsync<RefList>(`${id}:${reload}`, () => commands.refs(id), String(id));
  const remotes = useAsync<Remote[]>(`${id}:${reload}`, () => commands.remotes(id), String(id));
  const status = useAsync<WorkingStatus>(
    `${id}:${workTick}`,
    () => commands.status(id),
    String(id),
  );
  const op = useAsync<OpState | null>(
    `${id}:${reload}:${workTick}`,
    () => commands.opState(id),
    String(id),
  );
  const undo = useAsync<UndoState>(
    `${id}:${reload}:${workTick}`,
    () => commands.undoState(id),
    String(id),
  );
  // `active` is part of the keys because another tab may have edited the profiles.
  const profiles = useAsync<Profile[]>(
    `${active}:${profileTick}`,
    () => commands.profiles(),
    "profiles",
  );
  const profile = useAsync<RepoProfile>(
    `${id}:${active}:${profileTick}`,
    () => commands.repoProfile(id),
    String(id),
  );
  const conflicted =
    workFile !== null && (status.data?.conflicted.some((f) => f.path === workFile.path) ?? false);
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
      const before = await commands.undoState(id).catch(() => null);
      const result = await fn();
      const done = opts?.success?.(result);
      // Offer to undo an action that was just recorded (redo re-records with its old id).
      const after = await commands.undoState(id).catch(() => null);
      const recorded =
        after?.undo && Number(after.undo.id) > Number(before?.undo?.id ?? 0) ? after.undo : null;
      const action = recorded ? { label: "Undo", onClick: () => void step(false) } : undefined;
      if (done)
        push({ kind: "info", ...(typeof done === "string" ? { text: done } : done), action });
      else if (recorded) push({ kind: "info", text: recorded.label, action });
      return result;
    } catch (err) {
      const e = err as Partial<IpcError_Serialize> | undefined;
      if (e?.kind === "stale" || e?.kind === "refused")
        push({ kind: "info", text: errorMessage(err) });
      else if (e?.kind === "cancelled") push({ kind: "info", text: `${label} cancelled` });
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

  const step = (redo: boolean) =>
    run(redo ? "Redo" : "Undo", () => (redo ? commands.redo(id) : commands.undo(id)), {
      refs: true,
      success: (label) => `${redo ? "Redid" : "Undid"}: ${label}`,
    });
  const stepRef = useRef(step);
  useEffect(() => {
    stepRef.current = step;
  });

  const runNetwork: RunNetwork = (label, fn, opts) => {
    const opId = nextOpId();
    const channel = new Channel<Progress>();
    channel.onmessage = (progress) =>
      setNetwork((n) => (n?.opId === opId ? { ...n, progress } : n));
    setNetwork({ label, opId, progress: null });
    return run(label, () => fn(opId, channel), opts).finally(() =>
      setNetwork((n) => (n?.opId === opId ? null : n)),
    );
  };

  // Keep remote-tracking branches fresh. Failures are silent; a manual fetch reports them.
  const busyRef = useRef(busy);
  useEffect(() => {
    busyRef.current = busy;
  }, [busy]);
  const hasRemotes = (remotes.data?.length ?? 0) > 0;
  useEffect(() => {
    if (!hasRemotes) return;
    const timer = setInterval(() => {
      if (busyRef.current !== null) return;
      commands
        .fetch(id, nextOpId(), null, true, new Channel<Progress>())
        .then(() => setReload((r) => r + 1))
        .catch(() => {});
    }, AUTO_FETCH_MS);
    return () => clearInterval(timer);
  }, [id, hasRemotes]);

  const stashAction = async (stash: StashRef, action: StashAction) => {
    const label = { apply: "Applying stash", pop: "Popping stash", drop: "Dropping stash" }[action];
    await run(label, () => commands.stashAction(id, stash.index, stash.oid, action), {
      refs: true,
    });
  };

  const onOutcome = (what: string, outcome: OpOutcome) => {
    if (outcome.conflicts) {
      push({
        kind: "info",
        text: `${what} stopped on conflicts. Resolve and stage them, then continue.`,
      });
      selectWip();
    } else if (outcome.stopped) {
      push({
        kind: "info",
        text: `${what} paused so you can amend the commit. Continue when ready.`,
      });
      selectWip();
    } else {
      push({ kind: "info", text: `${what} done`, detail: outcome.output || null });
    }
  };

  const actions: ActionContext = {
    sessionId: id,
    refs: refs.data,
    run,
    runNetwork,
    remotes: remotes.data ?? [],
    openDialog: setDialog,
    onOutcome,
  };

  const onDrop = (item: DragItem, target: DropTarget, x: number, y: number) => {
    const items = dropMenu(actions, item, target);
    if (items.length > 0 && busy === null) setMenu({ x, y, items });
  };

  const chooseProfile = async (profileId: string | null) => {
    await run("Switching profile", () => commands.setRepoProfile(id, profileId));
    setProfileTick((t) => t + 1);
  };

  const writeIdentity = async (current: Profile) => {
    const ok = await confirm(
      `Write “${current.label}” to this repository's .git/config? Its name, email and signing settings there are replaced, and other Git tools will use them.`,
      { title: "Write to repository config", okLabel: "Write" },
    );
    if (!ok) return;
    await run("Writing config", () => commands.writeIdentity(id), {
      success: () => `Wrote ${current.label} to .git/config`,
    });
    setProfileTick((t) => t + 1);
  };

  const profileMenu = (x: number, y: number) => {
    const current = profile.data?.profile ?? null;
    const item = (p: Profile | null) => ({
      label: `${p?.id === current?.id ? "✓ " : ""}${p?.label ?? "No profile (Git's own settings)"}`,
      onSelect: () => void chooseProfile(p?.id ?? null),
    });
    setMenu({
      x,
      y,
      items: [
        item(null),
        ...(profiles.data ?? []).map(item),
        "separator",
        {
          label: "Write to repository config…",
          disabled: current === null,
          onSelect: () => current && void writeIdentity(current),
        },
        { label: "Manage profiles…", onSelect: () => setProfilesOpen(true) },
      ],
    });
  };

  const controlOp = async (action: OpControl) => {
    if (
      action === "abort" &&
      !(await confirm("Abort and return to the state before the operation started?", {
        title: "Abort",
        kind: "warning",
        okLabel: "Abort",
      }))
    )
      return;
    const label = { continue: "Continuing", skip: "Skipping", abort: "Aborting" }[action];
    const outcome = await run(label, () => commands.opControl(id, action), { refs: true });
    if (outcome && action !== "abort")
      onOutcome(op.data ? OP_NAMES[op.data.kind] : "Operation", outcome);
    // Finished: the file that was open belongs to the old state.
    if (outcome && !outcome.stopped) setWorkFile(null);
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
      } else if (
        e.ctrlKey &&
        !e.altKey &&
        ["z", "y"].includes(e.key.toLowerCase()) &&
        !isEditable(e.target)
      ) {
        e.preventDefault();
        if (busyRef.current === null)
          void stepRef.current(e.key.toLowerCase() === "y" || e.shiftKey);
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

  const headBranch = refs.data?.local.find((b) => b.name === refs.data?.headBranch);
  const highlight = search ? new Set(search.hits) : null;
  const filtered = options.soloRefs.length + options.hiddenRefs.length;

  return (
    <div className="repo" style={{ display: active ? undefined : "none" }}>
      <header className="toolbar">
        <span className="toolbar-group">
          <button
            disabled={busy !== null || !undo.data?.undo}
            title={undo.data?.undo ? `Undo: ${undo.data.undo.label} (Ctrl+Z)` : "Nothing to undo"}
            onClick={() => void step(false)}
          >
            ↶ Undo
          </button>
          <button
            disabled={busy !== null || !undo.data?.redo}
            title={undo.data?.redo ? `Redo: ${undo.data.redo.label} (Ctrl+Y)` : "Nothing to redo"}
            onClick={() => void step(true)}
          >
            ↷ Redo
          </button>
        </span>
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
            disabled={busy !== null || !hasRemotes}
            title="Fetch all remotes"
            onClick={() => void fetchRemote(actions, null)}
          >
            Fetch
          </button>
          <span className="split-button">
            <button
              disabled={busy !== null || !headBranch?.upstream || headBranch.upstream.gone}
              title={
                headBranch?.upstream
                  ? `Pull ${headBranch.upstream.name} (${PULL_LABELS[pullMode].toLowerCase()})`
                  : "The current branch has no upstream"
              }
              onClick={() => void pull(actions, pullMode)}
            >
              Pull
            </button>
            <select
              aria-label="Pull mode"
              value={pullMode}
              onChange={(e) => {
                const mode = e.currentTarget.value as PullMode;
                setPullMode(mode);
                savePref(PULL_MODE_KEY, mode);
              }}
            >
              {Object.entries(PULL_LABELS).map(([mode, label]) => (
                <option key={mode} value={mode}>
                  {label}
                </option>
              ))}
            </select>
          </span>
          <button
            disabled={busy !== null || !hasRemotes || !headBranch}
            title={
              headBranch?.upstream && !headBranch.upstream.gone
                ? `Push to ${headBranch.upstream.name}`
                : "Push the current branch"
            }
            onClick={() => headBranch && void pushBranch(actions, headBranch)}
          >
            Push
            {headBranch?.upstream && headBranch.upstream.ahead > 0
              ? ` ${headBranch.upstream.ahead}`
              : ""}
          </button>
        </span>
        <button
          disabled={busy !== null || !refs.data?.headOid}
          title="Create a branch at HEAD"
          onClick={() =>
            refs.data?.headOid &&
            setDialog({
              kind: "createBranch",
              start: refs.data.headOid,
              label: `HEAD (${refs.data.headBranch ?? shortOid(refs.data.headOid)})`,
            })
          }
        >
          Branch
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
        <button
          className="profile-button"
          disabled={busy !== null}
          title={
            profile.data?.identity
              ? `Committing as ${profile.data.identity}`
              : "No name and email set for commits"
          }
          onClick={(e) => {
            const { left, bottom } = e.currentTarget.getBoundingClientRect();
            profileMenu(left, bottom + 4);
          }}
        >
          {profile.data?.profile?.label ?? "No profile"} ▾
        </button>
      </header>

      {refs.data ? (
        <Sidebar
          refs={refs.data}
          options={options}
          onOptions={setOptions}
          onJump={(oid) => void jumpToOid(oid)}
          onStash={(s, action) => void stashAction(s, action)}
          remotes={remotes.data ?? []}
          onRefMenu={(section, ref, x, y) =>
            setMenu({ x, y, items: refMenu(actions, section, ref) })
          }
          onRemoteMenu={(remote, x, y) => setMenu({ x, y, items: remoteMenu(actions, remote) })}
          onAddRemote={() => setDialog({ kind: "addRemote" })}
          onDrop={onDrop}
          onCheckout={(section, ref) =>
            void checkout(
              actions,
              section === "local"
                ? { kind: "local", name: ref.name }
                : section === "remote"
                  ? { kind: "remote", name: remoteName(ref.fullName) }
                  : { kind: "detached", oid: ref.target },
              section === "remote" ? remoteName(ref.fullName) : ref.name,
            )
          }
          busy={busy !== null}
        />
      ) : (
        <aside className="sidebar">{refs.error && <p className="error">{refs.error}</p>}</aside>
      )}

      <main className="center">
        {op.data && (
          <OpBanner
            state={op.data}
            conflicts={status.data?.conflicted.length ?? 0}
            busy={busy !== null}
            onControl={(a) => void controlOp(a)}
            onShowChanges={selectWip}
          />
        )}
        {message && (
          <div className="banner" role="status">
            {message}
            <button className="link" onClick={() => setMessage(null)}>
              Dismiss
            </button>
          </div>
        )}
        {wip && workFile && conflicted && (
          <MergeEditor
            key={workFile.path}
            sessionId={id}
            path={workFile.path}
            op={op.data?.kind ?? null}
            busy={busy !== null}
            run={run}
            onClose={() => setWorkFile(null)}
            onResolved={() => setWorkFile({ path: workFile.path, oldPath: null, side: "staged" })}
          />
        )}
        {wip && workFile && !conflicted && (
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
              onRowMenu={(row, x, y) => setMenu({ x, y, items: commitMenu(actions, row) })}
              onDrop={onDrop}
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
      {network ? (
        <div className="busy network" role="status">
          <span>{network.label}…</span>
          {network.progress && (
            <span className="progress">
              <span className="muted">{network.progress.phase}</span>
              <progress max={100} value={network.progress.percent ?? undefined} />
            </span>
          )}
          <button className="link" onClick={() => void commands.cancelOp(network.opId)}>
            Cancel
          </button>
        </div>
      ) : (
        busy && <div className="busy">{busy}…</div>
      )}
      <Toasts toasts={toasts} onDismiss={dismiss} />
      {menu && <ContextMenu menu={menu} onClose={() => setMenu(null)} />}
      {dialog && <RepoDialog ctx={actions} spec={dialog} onClose={() => setDialog(null)} />}
      {profilesOpen && profiles.data && (
        <ProfilesDialog
          sessionId={id}
          repoName={repo.name}
          profiles={profiles.data}
          run={run}
          onChanged={() => setProfileTick((t) => t + 1)}
          onClose={() => setProfilesOpen(false)}
        />
      )}
    </div>
  );
}
