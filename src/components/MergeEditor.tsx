import { confirm } from "@tauri-apps/plugin-dialog";
import { useState } from "react";
import { commands } from "../bindings";
import { useAsync } from "../lib/useAsync";
import type { ConflictFile, MergeChunk, OpKind, Resolution, Run } from "../lib/types";

interface Props {
  sessionId: number;
  path: string;
  /** The operation that stopped, to explain which side is which. */
  op: OpKind | null;
  busy: boolean;
  run: Run;
  onClose: () => void;
  /** The file was resolved and staged. */
  onResolved: () => void;
}

const SIDE_HINT: Partial<Record<OpKind, string>> = {
  merge: "Current is your branch; incoming is the branch being merged.",
  rebase: "Current is the branch you are rebasing onto; incoming is your commit being replayed.",
  cherryPick: "Current is your branch; incoming is the commit being cherry-picked.",
  revert: "Current is your branch; incoming undoes the reverted commit.",
};

/** Lines of common text shown around a collapsed run. */
const CONTEXT = 3;

/** Resolves one conflicted file: choose a side per conflict, then edit the result. */
export function MergeEditor({ sessionId, path, op, busy, run, onClose, onResolved }: Props) {
  // Keyed by path only: watcher refreshes must not reset the choices.
  const { data, error } = useAsync<ConflictFile>(`${sessionId}:${path}`, () =>
    commands.conflictFile(sessionId, path),
  );

  const resolve = async (resolution: Resolution, label: string) => {
    const ok = await run(label, () => commands.resolveConflict(sessionId, path, resolution), {
      success: () => `Resolved ${path}`,
    });
    if (ok !== undefined) onResolved();
  };

  const whole = async (resolution: Resolution, what: string) => {
    const ok =
      !data?.chunks ||
      (await confirm(`Replace ${path} with ${what}? Changes from the other side are lost.`, {
        title: "Resolve whole file",
        kind: "warning",
        okLabel: "Replace",
      }));
    if (ok) await resolve(resolution, "Resolving");
  };

  const external = async () => {
    const ok = await run("Waiting for the merge tool", () => commands.mergeTool(sessionId, path));
    if (ok !== undefined) onResolved();
  };

  const keepLabel = (has: boolean, side: string) => (has ? `Take ${side}` : `Delete (${side})`);

  return (
    <div className="file-view">
      <div className="file-toolbar">
        <button onClick={onClose} title="Back to graph (Esc)">
          ← Graph
        </button>
        <span className="file-title" title={path}>
          {path}
        </span>
        {data && (
          <>
            <button
              disabled={busy}
              onClick={() => void whole({ kind: "ours" }, "the current version")}
            >
              {keepLabel(data.hasOurs, "current")}
            </button>
            <button
              disabled={busy}
              onClick={() => void whole({ kind: "theirs" }, "the incoming version")}
            >
              {keepLabel(data.hasTheirs, "incoming")}
            </button>
            {data.chunks && (
              <button disabled={busy} onClick={() => void external()}>
                Merge tool…
              </button>
            )}
          </>
        )}
      </div>
      {op && SIDE_HINT[op] && <p className="merge-hint muted">{SIDE_HINT[op]}</p>}
      <div className="file-body merge-body">
        {error && <p className="error">{error}</p>}
        {!data && !error && <p className="hint">Loading…</p>}
        {data && !data.chunks && (
          <p className="placeholder">
            {!data.hasOurs
              ? "The current side deleted this file and the incoming side changed it."
              : !data.hasTheirs
                ? "The incoming side deleted this file and the current side changed it."
                : "This file is not text, so take one side as a whole."}{" "}
            Choose which version to keep above.
          </p>
        )}
        {data?.chunks && (
          <ChunkEditor
            key={path}
            chunks={data.chunks}
            busy={busy}
            onSave={(text) => void resolve({ kind: "text", text }, "Saving resolution")}
          />
        )}
      </div>
    </div>
  );
}

function ChunkEditor({
  chunks,
  busy,
  onSave,
}: {
  chunks: MergeChunk[];
  busy: boolean;
  onSave: (text: string) => void;
}) {
  /** The chosen (and possibly edited) text per chunk index; null while undecided. */
  const [choices, setChoices] = useState<Record<number, string | null>>({});
  const conflicts = chunks.flatMap((c, i) => (c.kind === "conflict" ? [i] : []));
  const done = conflicts.filter((i) => typeof choices[i] === "string").length;
  const choose = (i: number, text: string | null) => setChoices((c) => ({ ...c, [i]: text }));

  const save = () =>
    onSave(chunks.map((c, i) => (c.kind === "common" ? c.text : (choices[i] ?? ""))).join(""));

  return (
    <>
      <div className="merge-chunks">
        {chunks.map((c, i) =>
          c.kind === "common" ? (
            <CommonText key={i} text={c.text} />
          ) : (
            <div key={i} className="merge-conflict">
              <div className="merge-conflict-bar">
                <strong>Conflict {conflicts.indexOf(i) + 1}</strong>
                {typeof choices[i] === "string" ? (
                  <button className="link" onClick={() => choose(i, null)}>
                    Choose again
                  </button>
                ) : (
                  <span className="merge-choices">
                    <button onClick={() => choose(i, c.ours)}>Current</button>
                    <button onClick={() => choose(i, c.theirs)}>Incoming</button>
                    <button onClick={() => choose(i, c.ours + c.theirs)}>Both</button>
                  </span>
                )}
              </div>
              {typeof choices[i] === "string" ? (
                <textarea
                  className="merge-result"
                  aria-label={`Result of conflict ${conflicts.indexOf(i) + 1}`}
                  spellCheck={false}
                  rows={Math.max(2, (choices[i] ?? "").split("\n").length)}
                  value={choices[i] ?? ""}
                  onChange={(e) => choose(i, e.currentTarget.value)}
                />
              ) : (
                <>
                  <div className="merge-sides">
                    <Side title="Current" className="ours" text={c.ours} />
                    <Side title="Incoming" className="theirs" text={c.theirs} />
                  </div>
                  {c.base !== "" && (
                    <details className="merge-base">
                      <summary>Base (before both changes)</summary>
                      <pre>{c.base}</pre>
                    </details>
                  )}
                </>
              )}
            </div>
          ),
        )}
      </div>
      <div className="merge-footer">
        <span className="muted">
          {done} of {conflicts.length} conflict{conflicts.length === 1 ? "" : "s"} resolved
        </span>
        <button
          className="primary"
          disabled={busy || done < conflicts.length}
          onClick={save}
          title="Writes the file and stages it"
        >
          Save and mark resolved
        </button>
      </div>
    </>
  );
}

function Side({ title, className, text }: { title: string; className: string; text: string }) {
  return (
    <div className={`merge-side ${className}`}>
      <div className="merge-side-title">{title}</div>
      <pre>{text === "" ? <span className="muted">(nothing)</span> : text}</pre>
    </div>
  );
}

/** Unchanged text, with long runs collapsed to a few lines at each end. */
function CommonText({ text }: { text: string }) {
  const [open, setOpen] = useState(false);
  const lines = text.split(/(?<=\n)/);
  if (open || lines.length <= CONTEXT * 2 + 2) return <pre className="merge-common">{text}</pre>;
  return (
    <pre className="merge-common">
      {lines.slice(0, CONTEXT).join("")}
      <button className="link merge-expand" onClick={() => setOpen(true)}>
        … {lines.length - CONTEXT * 2} unchanged lines …
      </button>
      {"\n"}
      {lines.slice(-CONTEXT).join("")}
    </pre>
  );
}
