import { useEffect, useRef, useState } from "react";
import { commands } from "../bindings";
import type { CommitStatus } from "./types";

/** How long a commit's CI status is shown before it is asked for again. */
const FRESH_MS = 60 * 1000;

/**
 * Keeps the CI status of `oids` up to date while `active`, and returns every
 * status known by commit. `repo` identifies the hosted repository and account;
 * `null` if there is none.
 */
export function useCommitStatuses(
  sessionId: number,
  repo: string | null,
  active: boolean,
  oids: string[],
): Map<string, CommitStatus> {
  const [known, setKnown] = useState({ repo, statuses: new Map<string, CommitStatus>() });
  const asked = useRef({ repo, times: new Map<string, number>() });
  const wanted = oids.join(" ");

  useEffect(() => {
    if (!repo || !active || !wanted) return;
    if (asked.current.repo !== repo) asked.current = { repo, times: new Map() };
    const { times } = asked.current;
    const load = () => {
      const now = Date.now();
      const stale = wanted.split(" ").filter((o) => now - (times.get(o) ?? 0) >= FRESH_MS);
      if (stale.length === 0) return;
      for (const oid of stale) times.set(oid, now);
      commands.commitStatuses(sessionId, stale).then(
        (found) => {
          if (asked.current.repo !== repo) return;
          setKnown((k) => {
            const statuses = new Map(k.repo === repo ? k.statuses : []);
            for (const oid of stale) statuses.delete(oid);
            for (const status of found) statuses.set(status.oid, status);
            return { repo, statuses };
          });
        },
        // Tried again once stale. The pull request list shows what is wrong.
        () => {},
      );
    };
    load();
    const timer = setInterval(load, FRESH_MS / 4);
    return () => clearInterval(timer);
  }, [sessionId, repo, active, wanted]);

  return known.repo === repo ? known.statuses : NONE;
}

const NONE = new Map<string, CommitStatus>();
