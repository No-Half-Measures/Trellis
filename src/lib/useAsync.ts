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
 */
export function useAsync<T>(key: string | null, fn: () => Promise<T>): AsyncState<T> {
  const [state, setState] = useState<{ key: string | null; data?: T; error?: string }>({
    key: null,
  });

  useEffect(() => {
    if (key === null) return;
    let live = true;
    fn().then(
      (data) => live && setState({ key, data }),
      (err) => live && setState({ key, error: errorMessage(err) }),
    );
    return () => {
      live = false;
    };
    // `key` stands in for fn's inputs, so fn itself is deliberately not a dependency.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);

  const current = key !== null && state.key === key;
  return {
    data: current ? state.data : undefined,
    error: current ? state.error : undefined,
    loading: key !== null && !current,
  };
}
