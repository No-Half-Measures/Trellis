import { FormEvent, ReactNode, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { commands } from "../bindings";
import {
  folderName,
  openWebPage,
  pullName,
  pullSource,
  push,
  splitRemoteRef,
  type ActionContext,
} from "../lib/repoActions";
import type {
  BranchRef,
  HistoryPlan,
  HostedRepo,
  MergeMode,
  Remote,
  ResetMode,
  StatusFile,
} from "../lib/types";
import { editHistory, pushedWarning } from "../lib/historyEdits";
import { Modal } from "./Modal";

export type DialogSpec =
  | { kind: "editMessage"; plan: HistoryPlan }
  | { kind: "stash"; files: StatusFile[] | null; onlyUntracked: boolean }
  | { kind: "createBranch"; start: string; label: string }
  | { kind: "renameBranch"; name: string }
  | { kind: "createTag"; target: string; label: string }
  | { kind: "reset"; oid: string; label: string; branch: string | null }
  | { kind: "merge"; rev: string; label: string; into: string }
  | { kind: "rebase"; onto: string; label: string; head: string; interactive: boolean }
  | { kind: "upstream"; name: string; current: string | null; remotes: string[] }
  | { kind: "push"; branch: string; remote?: string }
  /** Checks out `branch`, or a new branch at `start` (no branch if its name is left empty). */
  | { kind: "addWorktree"; branch: string | null; start: string; label: string; name: string }
  | { kind: "addSubmodule" }
  | {
      kind: "createPull";
      branch: BranchRef;
      hosted: HostedRepo;
      target: string;
      title: string;
      body: string;
    }
  | { kind: "addRemote" }
  | { kind: "editRemote"; remote: Remote }
  | { kind: "renameRemote"; name: string };

interface Props {
  ctx: ActionContext;
  spec: DialogSpec;
  onClose: () => void;
}

const initialName = (spec: DialogSpec) => {
  switch (spec.kind) {
    case "renameBranch":
    case "renameRemote":
      return spec.name;
    case "upstream":
      return spec.current ?? spec.remotes.find((r) => r.endsWith(`/${spec.name}`)) ?? "";
    case "push":
      return spec.branch;
    case "addWorktree":
      return spec.name;
    case "createPull":
      return spec.title;
    default:
      return "";
  }
};

export function RepoDialog({ ctx, spec, onClose }: Props) {
  const { sessionId: id, run, runNetwork, onOutcome } = ctx;
  const [name, setName] = useState(() => initialName(spec));
  const [includeUntracked, setIncludeUntracked] = useState(true);
  const [url, setUrl] = useState(spec.kind === "editRemote" ? (spec.remote.fetchUrl ?? "") : "");
  const [remote, setRemote] = useState(
    () =>
      (spec.kind === "push" && spec.remote) ||
      ((ctx.remotes.find((r) => r.name === "origin") ?? ctx.remotes[0])?.name ?? ""),
  );
  const [setUpstream, setSetUpstream] = useState(() => {
    const branch = spec.kind === "push" && ctx.refs?.local.find((b) => b.name === spec.branch);
    return !(branch && branch.upstream);
  });
  const [parent, setParent] = useState(() =>
    (ctx.worktrees.find((w) => w.main)?.path ?? "").replace(/[/\\][^/\\]*$/, ""),
  );
  /** The new worktree's or submodule's folder, once the user has changed the suggested one. */
  const [folder, setFolder] = useState<string | null>(null);
  const [openAfter, setOpenAfter] = useState(true);
  const suggested = [
    folderName(ctx.worktrees.find((w) => w.main)?.path ?? "worktree"),
    (name.trim() || (spec.kind === "addWorktree" ? spec.start.slice(0, 7) : "")).replace(
      /[^\w.-]+/g,
      "-",
    ),
  ].join("-");
  const repoFolder = folderName(url.trim()).replace(/[.]git$/, "");
  const [message, setMessage] = useState(
    spec.kind === "createPull" ? spec.body : spec.kind === "editMessage" ? spec.plan.message : "",
  );
  const [target, setTarget] = useState(spec.kind === "createPull" ? spec.target : "");
  const [draft, setDraft] = useState(false);
  const [checkout, setCheckout] = useState(true);
  const [reset, setReset] = useState<ResetMode>("mixed");
  const [merge, setMerge] = useState<MergeMode>("default");
  const [interactive, setInteractive] = useState(spec.kind === "rebase" && spec.interactive);
  const [autosquash, setAutosquash] = useState(false);
  const [saving, setSaving] = useState(false);
  const [rebaseMerges, setRebaseMerges] = useState(false);

  /** Runs the action; the dialog stays open if it fails so input is not lost. */
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    const n = name.trim();
    let ok: unknown;
    switch (spec.kind) {
      case "stash":
        if (!valid) return;
        ok = await run(
          "Stashing",
          () =>
            commands.stashPush(id, {
              message: n || null,
              paths: spec.files?.map((f) => f.path),
              includeUntracked:
                spec.files?.some((f) => f.status === "untracked") ?? includeUntracked,
            }),
          { refs: true, success: () => "Stashed changes" },
        );
        break;
      case "createBranch":
        ok = await run(
          "Creating branch",
          () => commands.createBranch(id, n, spec.start, checkout),
          {
            refs: true,
            success: () => `Created branch ${n}`,
          },
        );
        break;
      case "renameBranch":
        ok = await run("Renaming branch", () => commands.renameBranch(id, spec.name, n), {
          refs: true,
        });
        break;
      case "createTag":
        ok = await run(
          "Creating tag",
          () => commands.createTag(id, n, spec.target, message.trim() || null),
          { refs: true, success: () => `Created tag ${n}` },
        );
        break;
      case "upstream":
        ok = await run("Setting upstream", () => commands.setUpstream(id, spec.name, n || null), {
          refs: true,
        });
        break;
      case "reset":
        ok = await run("Resetting", () => commands.reset(id, spec.oid, reset), { refs: true });
        break;
      case "merge": {
        const outcome = await run("Merging", () => commands.merge(id, spec.rev, merge), {
          refs: true,
        });
        if (outcome) onOutcome("Merge", outcome);
        ok = outcome;
        break;
      }
      case "editMessage": {
        if (!valid) return;
        const { oids } = spec.plan;
        setSaving(true);
        const saved =
          oids.length === 1
            ? await editHistory(ctx, "Reword", { kind: "reword", oid: oids[0], message })
            : await editHistory(ctx, "Squash", { kind: "squash", oids, message });
        setSaving(false);
        if (saved) onClose();
        return;
      }
      case "rebase": {
        // Close first: an interactive rebase opens the todo editor while it runs.
        onClose();
        const outcome = await run(
          "Rebasing",
          () =>
            commands.rebase(id, spec.onto, interactive, rebaseMerges, interactive && autosquash),
          { refs: true },
        );
        if (outcome) onOutcome("Rebase", outcome);
        return;
      }
      case "push":
        ok = await push(ctx, {
          remote,
          branch: spec.branch,
          remoteBranch: n,
          setUpstream,
          force: false,
        });
        break;
      case "addWorktree": {
        const path = `${parent.trim()}/${(folder ?? suggested).trim()}`;
        ok = await run(
          "Creating worktree",
          () =>
            commands.addWorktree(
              id,
              path,
              spec.branch !== null
                ? { kind: "branch", name: spec.branch }
                : n
                  ? { kind: "newBranch", name: n, start: spec.start }
                  : { kind: "detached", oid: spec.start },
            ),
          { refs: true, success: () => `Created ${path}` },
        );
        if (ok !== undefined && openAfter) ctx.openPath(path);
        break;
      }
      case "createPull": {
        const { needsPush, ...source } = pullSource(ctx, spec.branch);
        // `undefined` is a failed push, `null` a rejected one the user did not force.
        if (
          needsPush &&
          (await push(ctx, { ...source, remoteBranch: source.branch, force: false })) == null
        )
          return;
        ok = await run(
          `Creating ${pullName(spec.hosted)}`,
          () =>
            commands.createPullRequest(id, source.remote, {
              title: n,
              body: message,
              sourceBranch: source.branch,
              targetBranch: target.trim(),
              draft,
            }),
          {
            success: (p) => ({
              text: `Created #${p.number}`,
              action: { label: "Open in browser", onClick: () => void openWebPage(ctx, p.url) },
            }),
          },
        );
        if (ok !== undefined) ctx.reloadPulls();
        break;
      }
      case "addSubmodule": {
        const path = (folder ?? repoFolder).trim();
        ok = await runNetwork(
          "Adding submodule",
          (op, progress) => commands.addSubmodule(id, op, url.trim(), path, progress),
          { success: () => `Added ${path}. Commit to record it.` },
        );
        break;
      }
      case "addRemote":
        ok = await run("Adding remote", () => commands.addRemote(id, n, url.trim()), {
          refs: true,
          success: () => `Added remote ${n}. Fetch it to see its branches.`,
        });
        break;
      case "editRemote":
        ok = await run(
          "Changing remote URL",
          () => commands.setRemoteUrl(id, spec.remote.name, url.trim()),
          { refs: true },
        );
        break;
      case "renameRemote":
        ok = await run("Renaming remote", () => commands.renameRemote(id, spec.name, n), {
          refs: true,
        });
        break;
    }
    if (ok !== undefined) onClose();
  };

  let title: string;
  let body: ReactNode;
  let action: string;
  let danger = false;
  let valid = name.trim() !== "";
  const urlField = (
    <label className="field">
      URL
      <input
        autoFocus={spec.kind === "editRemote" || spec.kind === "addSubmodule"}
        value={url}
        onChange={(e) => setUrl(e.currentTarget.value)}
        placeholder="https://github.com/owner/repo.git"
        spellCheck={false}
      />
    </label>
  );
  const nameField = (label: string, list?: string) => (
    <label className="field">
      {label}
      <input
        autoFocus
        value={name}
        onChange={(e) => setName(e.currentTarget.value)}
        list={list}
        spellCheck={false}
      />
    </label>
  );

  switch (spec.kind) {
    case "stash":
      title = spec.files
        ? `Stash ${spec.files.length} file${spec.files.length === 1 ? "" : "s"}`
        : "Stash changes";
      action = "Stash";
      valid = spec.files ? spec.files.length > 0 : !spec.onlyUntracked || includeUntracked;
      body = (
        <>
          {nameField("Message (optional)")}
          {!spec.files && (
            <label className="toggle">
              <input
                type="checkbox"
                checked={includeUntracked}
                onChange={(e) => setIncludeUntracked(e.currentTarget.checked)}
              />
              Include untracked files
            </label>
          )}
          {!spec.files && !valid && <p className="muted">Only untracked files have changed.</p>}
        </>
      );
      break;
    case "createBranch":
      title = "Create branch";
      action = "Create";
      body = (
        <>
          <p className="muted">At {spec.label}</p>
          {nameField("Branch name")}
          <label className="toggle">
            <input
              type="checkbox"
              checked={checkout}
              onChange={(e) => setCheckout(e.currentTarget.checked)}
            />
            Check out after creating
          </label>
        </>
      );
      break;
    case "renameBranch":
      title = `Rename ${spec.name}`;
      action = "Rename";
      valid &&= name.trim() !== spec.name;
      body = nameField("New name");
      break;
    case "createTag":
      title = "Create tag";
      action = "Create";
      body = (
        <>
          <p className="muted">At {spec.label}</p>
          {nameField("Tag name")}
          <label className="field">
            Message (makes an annotated tag)
            <textarea
              rows={3}
              value={message}
              onChange={(e) => setMessage(e.currentTarget.value)}
            />
          </label>
        </>
      );
      break;
    case "upstream":
      title = `Upstream of ${spec.name}`;
      action = name.trim() ? "Set upstream" : "Remove upstream";
      valid = true;
      body = (
        <>
          {nameField("Remote branch (empty to remove)", "upstream-options")}
          <datalist id="upstream-options">
            {spec.remotes.map((r) => (
              <option key={r} value={r} />
            ))}
          </datalist>
        </>
      );
      break;
    case "reset":
      title = `Reset ${spec.branch ?? "HEAD"} to this commit`;
      action = "Reset";
      valid = true;
      danger = reset === "hard";
      body = (
        <>
          <p className="muted">{spec.label}</p>
          {(
            [
              ["soft", "Soft", "Keep all changes staged."],
              ["mixed", "Mixed", "Keep changes in the working tree, unstaged."],
              ["hard", "Hard", "Discard all uncommitted changes."],
            ] as const
          ).map(([mode, label, hint]) => (
            <label key={mode} className="choice">
              <input
                type="radio"
                name="reset"
                checked={reset === mode}
                onChange={() => setReset(mode)}
              />
              <span>
                <strong>{label}</strong> <span className="muted">{hint}</span>
              </span>
            </label>
          ))}
        </>
      );
      break;
    case "editMessage": {
      const { plan } = spec;
      const single = plan.oids.length === 1;
      title = single ? "Edit message" : `Squash ${plan.oids.length} commits`;
      action = single ? "Save message" : "Squash";
      valid = !saving && message.trim() !== "" && (!single || message !== plan.message);
      body = (
        <>
          {plan.published && <p className="warn">{pushedWarning}</p>}
          <textarea
            autoFocus
            aria-label="Commit message"
            rows={12}
            spellCheck={false}
            value={message}
            readOnly={saving}
            onChange={(e) => setMessage(e.currentTarget.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && e.ctrlKey) {
                e.preventDefault();
                e.currentTarget.form?.requestSubmit();
              }
            }}
          />
        </>
      );
      break;
    }
    case "rebase":
      title = `Rebase ${spec.head} onto ${spec.label}`;
      action = interactive ? "Edit commits…" : "Rebase";
      valid = true;
      body = (
        <>
          <p className="muted">
            Replays the commits on {spec.head} that are not on {spec.label} on top of it.
          </p>
          <label className="toggle">
            <input
              type="checkbox"
              checked={interactive}
              onChange={(e) => setInteractive(e.currentTarget.checked)}
            />
            Interactive: reorder, edit, squash or drop commits first
          </label>
          {interactive && (
            <label className="toggle">
              <input
                type="checkbox"
                checked={autosquash}
                onChange={(e) => setAutosquash(e.currentTarget.checked)}
              />
              Move fixup! and squash! commits next to the commits they fix
            </label>
          )}
          <label className="toggle">
            <input
              type="checkbox"
              checked={rebaseMerges}
              onChange={(e) => setRebaseMerges(e.currentTarget.checked)}
            />
            Keep merge commits (--rebase-merges)
          </label>
        </>
      );
      break;
    case "merge":
      title = `Merge ${spec.label} into ${spec.into}`;
      action = "Merge";
      valid = true;
      body = (
        <>
          {(
            [
              ["default", "Fast-forward if possible", "Otherwise create a merge commit."],
              ["noFastForward", "Always create a merge commit", "--no-ff"],
              ["fastForwardOnly", "Fast-forward only", "Fail if the branches have diverged."],
              ["squash", "Squash", "Stage the combined changes to commit yourself."],
            ] as const
          ).map(([mode, label, hint]) => (
            <label key={mode} className="choice">
              <input
                type="radio"
                name="merge"
                checked={merge === mode}
                onChange={() => setMerge(mode)}
              />
              <span>
                <strong>{label}</strong> <span className="muted">{hint}</span>
              </span>
            </label>
          ))}
        </>
      );
      break;
    case "push":
      title = `Push ${spec.branch}`;
      action = "Push";
      valid &&= remote !== "";
      body = (
        <>
          <label className="field">
            Remote
            <select value={remote} onChange={(e) => setRemote(e.currentTarget.value)}>
              {ctx.remotes.map((r) => (
                <option key={r.name} value={r.name}>
                  {r.name}
                </option>
              ))}
            </select>
          </label>
          {nameField("Branch on the remote")}
          <label className="toggle">
            <input
              type="checkbox"
              checked={setUpstream}
              onChange={(e) => setSetUpstream(e.currentTarget.checked)}
            />
            Track it as the upstream of {spec.branch}
          </label>
        </>
      );
      break;
    case "addWorktree":
      title = "Create worktree";
      action = "Create";
      valid = parent.trim() !== "" && (folder ?? suggested).trim() !== "";
      body = (
        <>
          <p className="muted">
            A second folder for this repository, with {spec.branch ?? "another branch"} checked out.
          </p>
          {spec.branch === null && (
            <>
              <p className="muted">At {spec.label}</p>
              {nameField("New branch (empty for none)")}
            </>
          )}
          <div className="field-row">
            <label className="field">
              Create in
              <input
                value={parent}
                onChange={(e) => setParent(e.currentTarget.value)}
                spellCheck={false}
              />
            </label>
            <button
              type="button"
              onClick={async () => {
                const dir = await open({ directory: true, title: "Create the worktree in" });
                if (dir) setParent(dir);
              }}
            >
              Browse…
            </button>
          </div>
          <label className="field">
            Folder name
            <input
              value={folder ?? suggested}
              onChange={(e) => setFolder(e.currentTarget.value)}
              spellCheck={false}
            />
          </label>
          <label className="toggle">
            <input
              type="checkbox"
              checked={openAfter}
              onChange={(e) => setOpenAfter(e.currentTarget.checked)}
            />
            Open in a new tab
          </label>
        </>
      );
      break;
    case "createPull": {
      const source = pullSource(ctx, spec.branch);
      title = `Create ${pullName(spec.hosted)}`;
      action = source.needsPush ? "Push and create" : "Create";
      const same = source.remote === spec.hosted.remote && source.branch === target.trim();
      valid &&= target.trim() !== "" && source.remote !== "" && !same;
      body = (
        <>
          <p className="muted">
            From {source.remote}/{source.branch}
            {source.needsPush && !same && ", which is pushed first"}
          </p>
          {same && (
            <p className="warn">
              {source.branch} cannot go into itself. Create a branch for your changes first.
            </p>
          )}
          {nameField("Title")}
          <label className="field">
            Description
            <textarea
              rows={6}
              value={message}
              onChange={(e) => setMessage(e.currentTarget.value)}
            />
          </label>
          <label className="field">
            Into branch
            <input
              value={target}
              onChange={(e) => setTarget(e.currentTarget.value)}
              list="pull-targets"
              spellCheck={false}
            />
          </label>
          <datalist id="pull-targets">
            {(ctx.refs?.remote ?? []).flatMap((r) => {
              const split = splitRemoteRef(ctx.remotes, r.name);
              return split?.[0] === spec.hosted.remote ? (
                <option key={r.name} value={split[1]} />
              ) : (
                []
              );
            })}
          </datalist>
          <label className="toggle">
            <input
              type="checkbox"
              checked={draft}
              onChange={(e) => setDraft(e.currentTarget.checked)}
            />
            Draft
          </label>
        </>
      );
      break;
    }
    case "addSubmodule":
      title = "Add submodule";
      action = "Add";
      valid = url.trim() !== "" && (folder ?? repoFolder).trim() !== "";
      body = (
        <>
          <p className="muted">Another repository, kept at a fixed commit inside this one.</p>
          {urlField}
          <label className="field">
            Folder in this repository
            <input
              value={folder ?? repoFolder}
              onChange={(e) => setFolder(e.currentTarget.value)}
              spellCheck={false}
            />
          </label>
        </>
      );
      break;
    case "addRemote":
      title = "Add remote";
      action = "Add";
      valid &&= url.trim() !== "";
      body = (
        <>
          {nameField("Name")}
          {urlField}
        </>
      );
      break;
    case "editRemote":
      title = `URL of ${spec.remote.name}`;
      action = "Save";
      valid = url.trim() !== "" && url.trim() !== spec.remote.fetchUrl;
      body = (
        <>
          {urlField}
          {spec.remote.pushUrl && (
            <p className="muted">Pushes go to {spec.remote.pushUrl}, which is not changed.</p>
          )}
        </>
      );
      break;
    case "renameRemote":
      title = `Rename ${spec.name}`;
      action = "Rename";
      valid &&= name.trim() !== spec.name;
      body = nameField("New name");
      break;
  }

  return (
    <Modal
      label={title}
      className={spec.kind === "editMessage" ? "message-editor" : undefined}
      sticky={spec.kind === "editMessage"}
      onClose={() => {
        if (spec.kind !== "editMessage") onClose();
      }}
    >
      <form onSubmit={submit}>
        <h3>{title}</h3>
        {body}
        <div className="modal-actions">
          <button type="button" disabled={saving} onClick={onClose}>
            Cancel
          </button>
          <button type="submit" className={danger ? "danger-button" : "primary"} disabled={!valid}>
            {action}
          </button>
        </div>
      </form>
    </Modal>
  );
}
