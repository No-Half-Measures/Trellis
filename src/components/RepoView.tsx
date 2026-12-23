import { Channel } from "@tauri-apps/api/core";
import { confirm } from "@tauri-apps/plugin-dialog";
import {
  KeyboardEvent as ReactKeyboardEvent,
  useCallback,
  useEffect,
  useId,
  useImperativeHandle,
  useRef,
  useState,
  type Ref,
} from "react";
import { commands, type IpcError_Serialize } from "../bindings";
import { errorMessage, loadPref, savePref, shortOid } from "../lib/format";
import type { DragItem, DropTarget } from "../lib/dnd";
import { rangeMenu } from "../lib/historyEdits";
import { nextOpId } from "../lib/network";
import {
  checkout,
  checkoutPull,
  commitMenu,
  createPull,
  dropMenu,
  fetchRemote,
  pull,
  PULL_MODE_KEY,
  pullMenu,
  openWebPage,
  pullModePref,
  pushBranch,
  refMenu,
  refPaletteItems,
  remoteMenu,
  remoteName,
  submoduleMenu,
  submodulePath,
  updateSubmodules,
  worktreeMenu,
  type ActionContext,
} from "../lib/repoActions";
import { useShortcuts, type CommandMap, type PaletteItem } from "../lib/shortcuts";
import type {
  CommitLine,
  DiffSide,
  GraphOptions,
  GraphRow,
  GraphSummary,
  HostedRepo,
  OpControl,
  OpOutcome,
  OpState,
  OpenedRepo,
  Profile,
  Progress,
  PullMode,
  PullRequest,
  RefList,
  Remote,
  RepoProfile,
  Run,
  RunNetwork,
  RunOptions,
  StashAction,
  StashRef,
  StatusFile,
  Submodule,
  UndoState,
  WorkingStatus,
  Worktree,
} from "../lib/types";
import { useAsync } from "../lib/useAsync";
import { useCommitStatuses } from "../lib/useCommitStatuses";
import { useRefresh } from "../lib/useRefresh";
import { useComparison, type Compare } from "../lib/useComparison";
import { ComparePanel } from "./ComparePanel";
import { RangePanel } from "./RangePanel";
import { CommitPanel } from "./CommitPanel";
import { ContextMenu, type MenuState } from "./ContextMenu";
import { FileView, OpenFile } from "./FileView";
import { Graph } from "./Graph";
import { LfsDialog } from "./LfsDialog";
import { MergeEditor } from "./MergeEditor";
import { OP_NAMES, OpBanner } from "./OpBanner";
import { ProfilesDialog } from "./ProfilesDialog";
import { RepoDialog, type DialogSpec } from "./RepoDialog";
import { Sidebar } from "./Sidebar";
import { COMMANDS } from "../lib/commands";
import { ToolbarIcon } from "./ToolbarIcon";
import { TerminalPanel } from "./TerminalPanel";
import { Toasts, useToasts } from "./Toasts";
import { WorkingDiffView } from "./WorkingDiffView";
import { ignorePattern, WorkingFile, WorkingPanel, type CommitDraft } from "./WorkingPanel";

const visibility = [
  ["hideRemotes", "Remotes"],
  ["hideTags", "Tags"],
  ["hideStashes", "Stashes"],
] as const;

const DEFAULT_OPTIONS: GraphOptions = {
  hiddenRefs: [],
  soloRefs: [],
  hideRemotes: false,
  hideTags: false,
  hideStashes: false,
};

/** How often the open tab's pull requests are reloaded. */
const PULLS_MS = 2 * 60 * 1000;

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

/** What the app's shortcuts and command palette can do in a repository. */
export interface RepoHandle {
  commands: () => CommandMap;
  /** Palette-only entries for the branches, files, stashes and profiles that exist now. */
  more: () => PaletteItem[];
}

interface Props {
  ref: Ref<RepoHandle>;
  repo: OpenedRepo;
  active: boolean;
  /** Opens another repository folder in its own tab. */
  onOpen: (path: string) => void;
  /** Changes when hosting accounts do. */
  accountsTick: number;
  /** Minutes between background fetches; 0 for none. */
  autoFetchMinutes: number;
  /** Shows the hosting accounts. */
  onAccounts: () => void;
  onSettings: () => void;
}

