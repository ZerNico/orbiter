// Lists of picks kept as settings or in this browser: ticked maps, favourites, an order.

import type { DragEvent } from "react";

/** `list` with `item` added, or taken out if it's there (a favourite's star). */
export function toggle<T>(list: readonly T[], item: T): T[] {
  return list.includes(item) ? list.filter((x) => x !== item) : [...list, item];
}

/** `list` with `item` in it, last if new, when `on`; else without it. */
export function withItem<T>(list: readonly T[], item: T, on: boolean): T[] {
  const rest = list.filter((x) => x !== item);
  return on ? [...rest, item] : rest;
}

/** `list` with `item` moved to where `before` is (none: the end). */
export function moveBefore<T>(list: readonly T[], item: T, before: T | null): T[] {
  if (item === before) return [...list];
  const rest = list.filter((x) => x !== item);
  const at = before === null ? -1 : rest.indexOf(before);
  return at < 0 ? [...rest, item] : [...rest.slice(0, at), item, ...rest.slice(at)];
}

/** Whether a drag is over the lower half of the row: a drop goes after it. */
export function lowerHalf(e: DragEvent) {
  const box = e.currentTarget.getBoundingClientRect();
  return e.clientY > box.top + box.height / 2;
}
