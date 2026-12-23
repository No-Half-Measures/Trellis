import { confirm } from "@tauri-apps/plugin-dialog";
import { commands, type CheckoutTarget } from "../bindings";
import type { MenuItem } from "../components/ContextMenu";
import type { DialogSpec } from "../components/RepoDialog";
import type { DragItem, DropTarget } from "./dnd";
import { errorMessage, loadPref, shortOid } from "./format";
import { editItems } from "./historyEdits";
import { isPushRejected } from "./network";
import type { PaletteItem } from "./shortcuts";
import type {
  BranchRef,
  FileChange,
  GraphRow,
  HostedRepo,
  OpOutcome,
  PullMode,
  PullRequest,
  PushOptions,
  RefList,
  Remote,
  Run,
  RunNetwork,
  StatusFile,
  Submodule,
  Worktree,
} from "./types";

export type CompareSide = { rev: string; label: string };
export type RefSection = "local" | "remote" | "tag";

/** What menu actions need from the repository view. */
export interface ActionContext {
  hasStaged: boolean;
  onEdited: (oid: string | null) => void;
  compare: (from: CompareSide, to: CompareSide | null) => void;
  sessionId: number;
  refs: RefList | undefined;
  run: Run;
  runNetwork: RunNetwork;
  remotes: Remote[];
  worktrees: Worktree[];
  submodules: Submodule[];
  hosted: HostedRepo | null;
  pulls: PullRequest[];
  reloadPulls: () => void;
  /** The folder submodule paths are relative to. */
  root: string;
  /** Opens a repository folder in its own tab. */
  openPath: (path: string) => void;
  openDialog: (spec: DialogSpec) => void;
  onOutcome: (what: string, outcome: OpOutcome) => void;
}

