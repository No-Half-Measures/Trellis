import { useCallback, useEffect, useRef, useState } from "react";
import { commands, events } from "../bindings";

/** Least time between a refresh and the next one the watcher asks for. */
const MIN_GAP_MS = 500;

interface Change {
  refs: boolean;
  worktree: boolean;
}

const NOTHING: Change = { refs: false, worktree: false };
const merge = (a: Change, b: Change): Change => ({
  refs: a.refs || b.refs,
  worktree: a.worktree || b.worktree,
});

/**
 * Counters that change when a repository's refs (`reload`) or its working tree
 * and index (`workTick`) need to be read again, for use in `useAsync` keys.
 * While the tab is hidden, changes wait until it is shown; the counters are
 * `null` until it first is.
 */
export function useRefresh(sessionId: number, active: boolean) {
  const [reload, setReload] = useState<number | null>(null);
  const [workTick, setWorkTick] = useState<number | null>(null);
  const visible = useRef(false);
  /** Changes not acted on yet: while hidden, or too soon after a refresh. */
  const pending = useRef<Change>({ refs: true, worktree: true });
  /** `refsState` when the refs were last reloaded. */
  const seen = useRef<string | null>(null);
  const last = useRef(0);

  /** Refreshes now, but reloads refs only if they changed, unless `force`. */
  const refresh = useCallback(
    (change: Change, force = false) => {
      if (!visible.current) {
        pending.current = merge(pending.current, change);
        return;
      }
      last.current = Date.now();
      if (change.worktree) setWorkTick((t) => (t ?? 0) + 1);
      if (!change.refs) return;
      void commands
        .refsState(sessionId)
        .catch(() => null)
        .then((state) => {
          if (!force && state !== null && state === seen.current) return;
          // Read before the reload starts, so a change during it is not missed.
          seen.current = state;
          setReload((r) => (r ?? 0) + 1);
        });
    },
    [sessionId],
  );

  /** Makes the next refs change reload even if nothing moved, after a failed load. */
  const forget = useCallback(() => {
    seen.current = null;
  }, []);

  useEffect(() => {
    visible.current = active;
    if (!active) return;
    const change = pending.current;
    pending.current = NOTHING;
    refresh(change);
  }, [active, refresh]);

  // Changes made outside the app (and by its own writes) arrive from the watcher.
  useEffect(() => {
    let timer: number | undefined;
    const flush = () => {
      timer = undefined;
      // Hidden meanwhile: showing the tab refreshes it.
      if (!visible.current) return;
      const change = pending.current;
      pending.current = NOTHING;
      refresh(change);
    };
    const unlisten = events.repoChanged.listen(({ payload }) => {
      if (payload.sessionId !== sessionId) return;
      pending.current = merge(pending.current, payload);
      timer ??= window.setTimeout(flush, Math.max(0, last.current + MIN_GAP_MS - Date.now()));
    });
    return () => {
      clearTimeout(timer);
      void unlisten.then((f) => f());
    };
  }, [sessionId, refresh]);

  return { reload, workTick, refresh, forget };
}
