import type { OpControl, OpState } from "../lib/types";

export const OP_NAMES: Record<OpState["kind"], string> = {
  merge: "Merge",
  rebase: "Rebase",
  cherryPick: "Cherry-pick",
  revert: "Revert",
  bisect: "Bisect",
};

interface Props {
  state: OpState;
  conflicts: number;
  busy: boolean;
  onControl: (action: OpControl) => void;
  onShowChanges: () => void;
}

/** Shown above the graph while an operation is stopped part-way. */
export function OpBanner({ state, conflicts, busy, onControl, onShowChanges }: Props) {
  const name = OP_NAMES[state.kind];
  const step = state.step ? ` (${state.step[0]}/${state.step[1]})` : "";
  const bisect = state.kind === "bisect";
  return (
    <div className="op-banner" role="status">
      <strong>
        {name} in progress{step}
      </strong>
      <span>
        {bisect
          ? "Use the terminal to mark commits."
          : conflicts > 0
            ? `${conflicts} conflicted file${conflicts === 1 ? "" : "s"}. Resolve and stage them, then continue.`
            : "Ready to continue."}
      </span>
      {!bisect && (
        <button className="link" onClick={onShowChanges}>
          Show changes
        </button>
      )}
      <span className="op-actions">
        {!bisect && (
          <button
            className="primary"
            disabled={busy || conflicts > 0}
            onClick={() => onControl("continue")}
          >
            Continue
          </button>
        )}
        {(state.kind === "rebase" || state.kind === "cherryPick" || state.kind === "revert") && (
          <button disabled={busy} onClick={() => onControl("skip")}>
            Skip
          </button>
        )}
        <button disabled={busy} onClick={() => onControl("abort")}>
          {bisect ? "End bisect" : "Abort"}
        </button>
      </span>
    </div>
  );
}
