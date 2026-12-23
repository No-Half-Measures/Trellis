import { confirm } from "@tauri-apps/plugin-dialog";
import { commands } from "../bindings";
import type { MenuItem } from "../components/ContextMenu";
import { shortOid } from "./format";
import type { ActionContext } from "./repoActions";
import type { CommitLine, GraphRow, HistoryEdit } from "./types";

export const pushedWarning = "Already pushed. The new commits will need a force push.";

export async function editHistory(
  ctx: ActionContext,
  label: string,
  edit: HistoryEdit,
): Promise<boolean> {
  const result = await ctx.run(label, () => commands.editHistory(ctx.sessionId, edit), {
    refs: true,
  });
  if (result === undefined) return false;
  ctx.onEdited(result);
  return true;
}

export async function editMessage(ctx: ActionContext, commits: CommitLine[], intoParent = false) {
  const plan = await ctx.run("Checking history", async () => {
    const oids = commits.map((c) => c.oid);
    if (intoParent) {
      const { parents } = await commands.commitDetails(ctx.sessionId, oids[0]);
      oids.unshift(parents[0]);
    }
    return commands.historyPlan(ctx.sessionId, oids);
  });
  if (plan) ctx.openDialog({ kind: "editMessage", plan });
}

const describe = (c: CommitLine) => `${shortOid(c.oid)} ${c.summary}`;

export async function dropCommits(ctx: ActionContext, commits: CommitLine[]) {
  const plan = await ctx.run("Checking history", () =>
    commands.historyPlan(
      ctx.sessionId,
      commits.map((c) => c.oid),
    ),
  );
  if (!plan) return;
  const list = commits.slice(0, 10).map(describe);
  if (commits.length > 10) list.push(`and ${commits.length - 10} more`);
  const question =
    commits.length === 1
      ? `Drop ${describe(commits[0])}? Its changes are removed from the branch. Undo brings it back.`
      : `Drop ${commits.length} commits? Their changes are removed from the branch. Undo brings them back.\n\n${list.join("\n")}`;
  if (
    await confirm(question + (plan.published ? "\n\n" + pushedWarning : ""), {
      kind: "warning",
      title: commits.length === 1 ? "Drop commit" : "Drop commits",
      okLabel: "Drop",
    })
  )
    await editHistory(ctx, "Drop", { kind: "drop", oids: plan.oids });
}

async function fixup(ctx: ActionContext, row: GraphRow) {
  const plan = await ctx.run("Checking history", () =>
    commands.historyPlan(ctx.sessionId, [row.oid]),
  );
  if (!plan) return;
  if (
    plan.published &&
    !(await confirm(`Add staged changes to ${describe(row)}?\n\n${pushedWarning}`, {
      kind: "warning",
      title: "Add staged changes",
      okLabel: "Add staged changes",
    }))
  )
    return;
  await editHistory(ctx, "Fix up", { kind: "fixup", oid: row.oid });
}

export function editItems(ctx: ActionContext, row: GraphRow): MenuItem[] {
  const merge = row.parentCount > 1;
  return [
    {
      command: "commit.reword",
      label: "Edit message…",
      disabled: merge,
      onSelect: () => void editMessage(ctx, [row]),
    },
    {
      command: "commit.squash",
      label: "Squash into parent…",
      disabled: row.parentCount !== 1,
      onSelect: () => void editMessage(ctx, [row], true),
    },
    {
      command: "commit.fixup",
      label: "Add staged changes to this commit",
      disabled: merge || !ctx.hasStaged,
      onSelect: () => void fixup(ctx, row),
    },
    {
      command: "commit.drop",
      label: "Drop this commit…",
      danger: true,
      disabled: merge,
      onSelect: () => void dropCommits(ctx, [row]),
    },
  ];
}

export function rangeMenu(ctx: ActionContext, commits: CommitLine[]): MenuItem[] {
  return [
    {
      command: "commit.squash",
      label: `Squash ${commits.length} commits…`,
      onSelect: () => void editMessage(ctx, commits),
    },
    {
      command: "commit.drop",
      label: `Drop ${commits.length} commits…`,
      danger: true,
      onSelect: () => void dropCommits(ctx, commits),
    },
    "separator",
    {
      label: "Copy commit SHAs",
      onSelect: () =>
        void navigator.clipboard?.writeText(
          commits
            .map((c) => c.oid)
            .reverse()
            .join("\n"),
        ),
    },
  ];
}
