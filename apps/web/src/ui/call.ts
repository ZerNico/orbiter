// A server answer a component shows: asked when its inputs change, and again every so often.

import { useEffect, useState, type DependencyList } from "react";

/** What `load` answers, asked again when `deps` change and every `every` ms if given. The last
 * answer stays until the next comes; `error` is the last ask's failure, if it failed. An answer
 * that comes after newer inputs or after unmounting is dropped. `load` returns undefined when
 * there's nothing to ask (no account yet). */
export function useCall<T>(
  load: () => Promise<T> | undefined,
  deps: DependencyList,
  every?: number,
): { data: T | undefined; error: unknown } {
  const [state, setState] = useState<{ data: T | undefined; error: unknown }>({
    data: undefined,
    error: undefined,
  });
  useEffect(() => {
    let live = true;
    const ask = () =>
      load()?.then(
        (data) => live && setState({ data, error: undefined }),
        (error: unknown) => live && setState((s) => ({ ...s, error })),
      );
    void ask();
    const timer = every === undefined ? undefined : setInterval(() => void ask(), every);
    return () => {
      live = false;
      clearInterval(timer);
    };
    // oxlint-disable-next-line react-hooks/exhaustive-deps -- the caller's inputs are `deps`
  }, deps);
  return state;
}
