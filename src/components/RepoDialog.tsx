import { FormEvent, ReactNode, useState } from "react";
import { commands } from "../bindings";
import { push, type ActionContext } from "../lib/repoActions";
import type { MergeMode, Remote, ResetMode } from "../lib/types";

export type DialogSpec =
  | { kind: "createBranch"; start: string; label: string }
  | { kind: "renameBranch"; name: string }
  | { kind: "createTag"; target: string; label: string }
  | { kind: "reset"; oid: string; label: string; branch: string | null }
  | { kind: "merge"; rev: string; label: string; into: string }
  | { kind: "rebase"; onto: string; label: string; head: string; interactive: boolean }
  | { kind: "upstream"; name: string; current: string | null; remotes: string[] }
  | { kind: "push"; branch: string; remote?: string }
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
    default:
      return "";
  }
};

export function RepoDialog({ ctx, spec, onClose }: Props) {
  const { sessionId: id, run, onOutcome } = ctx;
  const [name, setName] = useState(() => initialName(spec));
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
  const [message, setMessage] = useState("");
  const [checkout, setCheckout] = useState(true);
  const [reset, setReset] = useState<ResetMode>("mixed");
  const [merge, setMerge] = useState<MergeMode>("default");
  const [interactive, setInteractive] = useState(spec.kind === "rebase" && spec.interactive);
  const [rebaseMerges, setRebaseMerges] = useState(false);

  /** Runs the action; the dialog stays open if it fails so input is not lost. */
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    const n = name.trim();
    let ok: unknown;
    switch (spec.kind) {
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
      case "rebase": {
        // Close first: an interactive rebase opens the todo editor while it runs.
        onClose();
        const outcome = await run(
          "Rebasing",
          () => commands.rebase(id, spec.onto, interactive, rebaseMerges),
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
        autoFocus={spec.kind === "editRemote"}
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
              ["hard", "Hard", "Discard all uncommitted changes. This cannot be undone."],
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
    <div className="modal-backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <form
        className="modal"
        role="dialog"
        aria-label={title}
        onSubmit={submit}
        onKeyDown={(e) => e.key === "Escape" && onClose()}
      >
        <h3>{title}</h3>
        {body}
        <div className="modal-actions">
          <button type="button" onClick={onClose}>
            Cancel
          </button>
          <button type="submit" className={danger ? "danger-button" : "primary"} disabled={!valid}>
            {action}
          </button>
        </div>
      </form>
    </div>
  );
}