export function RepoView(props: Props) {
  const { ref, repo, active, onOpen, accountsTick, autoFetchMinutes, onAccounts } = props;
  const id = repo.sessionId;
  const [options, setOptions] = useState(DEFAULT_OPTIONS);
  const [selected, setSelected] = useState<{ row: number | null; oid: string } | null>(null);
  const [range, setRange] = useState<CommitLine[]>([]);
  const rangeOids = new Set(range.map((c) => c.oid));
  const [rangeRequest, setRangeRequest] = useState<{ from: string; to: string } | null>(null);
  const clearRange = useCallback(() => {
    setRangeRequest(null);
    setRange([]);
  }, []);
  const [scrollTo, setScrollTo] = useState<{ row: number; n: number } | null>(null);
  const [file, setFile] = useState<OpenFile | null>(null);
  const [query, setQuery] = useState("");
  const [search, setSearch] = useState<Search | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const searchInput = useRef<HTMLInputElement>(null);
  /** The WIP row (uncommitted changes) is selected instead of a commit. */
  const [wip, setWip] = useState(false);
  const [workFile, setWorkFile] = useState<WorkingFile | null>(null);
  const { reload, workTick, refresh, forget } = useRefresh(id, active);
  const [busy, setBusy] = useState<string | null>(null);
  const { toasts, push, dismiss } = useToasts();
  const [menu, setMenu] = useState<MenuState | null>(null);
  const [dialog, setDialog] = useState<DialogSpec | null>(null);
  const [network, setNetwork] = useState<NetworkOp | null>(null);
  const [fileLayout, setFileLayout] = useState(() =>
    loadPref("fileLayout", "list", ["list", "tree"] as const),
  );
  const toggleFileTree = () => {
    const next = fileLayout === "list" ? "tree" : "list";
    setFileLayout(next);
    savePref("fileLayout", next);
  };
  const [pullMode, setPullMode] = useState(pullModePref);

  /** A hidden terminal keeps its shell running. */
  const [terminal, setTerminal] = useState<"closed" | "open" | "hidden">("closed");
  const [lfsOpen, setLfsOpen] = useState(false);
  const [profilesOpen, setProfilesOpen] = useState(false);
  const [profileTick, setProfileTick] = useState(0);

  // `null` until the tab is first shown, which skips the calls.
  const refsKey = reload === null ? null : `${id}:${reload}`;
  const workKey = workTick === null ? null : `${id}:${workTick}`;
  const repoKey = refsKey && workKey && `${refsKey}:${workTick}`;

  const [compare, setCompare] = useState<Compare | null>(null);
  const fromInput = useRef<HTMLInputElement>(null);
  const result = useComparison(id, compare, refsKey, repoKey);
  const ends = result.data && [result.data.from, result.data.to];
  const anchor = wip ? null : selected?.oid;
  const keepFrom =
    ends && anchor !== undefined && !ends.includes(anchor) ? compare?.from : undefined;
  if (
    file?.comparison &&
    (file.comparison.base !== result.data?.base || file.comparison.to !== result.data?.to)
  )
    setFile(null);
  const changeCompare = (next: Compare | null) => {
    clearRange();
    setCompare(next);
    setFile(null);
    setWorkFile(null);
  };
  const graph = useAsync<GraphSummary>(
    refsKey && `${refsKey}:${JSON.stringify(options)}`,
    () => commands.loadGraph(id, options),
    String(id),
  );
  const refs = useAsync<RefList>(refsKey, () => commands.refs(id), String(id));
  useEffect(() => {
    if (graph.error || refs.error) forget();
  }, [graph.error, refs.error, forget]);
  const remotes = useAsync<Remote[]>(refsKey, () => commands.remotes(id), String(id));
  const worktrees = useAsync<Worktree[]>(refsKey, () => commands.worktrees(id), String(id));
  const status = useAsync<WorkingStatus>(workKey, () => commands.status(id), String(id));
  const submodules = useAsync<Submodule[]>(repoKey, () => commands.submodules(id), String(id));
  const usesLfs = useAsync<boolean>(repoKey, () => commands.usesLfs(id), String(id));
  const op = useAsync<OpState | null>(repoKey, () => commands.opState(id), String(id));
  const undo = useAsync<UndoState>(repoKey, () => commands.undoState(id), String(id));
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
  const hosted = useAsync<HostedRepo | null>(
    refsKey && `${refsKey}:${accountsTick}:${profileTick}`,
    () => commands.hostedRepo(id),
    String(id),
  );
  const account = hosted.data?.account ?? null;
  const [pullsTick, setPullsTick] = useState(0);
  const reloadPulls = () => setPullsTick((t) => t + 1);
  const pullsKey = `${id}:${hosted.data?.remote}:${hosted.data?.path}:${account}`;
  const pulls = useAsync<PullRequest[]>(
    account && `${pullsKey}:${accountsTick}:${pullsTick}`,
    () => commands.pullRequests(id),
    pullsKey,
  );
  useEffect(() => {
    if (!active || !account) return;
    const timer = setInterval(() => setPullsTick((t) => t + 1), PULLS_MS);
    return () => clearInterval(timer);
  }, [active, account]);
  const [visibleCommits, setVisibleCommits] = useState("");
  const statuses = useCommitStatuses(
    id,
    account && `${pullsKey}:${accountsTick}`,
    active,
    [
      ...new Set([...visibleCommits.split(" "), ...(pulls.data ?? []).map((p) => p.headOid)]),
    ].filter(Boolean),
  );
  const selectedCommit = useAsync<GraphRow | undefined>(
    selected && selected.row !== null && graph.data
      ? `${id}:${graph.data.generation}:${selected.row}:${selected.oid}`
      : null,
    async () =>
      (await commands.graphRows(id, selected!.row!, 1)).find((r) => r.oid === selected!.oid),
  );
  const draft = useRef<CommitDraft>(null);
  const shortcuts = useShortcuts();
  const conflicted =
    workFile !== null && (status.data?.conflicted.some((f) => f.path === workFile.path) ?? false);
  const changedFiles = status.data
    ? [...status.data.staged, ...status.data.unstaged, ...status.data.conflicted]
    : [];
  const changes = new Set(changedFiles.map((f) => f.path)).size;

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
        push({ kind: "info", action, ...(typeof done === "string" ? { text: done } : done) });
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
      refresh({ refs: opts?.refs ?? false, worktree: true });
    }
  };

  const step = (redo: boolean) =>
    run(redo ? "Redo" : "Undo", () => (redo ? commands.redo(id) : commands.undo(id)), {
      refs: true,
      success: (label) => `${redo ? "Redid" : "Undid"}: ${label}`,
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
    if (!hasRemotes || !autoFetchMinutes) return;
    const timer = setInterval(() => {
      if (busyRef.current !== null) return;
      commands
        .fetch(id, nextOpId(), null, true, new Channel<Progress>())
        .then(() => refresh({ refs: true, worktree: false }))
        .catch(() => {});
    }, autoFetchMinutes * 60_000);
    return () => clearInterval(timer);
  }, [id, hasRemotes, autoFetchMinutes, refresh]);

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

  const onEdited = (oid: string | null) => {
    changeCompare(null);
    setWip(false);
    setSelected(oid ? { row: null, oid } : null);
  };

  const actions: ActionContext = {
    onEdited,
    hasStaged: !!status.data?.staged.length,
    compare: (from, to) => changeCompare({ from, to, sinceSplit: false }),
    sessionId: id,
    refs: refs.data,
    run,
    runNetwork,
    remotes: remotes.data ?? [],
    worktrees: worktrees.data ?? [],
    submodules: submodules.data ?? [],
    root: repo.path,
    hosted: hosted.data ?? null,
    pulls: pulls.data ?? [],
    reloadPulls,
    openPath: onOpen,
    openDialog: setDialog,
    onOutcome,
  };

  const resetSubmodule = (path: string) => {
    const submodule = submodules.data?.find((s) => s.path === path);
    if (submodule) void updateSubmodules(actions, [submodule]);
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
    const current = currentProfile;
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

  useEffect(() => {
    if (!rangeRequest) return;
    let live = true;
    commands.commitRange(id, rangeRequest.from, rangeRequest.to).then(
      (commits) => {
        if (!live) return;
        setCompare(null);
        setFile(null);
        setWorkFile(null);
        setRange(commits);
      },
      (err) => {
        if (live) push({ kind: "info", text: errorMessage(err) });
      },
    );
    return () => {
      live = false;
    };
  }, [id, rangeRequest, push]);

  const selectWip = () => {
    clearRange();
    setCompare(null);
    setWip(true);
    setSelected(null);
    setFile(null);
  };

  const jumpToRow = (row: number, oid: string) => {
    changeCompare(null);
    setWip(false);
    setWorkFile(null);
    setSelected({ row, oid });
    setScrollTo((s) => ({ row, n: (s?.n ?? 0) + 1 }));
  };

  /** Selects `oid` if it is in the current graph. */
  const jumpToOid = async (
    oid: string,
    missing = "That commit is not in the graph. It may be hidden by a filter.",
  ) => {
    setFile(null);
    clearRange();
    const row = await commands.rowOf(id, oid).catch(() => null);
    if (row === null) {
      setMessage(missing);
    } else {
      setMessage(null);
      jumpToRow(row, oid);
    }
  };

  const newest = range[range.length - 1]?.oid;
  useEffect(() => {
    if (!graph.data || !newest) return;
    let live = true;
    commands.rowOf(id, newest).then((row) => {
      if (live && row === null) setRange([]);
    });
    return () => {
      live = false;
    };
  }, [graph.data, id, newest]);

  const selectedOid = selected?.oid;
  const previousGraph = useRef(graph.data);
  useEffect(() => {
    const data = graph.data;
    const reloaded = previousGraph.current !== data;
    previousGraph.current = data;
    if (!data || wip) return;
    let live = true;
    if (selectedOid) {
      commands.rowOf(id, selectedOid).then((row) => {
        // A newly written commit may not be in the graph until the next refresh.
        if (!live || (row === null && !reloaded)) return;
        setSelected(row === null ? null : { row, oid: selectedOid });
      });
    } else if (data.headRow !== null) {
      commands.graphRows(id, data.headRow, 1).then(([row]) => {
        if (!live || !row) return;
        setSelected({ row: row.row, oid: row.oid });
        setScrollTo((s) => ({ row: row.row, n: (s?.n ?? 0) + 1 }));
      });
    }
    return () => {
      live = false;
    };
  }, [graph.data, id, selectedOid, wip]);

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
      if (
        e.key !== "Escape" ||
        (e.target instanceof HTMLInputElement &&
          e.target.type === "text" &&
          e.target.closest(".compare-panel")) ||
        document.querySelector(".modal-backdrop, .context-menu, :popover-open")
      )
        return;
      clearRange();
      if (!file && !workFile) setCompare(null);
      setFile(null);
      setWorkFile(null);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [active, file, workFile, clearRange]);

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
  const filterId = useId();
  const filterButton = useRef<HTMLButtonElement>(null);
  const filterMenu = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    const button = filterButton.current;
    const menu = filterMenu.current;
    if (!active || !button || !menu) return;

    // The native popover is in the top layer. Use viewport coordinates even
    // when WebView2 cannot resolve an implicit CSS anchor for the button.
    const position = () => {
      if (!menu.matches(":popover-open")) return;
      const rect = button.getBoundingClientRect();
      const { width, height } = menu.getBoundingClientRect();
      const left = rect.left + (rect.width - width) / 2;
      const below = rect.bottom + 6;
      const top = below + height <= window.innerHeight - 8 ? below : rect.top - height - 6;
      menu.style.left = `${Math.max(8, Math.min(left, window.innerWidth - width - 8))}px`;
      menu.style.top = `${Math.max(8, top)}px`;
    };
    const observer = new ResizeObserver(position);
    observer.observe(menu);
    observer.observe(button);
    window.addEventListener("resize", position);
    return () => {
      observer.disconnect();
      window.removeEventListener("resize", position);
    };
  }, [active]);
  const filtered = options.soloRefs.length + options.hiddenRefs.length;
  const filterCount = filtered + visibility.filter(([key]) => options[key]).length;
  const currentProfile = profile.data?.profile ?? null;
  const headLabel =
    refs.data?.headOid && `HEAD (${refs.data.headBranch ?? shortOid(refs.data.headOid)})`;

  /** Commands that wait for a running operation to finish. */
  const write = (available: unknown, run: () => void) => ({
    disabled: busy !== null || !available,
    run,
  });
  const toggleView = (key: "hideRemotes" | "hideTags" | "hideStashes") => ({
    run: () => setOptions({ ...options, [key]: !options[key] }),
  });
  const opKind = op.data?.kind;
  const discardable = status.data?.unstaged.filter((f) => !f.submodule) ?? [];
  const repoCommands = {
    "repo.undo": write(undo.data?.undo, () => void step(false)),
    "repo.redo": write(undo.data?.redo, () => void step(true)),
    "repo.refresh": {
      run: () => {
        refresh({ refs: true, worktree: true }, true);
        reloadPulls();
      },
    },
    "repo.fetch": write(hasRemotes, () => void fetchRemote(actions, null)),
    "repo.pull": write(
      headBranch?.upstream && !headBranch.upstream.gone,
      () => void pull(actions, pullMode),
    ),
    "repo.push": write(
      hasRemotes && headBranch,
      () => headBranch && void pushBranch(actions, headBranch),
    ),
    "repo.pushTo": write(
      hasRemotes && headBranch,
      () => headBranch && setDialog({ kind: "push", branch: headBranch.name }),
    ),
    "repo.createPull": write(
      account && headBranch,
      () => headBranch && void createPull(actions, headBranch),
    ),
    "repo.addRemote": write(true, () => setDialog({ kind: "addRemote" })),
    "submodule.add": write(true, () => setDialog({ kind: "addSubmodule" })),
    "submodule.update": write(
      submodules.data?.length,
      () => submodules.data && void updateSubmodules(actions, submodules.data),
    ),
    "lfs.manage": { run: () => setLfsOpen(true) },
    "changes.show": { run: selectWip },
    "changes.stageAll": write(
      status.data?.unstaged.length,
      () => void run("Staging", () => commands.stageFiles(id, [])),
    ),
    "changes.unstageAll": write(
      status.data?.staged.length,
      () => void run("Unstaging", () => commands.unstageFiles(id, [])),
    ),
    "changes.discardAll": write(
      discardable.length,
      () => void run("Discarding", () => commands.discardFiles(id, discardable)),
    ),
    "changes.stash": write(
      changes > 0,
      () =>
        void run("Stashing", () => commands.stashPush(id, { includeUntracked: true }), {
          refs: true,
          success: () => "Stashed changes",
        }),
    ),
    "changes.stashNamed": write(changes > 0, () =>
      setDialog({
        kind: "stash",
        files: null,
        onlyUntracked: changedFiles.every((f) => f.status === "untracked"),
      }),
    ),
    "changes.pop": write(
      refs.data?.stashes.length,
      () => refs.data && void stashAction(refs.data.stashes[0], "pop"),
    ),
    "branch.create": write(
      headLabel,
      () =>
        refs.data?.headOid &&
        headLabel &&
        setDialog({ kind: "createBranch", start: refs.data.headOid, label: headLabel }),
    ),
    "branch.tag": write(
      headLabel,
      () =>
        refs.data?.headOid &&
        headLabel &&
        setDialog({ kind: "createTag", target: refs.data.headOid, label: headLabel }),
    ),
    "branch.worktree": write(
      headLabel,
      () =>
        refs.data?.headOid &&
        headLabel &&
        setDialog({
          kind: "addWorktree",
          branch: null,
          start: refs.data.headOid,
          label: headLabel,
          name: "",
        }),
    ),
    "branch.rename": write(
      headBranch,
      () => headBranch && setDialog({ kind: "renameBranch", name: headBranch.name }),
    ),
    "branch.upstream": write(
      headBranch,
      () =>
        headBranch &&
        setDialog({
          kind: "upstream",
          name: headBranch.name,
          current: headBranch.upstream?.name ?? null,
          remotes: refs.data?.remote.map((r) => r.name) ?? [],
        }),
    ),
    "op.continue": write(
      opKind && opKind !== "bisect" && status.data?.conflicted.length === 0,
      () => void controlOp("continue"),
    ),
    "op.skip": write(
      opKind === "rebase" || opKind === "cherryPick" || opKind === "revert",
      () => void controlOp("skip"),
    ),
    "op.abort": write(opKind, () => void controlOp("abort")),
    "view.fileTree": { run: toggleFileTree },
    "view.terminal": { run: () => setTerminal(terminal === "open" ? "hidden" : "open") },
    "view.remotes": toggleView("hideRemotes"),
    "view.tags": toggleView("hideTags"),
    "view.stashes": toggleView("hideStashes"),
    "view.reset": {
      disabled: filtered === 0,
      run: () => setOptions({ ...options, soloRefs: [], hiddenRefs: [] }),
    },
    "profile.manage": write(true, () => setProfilesOpen(true)),
    "profile.write": write(
      currentProfile,
      () => currentProfile && void writeIdentity(currentProfile),
    ),
  } satisfies CommandMap;

  /** Props of the toolbar button for a command. */
  const tool = (command: keyof typeof repoCommands, title: string) => {
    const { run, disabled }: { run: () => void; disabled?: boolean } = repoCommands[command];
    return {
      disabled,
      "aria-label": COMMANDS[command].label,
      title: shortcuts.hint(title, command),
      onClick: run,
    };
  };

  const listProps = {
    tree: fileLayout === "tree",
    onToggleTree: toggleFileTree,
    run,
    onSettings: props.onSettings,
    sessionId: id,
    root: repo.path,
    onMenu: setMenu,
  };
  const selectedMenu = range.length
    ? rangeMenu(actions, range)
    : selectedCommit.data
      ? commitMenu(actions, selectedCommit.data)
      : [];

  const fileItems = (): PaletteItem[] => {
    if (!status.data) return [];
    const { staged, unstaged, conflicted } = status.data;
    const item = (f: StatusFile, label: string, run: () => void) => ({
      group: `File ${f.path}`,
      label,
      run,
    });
    const open = (f: StatusFile, side: DiffSide) =>
      item(f, `Open ${side} changes`, () => {
        selectWip();
        setWorkFile({ path: f.path, oldPath: f.oldPath, side });
      });
    const stage = (f: StatusFile) => () =>
      void run("Staging", () => commands.stageFiles(id, [f.path]));
    return [
      ...conflicted.flatMap((f) => [open(f, "unstaged"), item(f, "Mark resolved", stage(f))]),
      ...unstaged.flatMap((f) => [
        open(f, "unstaged"),
        item(f, "Stage", stage(f)),
        ...(f.submodule
          ? []
          : [
              item(
                f,
                "Discard",
                () => void run("Discarding", () => commands.discardFiles(id, [f])),
              ),
              item(
                f,
                "Stash",
                () =>
                  void run(
                    "Stashing",
                    () =>
                      commands.stashPush(id, {
                        paths: [f.path],
                        includeUntracked: f.status === "untracked",
                      }),
                    { refs: true },
                  ),
              ),
            ]),
        ...(f.status === "untracked"
          ? [
              item(
                f,
                "Ignore",
                () => void run("Ignoring", () => commands.ignorePath(id, ignorePattern(f.path))),
              ),
            ]
          : []),
      ]),
      ...staged.flatMap((f) => [
        open(f, "staged"),
        item(
          f,
          "Unstage",
          () =>
            void run("Unstaging", () =>
              commands.unstageFiles(id, f.oldPath ? [f.path, f.oldPath] : [f.path]),
            ),
        ),
      ]),
    ];
  };

  useImperativeHandle(ref, () => ({
    commands: () => {
      const selected: CommandMap = {};
      for (const item of wip ? [] : selectedMenu)
        if (item !== "separator" && item.command)
          selected[item.command] = write(!item.disabled, item.onSelect);
      return {
        ...repoCommands,
        ...selected,
        "repo.compare": {
          run: () => {
            actions.compare({ rev: "HEAD", label: refs.data?.headBranch ?? "HEAD" }, null);
            requestAnimationFrame(() => {
              fromInput.current?.focus();
              fromInput.current?.select();
            });
          },
        },
        "repo.search": {
          run: () => {
            searchInput.current?.focus();
            searchInput.current?.select();
          },
        },
        // From elsewhere, show what would be committed first.
        "changes.commit": write(status.data, () =>
          wip && !compare ? draft.current?.commit() : selectWip(),
        ),
        "changes.amend": write(status.data && refs.data?.headOid, () => {
          selectWip();
          draft.current?.toggleAmend();
        }),
      };
    },
    more: () =>
      busy !== null
        ? []
        : [
            ...(profiles.data ?? [])
              .filter((p) => p.id !== currentProfile?.id)
              .map((p) => ({
                group: "Profile",
                label: `Use profile ${p.label}`,
                run: () => void chooseProfile(p.id),
              })),
            ...(currentProfile
              ? [
                  {
                    group: "Profile",
                    label: "Use no profile",
                    run: () => void chooseProfile(null),
                  },
                ]
              : []),
            ...fileItems(),
            ...(refs.data?.stashes ?? []).flatMap((s) =>
              (["apply", "pop", "drop"] as const).map((action) => ({
                group: `Stash ${s.message}`,
                label: { apply: "Apply", pop: "Pop", drop: "Drop" }[action],
                run: () => void stashAction(s, action),
              })),
            ),
            ...refPaletteItems(actions),
          ],
  }));

  return (
    <div className="repo" style={{ display: active ? undefined : "none" }}>
      <header className="toolbar">
        <span className="toolbar-group">
          <button
            {...tool(
              "repo.undo",
              undo.data?.undo ? `Undo: ${undo.data.undo.label}` : "Nothing to undo",
            )}
          >
            <ToolbarIcon name="undo" />
          </button>
          <button
            {...tool(
              "repo.redo",
              undo.data?.redo ? `Redo: ${undo.data.redo.label}` : "Nothing to redo",
            )}
          >
            <ToolbarIcon name="redo" />
          </button>
          <button {...tool("repo.refresh", "Refresh refs, graph and status")}>
            <ToolbarIcon name="refresh" />
          </button>
        </span>
        <span className="toolbar-group">
          <button {...tool("repo.fetch", "Fetch all remotes")}>
            <ToolbarIcon name="fetch" />
            Fetch
          </button>
          <span className="split-button">
            <button
              {...tool(
                "repo.pull",
                headBranch?.upstream
                  ? `Pull ${headBranch.upstream.name} (${PULL_LABELS[pullMode].toLowerCase()})`
                  : "The current branch has no upstream",
              )}
            >
              Pull
            </button>
            <span className="pull-mode">
              <ToolbarIcon name="merge" />
              <select
                aria-label="Pull mode"
                title={`Pull mode: ${PULL_LABELS[pullMode]}`}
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
          </span>
          <button
            {...tool(
              "repo.push",
              headBranch?.upstream && !headBranch.upstream.gone
                ? `Push to ${headBranch.upstream.name}`
                : "Push the current branch",
            )}
          >
            <ToolbarIcon name="up" />
            Push
            {headBranch?.upstream && headBranch.upstream.ahead > 0
              ? ` ${headBranch.upstream.ahead}`
              : ""}
          </button>
        </span>
        <span className="toolbar-group">
          <button {...tool("branch.create", "Create a branch at HEAD")}>
            <ToolbarIcon name="branch" />
            <span className="tool-label">Branch</span>
          </button>
          <span className="split-button">
            <button {...tool("changes.stash", "Stash all changes, including untracked files")}>
              <ToolbarIcon name="stash" />
              <span className="tool-label">Stash</span>
            </button>
            <button {...tool("changes.stashNamed", "Stash with a message…")}>
              <ToolbarIcon name="chevron" />
            </button>
          </span>
          <button {...tool("changes.pop", "Apply and drop the newest stash")}>
            <ToolbarIcon name="pop" />
            <span className="tool-label">Pop</span>
          </button>
        </span>
        <span className="toolbar-group">
          <button
            {...tool("view.terminal", "Show or hide the terminal")}
            aria-pressed={terminal === "open"}
          >
            <ToolbarIcon name="terminal" />
          </button>
          {usesLfs.data && (
            <button {...tool("lfs.manage", "Git LFS patterns, files and locks")}>LFS</button>
          )}
          <button
            ref={filterButton}
            popoverTarget={filterId}
            className={filterCount ? "filtered" : undefined}
            title="Graph visibility"
            aria-label={
              filterCount ? `Graph visibility, ${filterCount} active filters` : "Graph visibility"
            }
          >
            <ToolbarIcon name="filter" />
            {filterCount > 0 && <span>{filterCount}</span>}
          </button>
          {active && (
            <span ref={filterMenu} popover="auto" id={filterId} className="graph-filters">
              <strong>Show in graph</strong>
              {visibility.map(([key, label]) => (
                <label key={key} className="toggle">
                  <input
                    type="checkbox"
                    checked={!options[key]}
                    onChange={(e) => setOptions({ ...options, [key]: !e.currentTarget.checked })}
                  />
                  {label}
                </label>
              ))}
              {filtered > 0 && (
                <span className="ref-filters">
                  <span className="muted">
                    {options.soloRefs.length > 0 && `Solo ${options.soloRefs.length}`}
                    {options.soloRefs.length > 0 && options.hiddenRefs.length > 0 && " · "}
                    {options.hiddenRefs.length > 0 && `Hidden ${options.hiddenRefs.length}`}
                  </span>
                  <button className="link" onClick={repoCommands["view.reset"].run}>
                    Reset refs
                  </button>
                </span>
              )}
            </span>
          )}
        </span>
        <span className="search">
          <ToolbarIcon name="search" />
          <input
            ref={searchInput}
            value={query}
            onChange={(e) => setQuery(e.currentTarget.value)}
            onKeyDown={onSearchKey}
            placeholder="Search commits"
            aria-label="Search commits"
            title={
              shortcuts.hint("Search commits", "repo.search") +
              "\nFilters: author: message: file: change: commit: before: after: @me"
            }
          />
          {search && search.hits.length > 0 && (
            <>
              <span className="muted">
                {search.index + 1}/{search.hits.length}
              </span>
              <button
                onClick={() => stepSearch(-1)}
                title="Previous (Shift+Enter)"
                aria-label="Previous match"
              >
                <ToolbarIcon name="up" />
              </button>
              <button onClick={() => stepSearch(1)} title="Next (Enter)" aria-label="Next match">
                <ToolbarIcon name="down" />
              </button>
            </>
          )}
        </span>
        <button
          className="profile-button"
          aria-haspopup="menu"
          aria-label={`Commit profile: ${profile.data?.profile?.label ?? "No profile"}`}
          disabled={busy !== null}
          title={
            profile.data?.identity
              ? `Commit profile: ${profile.data.profile?.label ?? "Git defaults"}\nCommitting as ${profile.data.identity}`
              : "Commit profile: no name and email set"
          }
          onClick={(e) => {
            const { left, bottom } = e.currentTarget.getBoundingClientRect();
            profileMenu(left, bottom + 4);
          }}
        >
          <ToolbarIcon name="profile" />
          {profile.data?.profile && <span>{profile.data.profile.label}</span>}
          <ToolbarIcon name="chevron" />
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
          worktrees={worktrees.data ?? []}
          onWorktreeMenu={(w, x, y) => setMenu({ x, y, items: worktreeMenu(actions, w) })}
          onOpenWorktree={(w) => onOpen(w.path)}
          onAddWorktree={repoCommands["branch.worktree"].run}
          hosted={hosted.data ?? null}
          pulls={pulls.data}
          pullsError={pulls.error}
          statuses={statuses}
          onOpenStatus={(url) => void openWebPage(actions, url)}
          onPullMenu={(p, x, y) => setMenu({ x, y, items: pullMenu(actions, p) })}
          onPull={(p) =>
            void jumpToOid(
              p.headOid,
              `The newest commit of #${p.number} is not in the graph. Fetch, or check it out to see it.`,
            )
          }
          onCheckoutPull={(p) => void checkoutPull(actions, p)}
          onCreatePull={repoCommands["repo.createPull"].run}
          onAccounts={onAccounts}
          submodules={submodules.data ?? []}
          dirtySubmodules={status.data?.dirtySubmodules ?? []}
          onSubmoduleMenu={(s, x, y) => setMenu({ x, y, items: submoduleMenu(actions, s) })}
          onOpenSubmodule={(s) =>
            s.head ? onOpen(submodulePath(actions, s)) : void updateSubmodules(actions, [s])
          }
          onAddSubmodule={repoCommands["submodule.add"].run}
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
            tick={workTick ?? 0}
            busy={busy !== null}
            run={run}
            onSide={(side) => setWorkFile({ ...workFile, side })}
            onClose={() => setWorkFile(null)}
          />
        )}
        {file && (
          <FileView
            workTick={workTick ?? 0}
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
          {graph.loading && !graph.data && <p className="hint">Loading history…</p>}
          {graph.data && graph.data.totalRows === 0 && changes === 0 && (
            <p className="hint">No commits yet.</p>
          )}
          {graph.data && (graph.data.totalRows > 0 || changes > 0) && (
            <Graph
              sessionId={id}
              summary={graph.data}
              selectedRow={selected?.row ?? null}
              ends={ends}
              range={rangeOids}
              onSelect={(row, mode) => {
                if (
                  mode === "range" &&
                  selected &&
                  !wip &&
                  !row.isStash &&
                  !refs.data?.stashes.some((s) => s.oid === selected.oid) &&
                  row.oid !== selected.oid
                )
                  return setRangeRequest({ from: selected.oid, to: row.oid });
                const modified = mode === "compare";
                if (modified && keepFrom)
                  return actions.compare(keepFrom, { rev: row.oid, label: shortOid(row.oid) });
                if (modified && wip)
                  return actions.compare({ rev: row.oid, label: shortOid(row.oid) }, null);
                if (modified && selected && row.oid !== selected.oid) {
                  const [from, to] =
                    row.row > (selected.row ?? 0) ? [row, selected] : [selected, row];
                  return actions.compare(
                    { rev: from.oid, label: shortOid(from.oid) },
                    { rev: to.oid, label: shortOid(to.oid) },
                  );
                }
                clearRange();
                setCompare(null);
                setWip(false);
                setWorkFile(null);
                setSelected({ row: row.row, oid: row.oid });
              }}
              highlight={highlight}
              scrollTo={scrollTo}
              wip={changes > 0 ? { changes } : null}
              wipSelected={wip}
              onSelectWip={(modified) => {
                if (modified && keepFrom) return actions.compare(keepFrom, null);
                if (modified && selected)
                  return actions.compare(
                    { rev: selected.oid, label: shortOid(selected.oid) },
                    null,
                  );
                selectWip();
              }}
              onRowMenu={(row, x, y) =>
                setMenu({
                  x,
                  y,
                  items: rangeOids.has(row.oid) ? selectedMenu : commitMenu(actions, row),
                })
              }
              onDrop={onDrop}
              statuses={statuses}
              onOpenStatus={(url) => void openWebPage(actions, url)}
              onVisible={setVisibleCommits}
            />
          )}
        </div>
        {terminal !== "closed" && (
          <TerminalPanel
            sessionId={id}
            visible={terminal === "open"}
            onHide={() => setTerminal("hidden")}
            onClose={() => setTerminal("closed")}
          />
        )}
      </main>

      <aside className="details" aria-label="Details">
        {status.data && (
          // Stays mounted while hidden so a commit message draft survives.
          <div className="details-wip" style={{ display: wip && !compare ? undefined : "none" }}>
            <WorkingPanel
              tree={fileLayout === "tree"}
              onToggleTree={toggleFileTree}
              onSettings={props.onSettings}
              ref={draft}
              sessionId={id}
              root={repo.path}
              headOid={refs.data?.headOid ?? null}
              onMenu={setMenu}
              onStashMessage={(files) =>
                setDialog({
                  kind: "stash",
                  files,
                  onlyUntracked: files.every((f) => f.status === "untracked"),
                })
              }
              onOpenHead={(oid, path, mode) => {
                setWorkFile(null);
                setFile({ oid, path, oldPath: null, mode });
              }}
              status={status.data}
              busy={busy !== null}
              run={run}
              onResetSubmodule={resetSubmodule}
              open={workFile}
              onOpen={(next) => {
                setFile(null);
                setWorkFile(next);
              }}
              onCommitted={onEdited}
            />
          </div>
        )}
        {status.error && wip && !compare && <p className="error">{status.error}</p>}
        {compare ? (
          <ComparePanel
            {...listProps}
            compare={compare}
            result={result}
            refs={refs.data}
            fromInput={fromInput}
            onChange={changeCompare}
            openPath={file?.path ?? null}
            onOpenFile={(f, mode) => {
              if (!result.data) return;
              const { base, to } = result.data;
              setFile({
                oid: to ?? base,
                path: f.path,
                oldPath: f.oldPath,
                mode,
                comparison: { base, to },
              });
            }}
          />
        ) : wip ? null : range.length ? (
          <RangePanel
            ctx={actions}
            commits={range}
            busy={busy !== null}
            onClear={clearRange}
            onSelect={(oid) => void jumpToOid(oid)}
          />
        ) : selected ? (
          <CommitPanel
            {...listProps}
            key={selected.oid}
            oid={selected.oid}
            refs={(["local", "remote", "tags"] as const)
              .flatMap((kind) =>
                (refs.data?.[kind] ?? [])
                  .filter((ref) => ref.target === selected.oid)
                  .map((ref) => ({
                    name: ref.name,
                    kind: kind === "tags" ? ("tag" as const) : kind,
                    isHead: ref === headBranch,
                  })),
              )
              .sort((a, b) => Number(b.isHead) - Number(a.isHead))}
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
        busy && (
          <div className="busy" role="status">
            {busy}…
          </div>
        )
      )}
      <Toasts toasts={toasts} onDismiss={dismiss} />
      {menu && <ContextMenu menu={menu} onClose={() => setMenu(null)} />}
      {dialog && <RepoDialog ctx={actions} spec={dialog} onClose={() => setDialog(null)} />}
      {lfsOpen && (
        <LfsDialog
          sessionId={id}
          busy={busy !== null}
          run={run}
          runNetwork={runNetwork}
          onClose={() => setLfsOpen(false)}
        />
      )}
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
