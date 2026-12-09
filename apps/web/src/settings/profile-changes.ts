import type { ProfileSet } from "../generated/ProfileSet";

type Plain = Record<string, unknown>;

const plain = (v: unknown): v is Plain => typeof v === "object" && v !== null && !Array.isArray(v);

/**
 * The settings that differ from `before` in `after`, each by its path, for PatchProfile: only
 * those are saved, so another tab's or a script's change to other settings isn't undone by an
 * older copy here. A list is set whole, and so is an object a key went missing from (a row
 * deleted); the profile itself always has the same keys.
 */
export function profileChanges(before: unknown, after: unknown, path: string[] = []): ProfileSet[] {
  if (JSON.stringify(before) === JSON.stringify(after)) return [];
  const whole = [{ path, value: after }];
  if (!plain(before) || !plain(after)) return whole;
  if (path.length > 0 && Object.keys(before).some((k) => !(k in after))) return whole;
  return Object.keys(after).flatMap((k) => profileChanges(before[k], after[k], [...path, k]));
}
