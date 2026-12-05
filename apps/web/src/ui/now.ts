// A clock for the UI that ticks only while something shows it.

import { useEffect, useState } from "react";

const monotonic = () => performance.now();

/** `clock()`, `performance.now()` unless given, taken again every `every` milliseconds while
 * `active`. A given clock is a function defined once, outside the component. */
export function useNow<T = number>(
  active: boolean,
  every: number,
  clock: () => T = monotonic as () => T,
): T {
  const [now, setNow] = useState(clock);
  useEffect(() => {
    if (!active) return;
    const timer = setInterval(() => setNow(clock), every);
    return () => clearInterval(timer);
  }, [active, every, clock]);
  return now;
}
