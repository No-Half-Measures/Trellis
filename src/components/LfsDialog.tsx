import { confirm } from "@tauri-apps/plugin-dialog";
import { FormEvent, useState } from "react";
import { commands } from "../bindings";
import { formatSize } from "../lib/format";
import type { LfsFile, LfsInfo, LfsLock, Run, RunNetwork } from "../lib/types";
import { useAsync } from "../lib/useAsync";

/** More files than this are only reachable through the filter. */
const MAX_FILES = 200;

interface Props {
  sessionId: number;
  busy: boolean;
  run: Run;
  runNetwork: RunNetwork;
  onClose: () => void;
}

/** Git LFS patterns, files and locks of a repository. */
export function LfsDialog({ sessionId: id, busy, run, runNetwork, onClose }: Props) {
  const [tick, setTick] = useState(0);
  const [pattern, setPattern] = useState("");
  const [lockable, setLockable] = useState(false);
  const [filter, setFilter] = useState("");
  /** Loaded on request, since the server has to be asked. */
  const [locks, setLocks] = useState<LfsLock[] | null>(null);
  const { data: info, error } = useAsync<LfsInfo>(
    `${id}:${tick}`,
    () => commands.lfsInfo(id),
    String(id),
  );
  const reload = () => setTick((t) => t + 1);

  const track = async (e: FormEvent) => {
    e.preventDefault();
    const p = pattern.trim();
    const ok = await run(`Tracking ${p}`, () => commands.lfsTrack(id, p, lockable), {
      success: () => `Tracking ${p}. Stage .gitattributes and the files it matches.`,
    });
    if (ok === undefined) return;
    setPattern("");
    reload();
  };

  const untrack = async (p: string) => {
    await run(`Untracking ${p}`, () => commands.lfsUntrack(id, p), {
      success: () => `Stopped tracking ${p}. Files already in LFS stay there until changed.`,
    });
    reload();
  };

  const download = async () => {
    await runNetwork(
      "Downloading LFS files",
      (op, progress) => commands.lfsPull(id, op, progress),
      { success: () => "Downloaded LFS files" },
    );
    reload();
  };

  const loadLocks = async () => {
    const list = await runNetwork("Loading locks", (op, progress) =>
      commands.lfsLocks(id, op, progress),
    );
    if (list) setLocks(list);
  };

  const lock = async (file: LfsFile) => {
    const ok = await runNetwork(
      `Locking ${file.path}`,
      (op, progress) => commands.lfsLock(id, op, file.path, progress),
      { success: () => `Locked ${file.path}` },
    );
    if (ok !== undefined) await loadLocks();
  };

  const unlock = async (l: LfsLock) => {
    if (
      !l.ours &&
      !(await confirm(
        `${l.path} is locked by ${l.owner ?? "someone else"}, who may be editing it. Remove their lock?`,
        { title: "Unlock file", kind: "warning", okLabel: "Unlock" },
      ))
    )
      return;
    const ok = await runNetwork(
      `Unlocking ${l.path}`,
      (op, progress) => commands.lfsUnlock(id, op, l.id, !l.ours, progress),
      { success: () => `Unlocked ${l.path}` },
    );
    if (ok !== undefined) await loadLocks();
  };

  const matches = info?.files.filter((f) => f.path.toLowerCase().includes(filter.toLowerCase()));
  const missing = info?.files.filter((f) => !f.downloaded).length ?? 0;

  return (
    <div className="modal-backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div
        className="modal lfs"
        role="dialog"
        aria-label="Git LFS"
        onKeyDown={(e) => e.key === "Escape" && onClose()}
      >
        <h3>Git LFS</h3>
        {error && <p className="error">{error}</p>}
        {!info && !error && <p className="hint">Loading…</p>}
        {info?.version === null && (
          <p>Git LFS is not installed. Get it from git-lfs.com, then reopen this dialog.</p>
        )}
        {info?.version && !info.configured && (
          <p>
            Git is not set up to use LFS, so large files show up as small pointer files.{" "}
            <button
              disabled={busy}
              onClick={async () => {
                await run("Setting up LFS", () => commands.lfsInstall(id), {
                  success: () => "LFS is set up for this repository",
                });
                reload();
              }}
            >
              Set up for this repository
            </button>
          </p>
        )}
        {info?.version && matches && (
          <div className="lfs-sections">
            <section>
              <h4>Tracked patterns</h4>
              {info.patterns.length === 0 && <p className="muted">No files are stored in LFS.</p>}
              <ul>
                {info.patterns.map((p) => (
                  <li key={`${p.source}:${p.pattern}`}>
                    <code className="lfs-name">{p.pattern}</code>
                    {p.lockable && <span className="muted">lockable</span>}
                    {p.source === ".gitattributes" ? (
                      <button disabled={busy} onClick={() => void untrack(p.pattern)}>
                        Untrack
                      </button>
                    ) : (
                      <span className="muted">{p.source}</span>
                    )}
                  </li>
                ))}
              </ul>
              <form className="field-row" onSubmit={(e) => void track(e)}>
                <label className="field">
                  Track a pattern
                  <input
                    autoFocus
                    value={pattern}
                    onChange={(e) => setPattern(e.currentTarget.value)}
                    placeholder="*.psd"
                    spellCheck={false}
                  />
                </label>
                <label
                  className="toggle"
                  title="Keep matching files read-only until you lock them, for files that cannot be merged"
                >
                  <input
                    type="checkbox"
                    checked={lockable}
                    onChange={(e) => setLockable(e.currentTarget.checked)}
                  />
                  Lockable
                </label>
                <button type="submit" disabled={busy || !pattern.trim()}>
                  Track
                </button>
              </form>
            </section>

            <section>
              <h4>
                Files ({info.files.length})
                {missing > 0 && (
                  <button disabled={busy} onClick={() => void download()}>
                    Download {missing} missing
                  </button>
                )}
              </h4>
              {info.files.length > 0 && (
                <input
                  value={filter}
                  onChange={(e) => setFilter(e.currentTarget.value)}
                  placeholder="Filter files"
                  aria-label="Filter LFS files"
                  spellCheck={false}
                />
              )}
              <ul>
                {matches.slice(0, MAX_FILES).map((f) => (
                  <li key={f.path}>
                    <span className="lfs-name" title={f.path}>
                      {f.path}
                    </span>
                    <span className="muted">
                      {formatSize(f.size)}
                      {!f.downloaded && ", not downloaded"}
                    </span>
                    <button
                      disabled={busy || locks?.some((l) => l.path === f.path)}
                      onClick={() => void lock(f)}
                    >
                      Lock
                    </button>
                  </li>
                ))}
              </ul>
              {matches.length > MAX_FILES && (
                <p className="muted">
                  {matches.length - MAX_FILES} more. Use the filter to find them.
                </p>
              )}
            </section>

            <section>
              <h4>
                Locks{locks && ` (${locks.length})`}
                <button disabled={busy} onClick={() => void loadLocks()}>
                  {locks ? "Reload" : "Load from server"}
                </button>
              </h4>
              {locks?.length === 0 && <p className="muted">No files are locked.</p>}
              <ul>
                {locks?.map((l) => (
                  <li key={l.id}>
                    <span className="lfs-name" title={l.path}>
                      {l.path}
                    </span>
                    <span className="muted">{l.ours ? "you" : (l.owner ?? "someone else")}</span>
                    <button disabled={busy} onClick={() => void unlock(l)}>
                      {l.ours ? "Unlock" : "Unlock…"}
                    </button>
                  </li>
                ))}
              </ul>
            </section>
          </div>
        )}
        <div className="modal-actions">
          {info?.version && <span className="muted">git-lfs {info.version}</span>}
          <button type="button" onClick={onClose}>
            Close
          </button>
        </div>
      </div>
    </div>
  );
}