/** `origin/feature` from `refs/remotes/origin/feature`. */
export const remoteName = (fullName: string) => fullName.replace(/^refs\/remotes\//, "");

/** Splits `origin/feature/x` into `["origin", "feature/x"]` using the known remote names. */
export function splitRemoteRef(remotes: Remote[], name: string): [string, string] | null {
  const remote = remotes
    .filter((r) => name.startsWith(`${r.name}/`))
    .sort((a, b) => b.name.length - a.name.length)[0];
  return remote ? [remote.name, name.slice(remote.name.length + 1)] : null;
}

export function fetchRemote(ctx: ActionContext, remote: string | null) {
  return ctx.runNetwork(
    remote ? `Fetching ${remote}` : "Fetching",
    (op, progress) => commands.fetch(ctx.sessionId, op, remote, false, progress),
    { refs: true, success: () => (remote ? `Fetched ${remote}` : "Fetched all remotes") },
  );
}

export const PULL_MODES: readonly PullMode[] = ["fastForwardOnly", "merge", "rebase"];
export const PULL_MODE_KEY = "trellis.pullMode";
export const pullModePref = () => loadPref(PULL_MODE_KEY, "fastForwardOnly", PULL_MODES);

export async function pull(ctx: ActionContext, mode: PullMode = pullModePref()) {
  const outcome = await ctx.runNetwork(
    "Pulling",
    (op, progress) =>
      commands.pull(ctx.sessionId, op, mode, progress).catch((err) => {
        const e = err as { stderr?: string | null; message?: string };
        if (!e?.stderr?.includes("Not possible to fast-forward")) throw err;
        throw {
          ...e,
          stderr: null,
          message:
            "The branch and its upstream have diverged, so a fast-forward is not possible. " +
            "Choose Merge or Rebase in the Pull menu and pull again.",
        };
      }),
    { refs: true },
  );
  if (outcome) ctx.onOutcome("Pull", outcome);
}

/** Pushes a branch, offering a force push (with lease) if the remote rejects it. */
export function push(ctx: ActionContext, options: PushOptions) {
  const target = `${options.remote}/${options.remoteBranch || options.branch}`;
  return ctx.runNetwork(
    `Pushing ${options.branch}`,
    async (op, progress) => {
      try {
        return await commands.push(ctx.sessionId, op, options, progress);
      } catch (err) {
        const stderr = (err as { stderr?: string | null })?.stderr ?? "";
        if (options.force || !isPushRejected(stderr)) throw err;
        const force = await confirm(
          `${target} has commits that ${options.branch} does not. Overwrite them? ` +
            "The push only goes through if the remote has not changed since the last fetch.",
          { title: "Push rejected", kind: "warning", okLabel: "Force push" },
        );
        if (!force) return null;
        return await commands.push(ctx.sessionId, op, { ...options, force: true }, progress);
      }
    },
    { refs: true, success: (out) => (out === null ? "" : `Pushed to ${target}`) },
  );
}

/** Pushes to the branch's upstream, or asks where to push it. */
export function pushBranch(ctx: ActionContext, branch: BranchRef) {
  const upstream = branch.upstream && !branch.upstream.gone ? branch.upstream.name : null;
  const split = upstream ? splitRemoteRef(ctx.remotes, upstream) : null;
  if (split)
    return push(ctx, {
      remote: split[0],
      branch: branch.name,
      remoteBranch: split[1],
      setUpstream: false,
      force: false,
    });
  ctx.openDialog({ kind: "push", branch: branch.name });
}

async function pushRef(ctx: ActionContext, remote: string, fullName: string, remove: boolean) {
  const name = fullName.replace(/^refs\/(heads|tags)\//, "");
  if (
    remove &&
    !(await confirm(`Delete ${name} from ${remote}? Other people may be using it.`, {
      title: "Delete on remote",
      kind: "warning",
      okLabel: "Delete",
    }))
  )
    return;
  await ctx.runNetwork(
    remove ? `Deleting ${name} from ${remote}` : `Pushing ${name}`,
    (op, progress) => commands.pushRef(ctx.sessionId, op, remote, fullName, remove, progress),
    {
      refs: true,
      success: () => (remove ? `Deleted ${name} from ${remote}` : `Pushed ${name} to ${remote}`),
    },
  );
}

/** `name` of `C:/src/name`. */
export const folderName = (path: string) =>
  path
    .replace(/[/\\]+$/, "")
    .split(/[/\\]/)
    .pop() ?? path;

/** The other worktree that has local branch `name` checked out; git allows only one. */
const worktreeOf = (ctx: ActionContext, name: string) =>
  ctx.worktrees.find((w) => !w.current && w.branch === name);

async function removeWorktree(ctx: ActionContext, worktree: Worktree) {
  const ok = await confirm(
    `Delete the folder ${worktree.path}, including ignored files such as build output? ` +
      (worktree.branch ? `The branch ${worktree.branch} is kept. ` : "") +
      "This cannot be undone.",
    { title: "Remove worktree", kind: "warning", okLabel: "Remove" },
  );
  if (!ok) return;
  await ctx.run(
    "Removing worktree",
    async () => {
      try {
        await commands.removeWorktree(ctx.sessionId, worktree.path, false);
      } catch (err) {
        if (!errorMessage(err).includes("use --force")) throw err;
        const force = await confirm(
          `${worktree.path} has uncommitted changes or untracked files. Delete them too?`,
          { title: "Remove worktree", kind: "warning", okLabel: "Delete anyway" },
        );
        if (!force) return false;
        await commands.removeWorktree(ctx.sessionId, worktree.path, true);
      }
      return true;
    },
    { refs: true, success: (done) => (done ? `Removed ${folderName(worktree.path)}` : "") },
  );
}

/** Menu for a worktree in the sidebar. */
export function worktreeMenu(ctx: ActionContext, worktree: Worktree): MenuItem[] {
  const { path, locked, missing } = worktree;
  const linked = !worktree.main && !worktree.bare;
  return [
    ...(worktree.current || worktree.bare
      ? []
      : [{ label: "Open in a tab", disabled: missing, onSelect: () => ctx.openPath(path) }]),
    { label: "Copy path", onSelect: () => void navigator.clipboard?.writeText(path) },
    ...(linked
      ? ([
          "separator",
          {
            label: locked === null ? "Lock" : "Unlock",
            onSelect: () =>
              void ctx.run(
                locked === null ? "Locking" : "Unlocking",
                () => commands.lockWorktree(ctx.sessionId, path, locked === null),
                { refs: true },
              ),
          },
          missing
            ? {
                label: "Forget worktrees with missing folders",
                disabled: locked !== null,
                onSelect: () =>
                  void ctx.run("Pruning", () => commands.pruneWorktrees(ctx.sessionId), {
                    refs: true,
                  }),
              }
            : {
                label: "Remove…",
                danger: true,
                disabled: worktree.current || locked !== null,
                onSelect: () => void removeWorktree(ctx, worktree),
              },
        ] as MenuItem[])
      : []),
  ];
}

export const submodulePath = (ctx: ActionContext, submodule: Submodule) =>
  `${ctx.root}/${submodule.path}`;

/** Checks out the recorded commits, cloning first where needed. */
export async function updateSubmodules(ctx: ActionContext, submodules: Submodule[]) {
  const moved = submodules.filter((s) => s.state === "moved");
  if (moved.length > 0) {
    const ok = await confirm(
      `${moved.map((s) => s.path).join(", ")} will switch to the recorded commit. Commits made there that are not on a branch become hard to find.`,
      { title: "Update submodules", kind: "warning", okLabel: "Update" },
    );
    if (!ok) return;
  }
  await ctx.runNetwork(
    "Updating submodules",
    (op, progress) =>
      commands.updateSubmodules(
        ctx.sessionId,
        op,
        submodules.map((s) => s.path),
        false,
        progress,
      ),
    {
      success: () =>
        submodules.length === 1
          ? `Updated ${submodules[0].path}`
          : `Updated ${submodules.length} submodules`,
    },
  );
}

/** Menu for a submodule in the sidebar. */
export function submoduleMenu(ctx: ActionContext, submodule: Submodule): MenuItem[] {
  const { path, state, url } = submodule;
  const cloned = submodule.head !== null;
  return [
    {
      label: "Open in a tab",
      disabled: !cloned,
      onSelect: () => ctx.openPath(submodulePath(ctx, submodule)),
    },
    "separator",
    {
      label: cloned ? "Check out the recorded commit" : "Clone",
      disabled: state === "upToDate" || state === "conflicted",
      onSelect: () => void updateSubmodules(ctx, [submodule]),
    },
    {
      label: "Update to the latest remote commit",
      disabled: state === "conflicted",
      onSelect: () =>
        void ctx.runNetwork(
          `Updating ${path}`,
          (op, progress) => commands.updateSubmodules(ctx.sessionId, op, [path], true, progress),
          { success: () => `Updated ${path}. Stage and commit it to record the new commit.` },
        ),
    },
    {
      label: "Use the URL from .gitmodules",
      disabled: !cloned,
      onSelect: () =>
        void ctx.run("Syncing URL", () => commands.syncSubmodule(ctx.sessionId, path), {
          success: () => `${path} now fetches from the URL in .gitmodules`,
        }),
    },
    "separator",
    {
      label: "Copy URL",
      disabled: !url,
      onSelect: () => void navigator.clipboard?.writeText(url ?? ""),
    },
    {
      label: "Remove…",
      danger: true,
      disabled: state === "conflicted",
      onSelect: async () => {
        const ok = await confirm(
          `Delete the folder ${path} and stage its removal? Submodules with local changes are not removed.`,
          { title: "Remove submodule", kind: "warning", okLabel: "Remove" },
        );
        if (ok)
          await ctx.run("Removing submodule", () => commands.removeSubmodule(ctx.sessionId, path), {
            success: () => `Removed ${path}. Commit to record it.`,
          });
      },
    },
  ];
}

/** What the provider calls a pull request. */
export const pullName = (hosted: HostedRepo) =>
  hosted.provider === "gitLab" ? "merge request" : "pull request";

export const openWebPage = (ctx: ActionContext, url: string) =>
  ctx.run("Opening browser", () => commands.openWebPage(url));

export async function checkoutPull(ctx: ActionContext, pull: PullRequest) {
  const { hosted } = ctx;
  if (!hosted) return;
  await ctx.runNetwork(
    `Checking out #${pull.number}`,
    (op, progress) =>
      commands.checkoutPullRequest(
        ctx.sessionId,
        op,
        hosted.remote,
        hosted.provider,
        pull.number,
        pull.fromFork ? null : pull.sourceBranch,
        progress,
      ),
    { refs: true, success: (branch) => `Checked out ${branch}` },
  );
}

/** Menu for a pull request in the sidebar. */
export function pullMenu(ctx: ActionContext, pull: PullRequest): MenuItem[] {
  return [
    { label: "Check out", onSelect: () => void checkoutPull(ctx, pull) },
    { label: "Open in browser", onSelect: () => void openWebPage(ctx, pull.url) },
    { label: "Copy link", onSelect: () => void navigator.clipboard?.writeText(pull.url) },
  ];
}

/** Asks for the details of a pull request from local branch `branch`. */
export async function createPull(ctx: ActionContext, branch: BranchRef) {
  const { hosted } = ctx;
  if (!hosted?.account) return;
  const found = await ctx.run(`Preparing ${pullName(hosted)}`, () =>
    Promise.all([
      commands.defaultBranch(ctx.sessionId),
      commands.commitDetails(ctx.sessionId, branch.target),
    ]),
  );
  if (!found) return;
  const [target, { summary, body }] = found;
  ctx.openDialog({ kind: "createPull", branch, hosted, target, title: summary, body });
}

/** Where the source branch of a pull request is or has to be pushed. */
export function pullSource(ctx: ActionContext, branch: BranchRef) {
  const { upstream } = branch;
  const split = upstream && !upstream.gone ? splitRemoteRef(ctx.remotes, upstream.name) : null;
  // A branch started from origin/main or origin/develop tracks it, but must
  // never be pushed there. So only an upstream of the same name counts.
  const pushed = split?.[1] === branch.name;
  return {
    remote: pushed
      ? split[0]
      : (ctx.remotes.find((r) => r.name === "origin")?.name ?? ctx.hosted?.remote ?? ""),
    branch: branch.name,
    setUpstream: !pushed,
    needsPush: !pushed || (upstream?.ahead ?? 0) > 0,
  };
}

/** Menu for a remote in the sidebar. */
export function remoteMenu(ctx: ActionContext, remote: Remote): MenuItem[] {
  return [
    { label: `Fetch ${remote.name}`, onSelect: () => void fetchRemote(ctx, remote.name) },
    "separator",
    { label: "Edit URL…", onSelect: () => ctx.openDialog({ kind: "editRemote", remote }) },
    {
      label: "Rename…",
      onSelect: () => ctx.openDialog({ kind: "renameRemote", name: remote.name }),
    },
    {
      label: "Remove…",
      danger: true,
      onSelect: async () => {
        const ok = await confirm(
          `Remove remote ${remote.name}? Its remote-tracking branches are deleted too.`,
          { title: "Remove remote", kind: "warning", okLabel: "Remove" },
        );
        if (ok)
          await ctx.run(
            "Removing remote",
            () => commands.removeRemote(ctx.sessionId, remote.name),
            {
              refs: true,
            },
          );
      },
    },
  ];
}

export function checkout(ctx: ActionContext, target: CheckoutTarget, label: string) {
  const elsewhere = target.kind === "local" ? worktreeOf(ctx, target.name) : undefined;
  if (elsewhere && !elsewhere.missing) {
    ctx.openPath(elsewhere.path);
    return Promise.resolve(undefined);
  }
  return ctx.run("Checking out", () => commands.checkout(ctx.sessionId, target), {
    refs: true,
    success: () => `Checked out ${label}`,
  });
}

/** Deletes a local branch, asking again before deleting unmerged work. */
export async function deleteBranch(ctx: ActionContext, name: string) {
  await ctx.run(
    "Deleting branch",
    async () => {
      try {
        await commands.deleteBranch(ctx.sessionId, name, false);
      } catch (err) {
        if (!errorMessage(err).includes("not fully merged")) throw err;
        const force = await confirm(
          `${name} is not fully merged. Commits only on this branch will no longer be reachable from a branch. Delete it anyway? Undo brings it back.`,
          { title: "Delete unmerged branch", kind: "warning", okLabel: "Delete anyway" },
        );
        if (force) await commands.deleteBranch(ctx.sessionId, name, true);
      }
      return null;
    },
    { refs: true },
  );
}

function deleteTag(ctx: ActionContext, name: string) {
  return ctx.run("Deleting tag", () => commands.deleteTag(ctx.sessionId, name), { refs: true });
}

async function pick(ctx: ActionContext, oid: string, revert: boolean) {
  const what = revert ? "Revert" : "Cherry-pick";
  const outcome = await ctx.run(
    revert ? "Reverting" : "Cherry-picking",
    () => commands.pick(ctx.sessionId, oid, revert),
    { refs: true },
  );
  if (outcome) ctx.onOutcome(what, outcome);
}

function mergeItem(ctx: ActionContext, fullName: string, label: string): MenuItem | null {
  const head = ctx.refs?.headBranch;
  if (!head) return null;
  return {
    label: `Merge ${label} into ${head}…`,
    onSelect: () => ctx.openDialog({ kind: "merge", rev: fullName, label, into: head }),
  };
}

/** Plain and interactive rebases of HEAD onto `onto` (a full ref name or an oid). */
function rebaseItems(
  ctx: ActionContext,
  onto: string,
  label: string,
): Exclude<MenuItem, "separator">[] {
  const head = ctx.refs?.headBranch;
  if (!head) return [];
  const open = (interactive: boolean) =>
    ctx.openDialog({ kind: "rebase", onto, label, head, interactive });
  return [
    { label: `Rebase ${head} onto ${label}…`, onSelect: () => open(false) },
    { label: `Interactively rebase ${head} onto ${label}…`, onSelect: () => open(true) },
  ];
}

const copy = (text: string): MenuItem => ({
  command: "commit.copy",
  label: "Copy commit SHA",
  onSelect: () => void navigator.clipboard?.writeText(text),
});

export function openFileItems(
  { sessionId, run, onSettings }: { sessionId: number; run: Run; onSettings: () => void },
  file: StatusFile | FileChange,
): MenuItem[] {
  const deleted = file.status === "deleted";
  const working = "submodule" in file;
  return [
    {
      label: working ? "Open in editor" : "Open current version in editor",
      disabled: deleted || (working && file.submodule),
      onSelect: async () => {
        const opened = await run("Opening editor", () =>
          commands.openInEditor(sessionId, file.path),
        );
        if (opened === false) onSettings();
      },
    },
    {
      label: "Show in Explorer",
      disabled: deleted,
      onSelect: () =>
        void run("Showing in Explorer", () => commands.showInExplorer(sessionId, file.path)),
    },
  ];
}

export function copyPathItems(root: string, paths: string[]): MenuItem[] {
  const base = root.replace(/[\\/]$/, "");
  return [
    { label: "Copy path", onSelect: () => void navigator.clipboard?.writeText(paths.join("\n")) },
    {
      label: "Copy full path",
      onSelect: () => {
        const full = paths.map((path) => `${base}/${path}`.replace(/\//g, "\\"));
        void navigator.clipboard?.writeText(full.join("\n"));
      },
    },
  ];
}

/** Menu for a commit row in the graph. */
export function commitMenu(ctx: ActionContext, row: GraphRow): MenuItem[] {
  if (row.isStash) return [copy(row.oid)];
  const head = ctx.refs?.headBranch ?? null;
  const isHead = row.oid === ctx.refs?.headOid;
  const commit = { rev: row.oid, label: shortOid(row.oid) };
  const label = `${shortOid(row.oid)} ${row.summary}`;
  const branches = row.refs.filter((r) => r.kind === "local" || r.kind === "remote");

  const items: (MenuItem | null)[] = [
    ...branches
      .filter((r) => r.kind === "remote" || r.name !== head)
      .map((r) => ({
        label: `Check out ${r.name}`,
        onSelect: () =>
          void checkout(
            ctx,
            r.kind === "remote"
              ? { kind: "remote", name: remoteName(r.fullName) }
              : { kind: "local", name: r.name },
            r.name,
          ),
      })),
    {
      command: "commit.checkout",
      label: "Check out this commit (detached)",
      onSelect: () => void checkout(ctx, { kind: "detached", oid: row.oid }, shortOid(row.oid)),
    },
    "separator",
    {
      command: "commit.branch",
      label: "Create branch here…",
      onSelect: () => ctx.openDialog({ kind: "createBranch", start: row.oid, label }),
    },
    {
      command: "commit.tag",
      label: "Create tag here…",
      onSelect: () => ctx.openDialog({ kind: "createTag", target: row.oid, label }),
    },
    {
      command: "commit.worktree",
      label: "Create worktree here…",
      onSelect: () =>
        ctx.openDialog({ kind: "addWorktree", branch: null, start: row.oid, label, name: "" }),
    },
    "separator",
    ...branches
      .filter((r) => r.kind === "remote" || r.name !== head)
      .map((r) => mergeItem(ctx, r.fullName, r.name)),
    ...(isHead ? [] : rebaseItems(ctx, row.oid, shortOid(row.oid))).map((item, i) => ({
      ...item,
      command: (["commit.rebase", "commit.rebaseInteractive"] as const)[i],
    })),
    {
      command: "commit.cherryPick",
      label: head ? `Cherry-pick into ${head}` : "Cherry-pick",
      disabled: isHead,
      onSelect: () => void pick(ctx, row.oid, false),
    },
    {
      command: "commit.revert",
      label: "Revert this commit",
      onSelect: () => void pick(ctx, row.oid, true),
    },
    {
      command: "commit.reset",
      label: `Reset ${head ?? "HEAD"} to this commit…`,
      disabled: isHead,
      onSelect: () => ctx.openDialog({ kind: "reset", oid: row.oid, label, branch: head }),
    },
    "separator",
    ...editItems(ctx, row),
    "separator",
    {
      command: "commit.compareWorktree",
      label: "Compare with working tree",
      onSelect: () => ctx.compare(commit, null),
    },
    isHead
      ? null
      : {
          command: "commit.compareHead",
          label: "Compare with " + (head ?? "HEAD"),
          onSelect: () => ctx.compare(commit, { rev: "HEAD", label: head ?? "HEAD" }),
        },
    "separator",
    copy(row.oid),
  ];
  return items.filter((i): i is MenuItem => i !== null);
}

export function compareSide(ref: BranchRef): CompareSide {
  return {
    rev: ref.fullName,
    label: ref.fullName.startsWith("refs/remotes/") ? remoteName(ref.fullName) : ref.name,
  };
}

/** Menu for a branch or tag in the sidebar. */
export function refMenu(ctx: ActionContext, section: RefSection, ref: BranchRef): MenuItem[] {
  const head = ctx.refs?.headBranch ?? null;
  const at = { start: ref.target, label: ref.name };
  const side = compareSide(ref);
  const common: MenuItem[] = [
    { label: "Compare with working tree", onSelect: () => ctx.compare(side, null) },
    "separator",
    {
      label: "Create branch here…",
      onSelect: () => ctx.openDialog({ kind: "createBranch", ...at }),
    },
    {
      label: "Create tag here…",
      onSelect: () => ctx.openDialog({ kind: "createTag", target: ref.target, label: ref.name }),
    },
  ];

  if (section !== "local" || ref.name !== head) {
    const current = { rev: "HEAD", label: head ?? "HEAD" };
    common.unshift({
      label: "Compare with " + current.label,
      onSelect: () => ctx.compare(current, side),
    });
  } else if (ref.upstream && !ref.upstream.gone) {
    const label = ref.upstream.name;
    const rev =
      ctx.refs?.remote.find((r) => remoteName(r.fullName) === label)?.fullName ??
      ctx.refs?.local.find((r) => r.name === label)?.fullName ??
      (label.startsWith("remotes/") || label.startsWith("heads/") ? "refs/" : "refs/remotes/") +
        label;
    common.unshift({
      label: "Compare with " + label,
      onSelect: () => ctx.compare({ rev, label }, side),
    });
  }
  if (section === "local") {
    const isHead = ref.name === head;
    const worktree = worktreeOf(ctx, ref.name);
    const items: (MenuItem | null)[] = [
      isHead
        ? null
        : {
            label: worktree
              ? `Open its worktree (${folderName(worktree.path)})`
              : `Check out ${ref.name}`,
            disabled: worktree?.missing,
            onSelect: () => void checkout(ctx, { kind: "local", name: ref.name }, ref.name),
          },
      isHead || worktree
        ? null
        : {
            label: "Check out in a new worktree…",
            onSelect: () =>
              ctx.openDialog({
                kind: "addWorktree",
                branch: ref.name,
                start: ref.fullName,
                label: ref.name,
                name: ref.name,
              }),
          },
      isHead ? null : mergeItem(ctx, ref.fullName, ref.name),
      ...(isHead ? [] : rebaseItems(ctx, ref.fullName, ref.name)),
      "separator",
      isHead && ref.upstream && !ref.upstream.gone
        ? { label: `Pull from ${ref.upstream.name}`, onSelect: () => void pull(ctx) }
        : null,
      ctx.remotes.length > 0
        ? {
            label: ref.upstream && !ref.upstream.gone ? `Push to ${ref.upstream.name}` : "Push…",
            onSelect: () => void pushBranch(ctx, ref),
          }
        : null,
      ctx.remotes.length > 0
        ? { label: "Push to…", onSelect: () => ctx.openDialog({ kind: "push", branch: ref.name }) }
        : null,
      ctx.hosted?.account
        ? {
            label: `Create ${pullName(ctx.hosted)}…`,
            onSelect: () => void createPull(ctx, ref),
          }
        : null,
      "separator",
      ...common,
      "separator",
      {
        label: "Rename…",
        onSelect: () => ctx.openDialog({ kind: "renameBranch", name: ref.name }),
      },
      {
        label: ref.upstream ? `Change upstream (${ref.upstream.name})…` : "Set upstream…",
        onSelect: () =>
          ctx.openDialog({
            kind: "upstream",
            name: ref.name,
            current: ref.upstream?.name ?? null,
            remotes: ctx.refs?.remote.map((r) => r.name) ?? [],
          }),
      },
      isHead
        ? null
        : { label: "Delete…", danger: true, onSelect: () => void deleteBranch(ctx, ref.name) },
    ];
    return items.filter((i): i is MenuItem => i !== null);
  }

  if (section === "remote") {
    const name = remoteName(ref.fullName);
    const merge = mergeItem(ctx, ref.fullName, name);
    const split = splitRemoteRef(ctx.remotes, name);
    return [
      {
        label: `Check out ${name}`,
        onSelect: () => void checkout(ctx, { kind: "remote", name }, name),
      },
      {
        label: "Check out in a new worktree…",
        onSelect: () =>
          ctx.openDialog({
            kind: "addWorktree",
            branch: null,
            start: ref.fullName,
            label: name,
            name: split?.[1] ?? "",
          }),
      },
      ...(merge ? [merge] : []),
      ...rebaseItems(ctx, ref.fullName, name),
      "separator",
      ...common,
      ...(split
        ? ([
            "separator",
            {
              label: `Delete ${split[1]} from ${split[0]}…`,
              danger: true,
              onSelect: () => void pushRef(ctx, split[0], `refs/heads/${split[1]}`, true),
            },
          ] as MenuItem[])
        : []),
    ];
  }

  return [
    {
      label: "Check out (detached)",
      onSelect: () => void checkout(ctx, { kind: "detached", oid: ref.target }, ref.name),
    },
    "separator",
    ...common,
    "separator",
    ...ctx.remotes.map((r) => ({
      label: `Push to ${r.name}`,
      onSelect: () => void pushRef(ctx, r.name, ref.fullName, false),
    })),
    { label: "Delete tag…", danger: true, onSelect: () => void deleteTag(ctx, ref.name) },
    ...ctx.remotes.map((r) => ({
      label: `Delete from ${r.name}…`,
      danger: true,
      onSelect: () => void pushRef(ctx, r.name, ref.fullName, true),
    })),
  ];
}

const paletteItems = (group: string, items: MenuItem[]): PaletteItem[] =>
  items.flatMap((item) =>
    item === "separator" || item.disabled ? [] : [{ group, label: item.label, run: item.onSelect }],
  );

/** Palette entries for every branch, tag and remote. */
export function refPaletteItems(ctx: ActionContext): PaletteItem[] {
  const refs = ctx.refs;
  if (!refs) return [];
  return [
    ...refs.local.flatMap((r) => paletteItems(`Branch ${r.name}`, refMenu(ctx, "local", r))),
    ...refs.remote.flatMap((r) =>
      paletteItems(`Remote branch ${r.name}`, refMenu(ctx, "remote", r)),
    ),
    ...refs.tags.flatMap((r) => paletteItems(`Tag ${r.name}`, refMenu(ctx, "tag", r))),
    ...ctx.remotes.flatMap((r) => paletteItems(`Remote ${r.name}`, remoteMenu(ctx, r))),
    ...ctx.worktrees.flatMap((w) =>
      paletteItems(`Worktree ${folderName(w.path)}`, worktreeMenu(ctx, w)),
    ),
    ...ctx.pulls.flatMap((p) => paletteItems(`#${p.number} ${p.title}`, pullMenu(ctx, p))),
    ...ctx.submodules.flatMap((s) => paletteItems(`Submodule ${s.path}`, submoduleMenu(ctx, s))),
  ];
}

/** Checks out `branch` unless it is already HEAD; returns whether HEAD is now `branch`. */
async function onBranch(ctx: ActionContext, branch: string) {
  if (ctx.refs?.headBranch === branch) return true;
  return (await checkout(ctx, { kind: "local", name: branch }, branch)) !== undefined;
}

/** Actions offered when `item` is dropped on `target`; empty if none apply. */
export function dropMenu(ctx: ActionContext, item: DragItem, target: DropTarget): MenuItem[] {
  const head = ctx.refs?.headBranch ?? null;

  if (target.kind === "remote") {
    if (item.kind !== "branch" || item.remote) return [];
    return [
      {
        label: `Push ${item.name} to ${target.name}…`,
        onSelect: () => ctx.openDialog({ kind: "push", branch: item.name, remote: target.name }),
      },
    ];
  }

  const into = target.name;
  const isHead = into === head;
  if (item.kind === "branch") {
    if (!item.remote && item.name === into) return [];
    const merge = () =>
      ctx.openDialog({ kind: "merge", rev: item.fullName, label: item.name, into });
    const items: MenuItem[] = [
      {
        label: isHead
          ? `Merge ${item.name} into ${into}…`
          : `Check out ${into} and merge ${item.name}…`,
        onSelect: async () => {
          if (await onBranch(ctx, into)) merge();
        },
      },
    ];
    if (!item.remote) {
      const rebase = (interactive: boolean) => async () => {
        if (await onBranch(ctx, item.name))
          ctx.openDialog({
            kind: "rebase",
            onto: `refs/heads/${into}`,
            label: into,
            head: item.name,
            interactive,
          });
      };
      items.push(
        { label: `Rebase ${item.name} onto ${into}…`, onSelect: rebase(false) },
        { label: `Interactively rebase ${item.name} onto ${into}…`, onSelect: rebase(true) },
      );
    }
    return items;
  }

  const label = `${shortOid(item.oid)} ${item.summary}`;
  const items: MenuItem[] = [
    {
      label: isHead
        ? `Cherry-pick ${shortOid(item.oid)} into ${into}`
        : `Check out ${into} and cherry-pick ${shortOid(item.oid)}`,
      onSelect: async () => {
        if (await onBranch(ctx, into)) await pick(ctx, item.oid, false);
      },
    },
  ];
  if (isHead)
    items.push({
      label: `Reset ${into} to ${shortOid(item.oid)}…`,
      onSelect: () => ctx.openDialog({ kind: "reset", oid: item.oid, label, branch: into }),
    });
  return items;
}
