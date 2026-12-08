import { FormEvent, ReactNode, useState } from "react";
import { commands } from "../bindings";
import type { MergeMode, OpOutcome, ResetMode, Run } from "../lib/types";

export type DialogSpec =
  | { kind: "createBranch"; start: string; label: string }
  | { kind: "renameBranch"; name: string }
  | { kind: "createTag"; target: string; label: string }
  | { kind: "reset"; oid: string; label: string; branch: string | null }
  | { kind: "merge"; rev: string; label: string; into: string }
  | { kind: "upstream"; name: string; current: string | null; remotes: string[] };

interface Props {
  sessionId: number;
  spec: DialogSpec;
  run: Run;
  /** Reports an operation that may have stopped on conflicts. */
  onOutcome: (what: string, outcome: OpOutcome) => void;
  onClose: () => void;
}

export function RepoDialog({ sessionId: id, spec, run, onOutcome, onClose }: Props) {
  const [name, setName] = useState(
    spec.kind === "renameBranch"
      ? spec.name
      : spec.kind === "upstream"
        ? (spec.current ?? spec.remotes.find((r) => r.endsWith(`/${spec.name}`)) ?? "")
        : "",
  );
  const [message, setMessage] = useState("");
  const [checkout, setCheckout] = useState(true);
  const [reset, setReset] = useState<ResetMode>("mixed");
  const [merge, setMerge] = useState<MergeMode>("default");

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
    }
    if (ok !== undefined) onClose();
  };

  let title: string;
  let body: ReactNode;
  let action: string;
  let danger = false;
  let valid = name.trim() !== "";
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
