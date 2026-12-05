// Edits that build on the last value sent while its saves are under way.

import { useRef } from "react";

/** While saves of a key are under way, an edit builds on the last value sent for it, not on the
 * server's older copy, so quick edits don't undo each other. Counted per key: a save that ends
 * after a switch to another key leaves that key's count alone. */
export function useLatestSave<T>() {
  const sent = useRef(new Map<string, { value: T; pending: number }>());
  return {
    /** What an edit of `key` builds on: the last value sent while saves are under way, else `current`. */
    newest(key: string, current: T): T {
      const last = sent.current.get(key);
      return last && last.pending > 0 ? last.value : current;
    },
    /** Runs `store` for `value`, the newest for `key` until every save of it has ended. */
    send<R>(key: string, value: T, store: () => Promise<R>): Promise<R> {
      const last = sent.current.get(key) ?? { value, pending: 0 };
      sent.current.set(key, last);
      last.value = value;
      last.pending += 1;
      return store().finally(() => {
        last.pending -= 1;
      });
    },
  };
}
