import { commands } from "../bindings";
import type { CompareSide } from "./repoActions";
import type { Comparison, CommitStats } from "./types";
import { useAsync } from "./useAsync";

export interface Compare {
  from: CompareSide;
  to: CompareSide | null;
  sinceSplit: boolean;
}

export function useComparison(
  id: number,
  compare: Compare | null,
  refsKey: string | null,
  repoKey: string | null,
) {
  const group = compare
    ? JSON.stringify([id, compare.from.rev, compare.to?.rev, compare.sinceSplit])
    : undefined;
  const tick = compare?.to ? refsKey : repoKey;
  const key = group && tick ? group + tick : null;
  const { data, error, loading } = useAsync<Comparison>(
    key,
    () => commands.compare(id, compare!.from.rev, compare!.to?.rev ?? null, compare!.sinceSplit),
    group,
  );
  const statsGroup = data ? JSON.stringify([group, data.base, data.to]) : undefined;
  const stats = useAsync<CommitStats>(
    statsGroup && !loading ? statsGroup + tick : null,
    () => commands.compareStats(id, data!.base, data!.to),
    statsGroup,
  );
  return { data, error, stats: stats.data, statsError: stats.error };
}
