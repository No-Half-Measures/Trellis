import { useState } from "react";
import { dropHandlers, startDrag, type DragItem, type DropTarget } from "../lib/dnd";
import { shortOid } from "../lib/format";
import { listKeys } from "../lib/listKeys";
import {
  folderName,
  pullName,
  remoteName,
  splitRemoteRef,
  type RefSection,
} from "../lib/repoActions";
import type {
  BranchRef,
  CommitStatus,
  GraphOptions,
  HostedRepo,
  PullRequest,
  RefList,
  Remote,
  StashAction,
  StashRef,
  Submodule,
  Worktree,
} from "../lib/types";
import { StatusBadge } from "./StatusBadge";

interface Props {
  refs: RefList;
  remotes: Remote[];
  options: GraphOptions;
  onOptions: (options: GraphOptions) => void;
  /** Select the commit `oid` in the graph. */
  onJump: (oid: string) => void;
  onStash: (stash: StashRef, action: StashAction) => void;
  /** Right-click on a branch or tag, at viewport position (x, y). */
  onRefMenu: (section: RefSection, ref: BranchRef, x: number, y: number) => void;
  /** Double-click: check the ref out. */
  onCheckout: (section: RefSection, ref: BranchRef) => void;
  onRemoteMenu: (remote: Remote, x: number, y: number) => void;
  onAddRemote: () => void;
  worktrees: Worktree[];
  onWorktreeMenu: (worktree: Worktree, x: number, y: number) => void;
  onOpenWorktree: (worktree: Worktree) => void;
  onAddWorktree: () => void;
  hosted: HostedRepo | null;
  /** `undefined` until loaded. */
  pulls: PullRequest[] | undefined;
  pullsError: string | undefined;
  /** CI results by commit. */
  statuses: Map<string, CommitStatus>;
  onOpenStatus: (url: string) => void;
  onPullMenu: (pull: PullRequest, x: number, y: number) => void;
  onPull: (pull: PullRequest) => void;
  onCheckoutPull: (pull: PullRequest) => void;
  onCreatePull: () => void;
  onAccounts: () => void;
  submodules: Submodule[];
  /** Paths of submodules with uncommitted changes. */
  dirtySubmodules: string[];
  onSubmoduleMenu: (submodule: Submodule, x: number, y: number) => void;
  /** Double-click: open the submodule, or clone it. */
  onOpenSubmodule: (submodule: Submodule) => void;
  onAddSubmodule: () => void;
  /** A branch or commit was dropped on a local branch or a remote. */
  onDrop: (item: DragItem, target: DropTarget, x: number, y: number) => void;
  busy: boolean;
}

const SUBMODULE_STATE = {
  uninitialized: "not cloned",
  upToDate: "",
  moved: "moved",
  conflicted: "conflict",
} as const;

interface TreeNode {
  name: string;
  path: string;
  item?: BranchRef;
  children: TreeNode[];
}

/** Groups `a/b/c` style names into folders. */
function buildTree(items: BranchRef[]): TreeNode[] {
  const root: TreeNode = { name: "", path: "", children: [] };
  for (const item of items) {
    const parts = item.name.split("/");
    let node = root;
    parts.forEach((part, i) => {
      const path = parts.slice(0, i + 1).join("/");
      const leaf = i === parts.length - 1;
      let child = leaf ? undefined : node.children.find((c) => c.path === path && !c.item);
      if (!child) {
        child = { name: part, path, children: [], item: leaf ? item : undefined };
        node.children.push(child);
      }
      node = child;
    });
  }
  return root.children;
}

const WORKTREE_FOLDER = "local/worktrees";

function worktreeDetail(w: Worktree) {
  if (w.missing) return "missing";
  if (w.bare) return "bare";
  if (!w.branch) return w.head?.slice(0, 7);
  const folder = folderName(w.path);
  return w.branch.includes(folder) ? "" : folder;
}

