import { shortOid } from "../lib/format";
import { dropCommits, editMessage } from "../lib/historyEdits";
import type { ActionContext } from "../lib/repoActions";
import type { CommitLine } from "../lib/types";

interface Props {
  ctx: ActionContext;
  commits: CommitLine[];
  busy: boolean;
  onSelect: (oid: string) => void;
  onClear: () => void;
}

export function RangePanel({ ctx, commits, busy, onSelect, onClear }: Props) {
  return (
    <section className="commit-panel">
      <h3>{commits.length} commits selected</h3>
      <div className="range-actions">
        <button disabled={busy} onClick={() => void editMessage(ctx, commits)}>
          Squash…
        </button>
        <button
          disabled={busy}
          className="danger-button"
          onClick={() => void dropCommits(ctx, commits)}
        >
          Drop…
        </button>
        <button disabled={busy} onClick={onClear}>
          Clear
        </button>
      </div>
      {commits
        .slice()
        .reverse()
        .map((c) => (
          <button
            className="range-commit"
            key={c.oid}
            disabled={busy}
            onClick={() => onSelect(c.oid)}
          >
            <code>{shortOid(c.oid)}</code> {c.summary}
          </button>
        ))}
    </section>
  );
}
