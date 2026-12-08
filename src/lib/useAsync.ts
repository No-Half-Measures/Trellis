import { useEffect, useState } from "react";
import { errorMessage } from "./format";

interface AsyncState<T> {
  data?: T;
  error?: string;
  loading: boolean;
}

/**
 * Runs `fn` whenever `key` changes and returns its latest result.
 * `key` must encode every input `fn` depends on; `null` skips the call.
 * While a new key loads, data from a previous key with the same `group` is
 * still returned, so refreshes of the same view don't flash empty.
 */
export function useAsync<T>(
  key: string | null,
  fn: () => Promise<T>,
  group?: string,
): AsyncState<T> {
  const [state, setState] = useState<{
    key: string | null;
    group?: string;
    data?: T;
    error?: string;
  }>({ key: null });

  useEffect(() => {
    if (key === null) return;
    let live = true;
    fn().then(
      (data) => live && setState({ key, group, data }),
      (err) => live && setState({ key, group, error: errorMessage(err) }),
    );
    return () => {
      live = false;
    };
    // `key` stands in for fn's inputs, so fn itself is deliberately not a dependency.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);

  const current = key !== null && state.key === key;
  const sameGroup = group !== undefined && state.group === group;
  return {
    data: current || sameGroup ? state.data : undefined,
    error: current ? state.error : undefined,
    loading: key !== null && !current,
  };
}