export function Sidebar(props: Props) {
  const { refs, remotes, options, onOptions, onJump, onStash, onRefMenu, onCheckout, busy } = props;
  const [filter, setFilter] = useState("");
  const [closed, setClosed] = useState(() => new Set([WORKTREE_FOLDER]));
  const f = filter.toLowerCase();
  const match = (r: BranchRef) => r.name.toLowerCase().includes(f);
  const local: BranchRef[] = [];
  const inWorktrees = new Map<BranchRef, string>();
  for (const r of refs.local.filter(match)) {
    const w = props.worktrees.find((w) => !w.current && w.branch === r.name);
    if (w) inWorktrees.set(r, w.path);
    else local.push(r);
  }
  const worktreesOpen = f !== "" || !closed.has(WORKTREE_FOLDER);

  const toggle = (key: string) =>
    setClosed((s) => {
      const next = new Set(s);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });

  const toggleIn = (list: string[], name: string) =>
    list.includes(name) ? list.filter((n) => n !== name) : [...list, name];

  const renderTree = (
    nodes: TreeNode[],
    section: RefSection,
    depth: number,
    key0: string = section,
  ) =>
    nodes.map((node) => {
      const key = `${key0}:${node.path}`;
      if (!node.item) {
        const open = f !== "" || !closed.has(key);
        return (
          <div key={key}>
            <button
              className="tree-folder"
              tabIndex={-1}
              aria-expanded={open}
              style={{ paddingLeft: 8 + depth * 12 }}
              onClick={() => toggle(key)}
            >
              <span className="chevron" aria-hidden>
                {open ? "▾" : "▸"}
              </span>
              {node.name}
            </button>
            {open && renderTree(node.children, section, depth + 1, key0)}
          </div>
        );
      }
      const r = node.item;
      const hidden = options.hiddenRefs.includes(r.fullName);
      const solo = options.soloRefs.includes(r.fullName);
      const head = section === "local" && r.name === refs.headBranch;
      const worktreePath = inWorktrees.get(r);
      const drag =
        section === "tag"
          ? {}
          : {
              draggable: true,
              onDragStart: (e: React.DragEvent) =>
                startDrag(e, {
                  kind: "branch",
                  name: section === "remote" ? remoteName(r.fullName) : r.name,
                  fullName: r.fullName,
                  remote: section === "remote",
                }),
            };
      const drop =
        section === "local"
          ? dropHandlers((item, x, y) => props.onDrop(item, { kind: "branch", name: r.name }, x, y))
          : {};
      return (
        <div
          key={key}
          {...drag}
          {...drop}
          className={`tree-item${hidden ? " hidden-ref" : ""}${solo ? " solo-ref" : ""}${head ? " head" : ""}`}
          style={{ paddingLeft: 20 + depth * 12 }}
          onClick={() => onJump(r.target)}
          onDoubleClick={() => !head && !busy && onCheckout(section, r)}
          onContextMenu={(e) => {
            e.preventDefault();
            onRefMenu(section, r, e.clientX, e.clientY);
          }}
          title={[
            r.fullName,
            r.upstream && `Tracking ${r.upstream.name}${r.upstream.gone ? " (gone)" : ""}`,
            worktreePath && `Checked out in ${worktreePath}`,
          ]
            .filter(Boolean)
            .join("\n")}
        >
          <RowName>
            {head && (
              <span className="head-mark" role="img" aria-label="Checked out:">
                ✓{" "}
              </span>
            )}
            {node.name}
          </RowName>
          {r.upstream && <Tracking upstream={r.upstream} />}
          <span className="tree-actions">
            <button
              title={hidden ? "Show in graph" : "Hide from graph"}
              aria-label={`Hide ${r.name} from graph`}
              aria-pressed={hidden}
              onClick={(e) => {
                e.stopPropagation();
                onOptions({ ...options, hiddenRefs: toggleIn(options.hiddenRefs, r.fullName) });
              }}
            >
              {hidden ? "◌" : "◉"}
            </button>
            <button
              title={solo ? "Stop soloing" : "Solo: show only soloed refs"}
              aria-label={`Solo ${r.name}`}
              aria-pressed={solo}
              onClick={(e) => {
                e.stopPropagation();
                onOptions({ ...options, soloRefs: toggleIn(options.soloRefs, r.fullName) });
              }}
            >
              S
            </button>
          </span>
        </div>
      );
    });

  const remotesByName = new Map<string, BranchRef[]>(remotes.map((r) => [r.name, []]));
  for (const r of refs.remote.filter(match)) {
    const [remote, name] = splitRemoteRef(remotes, r.name) ?? r.name.split(/\/(.*)/);
    remotesByName.set(remote, [...(remotesByName.get(remote) ?? []), { ...r, name }]);
  }
  const stashes = refs.stashes.filter((s) => s.message.toLowerCase().includes(f));

  const section = (
    key: string,
    title: string,
    count: number,
    body: React.ReactNode,
    extra?: React.ReactNode,
  ) => {
    const open = !closed.has(key);
    return (
      <section className="side-section">
        <div className="side-title-row">
          <button className="side-title" aria-expanded={open} onClick={() => toggle(key)}>
            <span className="chevron" aria-hidden>
              {open ? "▾" : "▸"}
            </span>
            {title}
            <span className="count">{count}</span>
          </button>
          {extra}
        </div>
        {open && body}
      </section>
    );
  };

  const pullSection = (hosted: HostedRepo) => {
    const pulls = props.pulls ?? [];
    const name = pullName(hosted);
    return section(
      "pulls",
      hosted.provider === "gitLab" ? "Merge requests" : "Pull requests",
      pulls.length,
      <>
        {!hosted.account && (
          <p className="side-note muted">
            <button className="link" onClick={props.onAccounts}>
              Sign in to {hosted.host}
            </button>{" "}
            to see {name}s.
          </p>
        )}
        {props.pullsError && <p className="side-note error-text">{props.pullsError}</p>}
        {pulls
          .filter((p) => `#${p.number} ${p.title} ${p.author}`.toLowerCase().includes(f))
          .map((p) => (
            <div
              key={p.number}
              className="tree-item"
              style={{ paddingLeft: 20 }}
              onClick={() => props.onPull(p)}
              onDoubleClick={() => !busy && props.onCheckoutPull(p)}
              onContextMenu={(e) => {
                e.preventDefault();
                props.onPullMenu(p, e.clientX, e.clientY);
              }}
              title={[
                `#${p.number} ${p.title}`,
                `${p.author}: ${p.sourceBranch} → ${p.targetBranch}`,
                p.fromFork && "From a fork",
              ]
                .filter(Boolean)
                .join("\n")}
            >
              <RowName>
                <span className="muted">#{p.number}</span> {p.title}
              </RowName>
              {p.draft && <span className="tracking muted">draft</span>}
              <StatusBadge status={props.statuses.get(p.headOid)} onOpen={props.onOpenStatus} />
            </div>
          ))}
      </>,
      hosted.account && (
        <button
          className="side-add"
          title={`Create ${name} from the current branch`}
          aria-label={`Create ${name}`}
          disabled={busy || !refs.headBranch}
          onClick={props.onCreatePull}
        >
          +
        </button>
      ),
    );
  };

  return (
    <aside className="sidebar" aria-label="Branches and more">
      <input
        className="side-filter"
        placeholder="Filter refs"
        aria-label="Filter refs"
        value={filter}
        onChange={(e) => setFilter(e.currentTarget.value)}
      />
      <div className="side-scroll" onKeyDown={listKeys(".side-title, .tree-folder, .tree-name")}>
        {section(
          "local",
          "Local",
          refs.local.length,
          <>
            {renderTree(buildTree(local), "local", 0)}
            {inWorktrees.size > 0 && (
              <div>
                <button
                  className="tree-folder"
                  tabIndex={-1}
                  aria-expanded={worktreesOpen}
                  style={{ paddingLeft: 8 }}
                  onClick={() => toggle(WORKTREE_FOLDER)}
                >
                  <span className="chevron" aria-hidden>
                    {worktreesOpen ? "▾" : "▸"}
                  </span>
                  In worktrees
                  <span className="count muted" style={{ marginLeft: "auto" }}>
                    {inWorktrees.size}
                  </span>
                </button>
                {worktreesOpen &&
                  renderTree(buildTree([...inWorktrees.keys()]), "local", 1, WORKTREE_FOLDER)}
              </div>
            )}
          </>,
        )}
        {section(
          "remote",
          "Remote",
          refs.remote.length,
          [...remotesByName].map(([name, items]) => {
            const remote = remotes.find((r) => r.name === name);
            return (
              <div key={name}>
                <button
                  className="tree-folder static"
                  tabIndex={-1}
                  aria-haspopup="menu"
                  title={remote?.fetchUrl ?? undefined}
                  {...dropHandlers((item, x, y) =>
                    props.onDrop(item, { kind: "remote", name }, x, y),
                  )}
                  onContextMenu={(e) => {
                    e.preventDefault();
                    if (remote) props.onRemoteMenu(remote, e.clientX, e.clientY);
                  }}
                >
                  ☁ {name}
                </button>
                {renderTree(buildTree(items), "remote", 1, `remote/${name}`)}
              </div>
            );
          }),
          <button
            className="side-add"
            title="Add remote"
            aria-label="Add remote"
            disabled={busy}
            onClick={props.onAddRemote}
          >
            +
          </button>,
        )}
        {props.hosted && pullSection(props.hosted)}
        {section(
          "tags",
          "Tags",
          refs.tags.length,
          renderTree(buildTree(refs.tags.filter(match)), "tag", 0),
        )}
        {section(
          "stashes",
          "Stashes",
          refs.stashes.length,
          stashes.map((s) => (
            <div
              key={s.oid}
              className="tree-item"
              style={{ paddingLeft: 20 }}
              onClick={() => onJump(s.oid)}
              title={s.message}
            >
              <RowName>{s.message}</RowName>
              <span className="tree-actions" onClick={(e) => e.stopPropagation()}>
                {(["apply", "pop", "drop"] as const).map((action) => (
                  <button
                    key={action}
                    disabled={busy}
                    title={`${action[0].toUpperCase()}${action.slice(1)} stash@{${s.index}}`}
                    onClick={() => onStash(s, action)}
                  >
                    {action === "apply" ? "Apply" : action === "pop" ? "Pop" : "Drop"}
                  </button>
                ))}
              </span>
            </div>
          )),
        )}
        {section(
          "submodules",
          "Submodules",
          props.submodules.length,
          props.submodules
            .filter((s) => s.path.toLowerCase().includes(f))
            .map((s) => {
              const dirty = props.dirtySubmodules.includes(s.path);
              return (
                <div
                  key={s.path}
                  className="tree-item"
                  style={{ paddingLeft: 20 }}
                  onDoubleClick={() => !busy && props.onOpenSubmodule(s)}
                  onContextMenu={(e) => {
                    e.preventDefault();
                    props.onSubmoduleMenu(s, e.clientX, e.clientY);
                  }}
                  title={[
                    s.path,
                    s.url,
                    `Recorded commit ${shortOid(s.recorded)}`,
                    s.state === "moved" && s.head && `Checked out ${shortOid(s.head)}`,
                    dirty && "Has uncommitted changes",
                  ]
                    .filter(Boolean)
                    .join("\n")}
                >
                  <RowName>{s.path}</RowName>
                  <span className="tracking muted">
                    {[SUBMODULE_STATE[s.state], dirty && "changes"].filter(Boolean).join(", ") ||
                      shortOid(s.recorded)}
                  </span>
                </div>
              );
            }),
          <button
            className="side-add"
            title="Add submodule"
            aria-label="Add submodule"
            disabled={busy}
            onClick={props.onAddSubmodule}
          >
            +
          </button>,
        )}
        {section(
          "worktrees",
          "Worktrees",
          props.worktrees.length,
          props.worktrees
            .filter((w) => `${folderName(w.path)} ${w.branch ?? ""}`.toLowerCase().includes(f))
            .map((w) => (
              <div
                key={w.path}
                className={`tree-item${w.current ? " head" : ""}`}
                style={{ paddingLeft: 20 }}
                onClick={() => w.head && onJump(w.head)}
                onDoubleClick={() => !w.current && !w.missing && props.onOpenWorktree(w)}
                onContextMenu={(e) => {
                  e.preventDefault();
                  props.onWorktreeMenu(w, e.clientX, e.clientY);
                }}
                title={[
                  w.path,
                  w.missing && "Its folder is missing",
                  w.locked !== null && `Locked${w.locked && `: ${w.locked}`}`,
                ]
                  .filter(Boolean)
                  .join("\n")}
              >
                <RowName>
                  {w.current && (
                    <span className="head-mark" role="img" aria-label="This worktree:">
                      ✓{" "}
                    </span>
                  )}
                  {w.branch ?? folderName(w.path)}
                </RowName>
                <span className="tracking muted">
                  {worktreeDetail(w)}
                  {w.locked !== null && " 🔒"}
                </span>
              </div>
            )),
          <button
            className="side-add"
            title="Create worktree"
            aria-label="Create worktree"
            disabled={busy || !refs.headOid}
            onClick={props.onAddWorktree}
          >
            +
          </button>,
        )}
      </div>
    </aside>
  );
}

/**
 * A row's name, as a button so that the keyboard reaches the row. Clicks go on
 * to the row. The arrow keys move here, so it is not a tab stop.
 */
function RowName({ children }: { children: React.ReactNode }) {
  return (
    <button className="row-button tree-name" tabIndex={-1}>
      {children}
    </button>
  );
}

function Tracking({ upstream }: { upstream: NonNullable<BranchRef["upstream"]> }) {
  if (upstream.gone) return <span className="tracking muted">gone</span>;
  if (upstream.ahead === 0 && upstream.behind === 0) return null;
  return (
    <span
      className="tracking"
      title={`${upstream.ahead} ahead, ${upstream.behind} behind ${upstream.name}`}
    >
      {upstream.ahead > 0 && `↑${upstream.ahead}`}
      {upstream.behind > 0 && `↓${upstream.behind}`}
    </span>
  );
}
