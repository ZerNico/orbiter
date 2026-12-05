// The topics the server sends (`ServerMsg` `Topic`): each a value in full, then JSON Merge
// Patches (RFC 7386) of it. Applied here so what didn't change keeps its object, and a component
// that reads only it doesn't render again.

import type { AccountView } from "./generated/AccountView.ts";
import type { FleetView } from "./generated/FleetView.ts";

type Json = Record<string, unknown>;

const isObject = (value: unknown): value is Json =>
  typeof value === "object" && value !== null && !Array.isArray(value);

/** `target` with `patch` applied (RFC 7386): a new object along the changed paths, the rest as
 * it was. `null` removes a field; an array or a value replaces what was there. */
export function merge(target: unknown, patch: unknown): unknown {
  if (!isObject(patch)) return patch;
  const out: Json = isObject(target) ? { ...target } : {};
  for (const [key, value] of Object.entries(patch)) {
    if (value === null) delete out[key];
    else out[key] = merge(out[key], value);
  }
  return out;
}

const NONE: AccountView[] = [];

/** The fleet's accounts in their order: `previous` again while every one is the same object. */
export function accountList(fleet: FleetView | undefined, previous: AccountView[]): AccountView[] {
  if (!fleet) return NONE;
  const list = fleet.ids.flatMap((id) => fleet.accounts[id] ?? []);
  const same = list.length === previous.length && list.every((a, i) => a === previous[i]);
  return same ? previous : list;
}
