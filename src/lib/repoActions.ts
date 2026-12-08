import { confirm } from "@tauri-apps/plugin-dialog";
import { commands, type CheckoutTarget } from "../bindings";
import type { MenuItem } from "../components/ContextMenu";
import type { DialogSpec } from "../components/RepoDialog";
import { errorMessage, shortOid } from "./format";
import type { BranchRef, GraphRow, OpOutcome, RefList, Run } from "./types";

export type RefSection = "local" | "remote" | "tag";

/** What menu actions need from the repository view. */
export interface ActionContext {
  sessionId: number;
  refs: RefList | undefined;
  run: Run;
  openDialog: (spec: DialogSpec) => void;
  onOutcome: (what: string, outcome: OpOutcome) => void;
}

/** `origin/feature` from `refs/remotes/origin/feature`. */
export const remoteName = (fullName: string) => fullName.replace(/^refs\/remotes\//, "");

export function checkout(ctx: ActionContext, target: CheckoutTarget, label: string) {
  return ctx.run("Checking out", () => commands.checkout(ctx.sessionId, target), {
    refs: true,
    success: () => `Checked out ${label}`,
  });
}

/** Deletes a local branch, asking again before deleting unmerged work. */
export async function deleteBranch(ctx: ActionContext, name: string) {
  const ok = await confirm(`Delete branch ${name}?`, {
    title: "Delete branch",
    kind: "warning",
    okLabel: "Delete",
  });
  if (!ok) return;
  await ctx.run(
    "Deleting branch",
    async () => {
      try {
        await commands.deleteBranch(ctx.sessionId, name, false);
      } catch (err) {
        if (!errorMessage(err).includes("not fully merged")) throw err;
        const force = await confirm(
          `${name} is not fully merged. Commits only on this branch will no longer be reachable. Delete it anyway?`,
          { title: "Delete unmerged branch", kind: "warning", okLabel: "Delete anyway" },
        );
        if (force) await commands.deleteBranch(ctx.sessionId, name, true);
      }
      return null;
    },
    { refs: true },
  );
}

async function deleteTag(ctx: ActionContext, name: string) {
  const ok = await confirm(`Delete tag ${name}? This only deletes the local tag.`, {
    title: "Delete tag",
    kind: "warning",
    okLabel: "Delete",
  });
  if (ok)
    await ctx.run("Deleting tag", () => commands.deleteTag(ctx.sessionId, name), { refs: true });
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

const copy = (text: string): MenuItem => ({
  label: "Copy commit SHA",
  onSelect: () => void navigator.clipboard?.writeText(text),
});

/** Menu for a commit row in the graph. */
export function commitMenu(ctx: ActionContext, row: GraphRow): MenuItem[] {
  if (row.isStash) return [copy(row.oid)];
  const head = ctx.refs?.headBranch ?? null;
  const isHead = row.oid === ctx.refs?.headOid;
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
      label: "Check out this commit (detached)",
      onSelect: () => void checkout(ctx, { kind: "detached", oid: row.oid }, shortOid(row.oid)),
    },
    "separator",
    {
      label: "Create branch here…",
      onSelect: () => ctx.openDialog({ kind: "createBranch", start: row.oid, label }),
    },
    {
      label: "Create tag here…",
      onSelect: () => ctx.openDialog({ kind: "createTag", target: row.oid, label }),
    },
    "separator",
    ...branches
      .filter((r) => r.kind === "remote" || r.name !== head)
      .map((r) => mergeItem(ctx, r.fullName, r.name)),
    {
      label: head ? `Cherry-pick into ${head}` : "Cherry-pick",
      disabled: isHead,
      onSelect: () => void pick(ctx, row.oid, false),
    },
    { label: "Revert this commit", onSelect: () => void pick(ctx, row.oid, true) },
    {
      label: `Reset ${head ?? "HEAD"} to this commit…`,
      disabled: isHead,
      onSelect: () => ctx.openDialog({ kind: "reset", oid: row.oid, label, branch: head }),
    },
    "separator",
    copy(row.oid),
  ];
  return items.filter((i): i is MenuItem => i !== null);
}

/** Menu for a branch or tag in the sidebar. */
export function refMenu(ctx: ActionContext, section: RefSection, ref: BranchRef): MenuItem[] {
  const head = ctx.refs?.headBranch ?? null;
  const at = { start: ref.target, label: ref.name };
  const common: MenuItem[] = [
    {
      label: "Create branch here…",
      onSelect: () => ctx.openDialog({ kind: "createBranch", ...at }),
    },
    {
      label: "Create tag here…",
      onSelect: () => ctx.openDialog({ kind: "createTag", target: ref.target, label: ref.name }),
    },
  ];

  if (section === "local") {
    const isHead = ref.name === head;
    const items: (MenuItem | null)[] = [
      isHead
        ? null
        : {
            label: `Check out ${ref.name}`,
            onSelect: () => void checkout(ctx, { kind: "local", name: ref.name }, ref.name),
          },
      isHead ? null : mergeItem(ctx, ref.fullName, ref.name),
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
    return [
      {
        label: `Check out ${name}`,
        onSelect: () => void checkout(ctx, { kind: "remote", name }, name),
      },
      ...(merge ? [merge] : []),
      "separator",
      ...common,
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
    { label: "Delete tag…", danger: true, onSelect: () => void deleteTag(ctx, ref.name) },
  ];
}
