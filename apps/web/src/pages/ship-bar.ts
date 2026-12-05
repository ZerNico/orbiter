// The ship bar's readings under the map. Pure, for the tests (`node --test`).

import type { AmmoView } from "../generated/AmmoView";
import { num } from "../ui/format.ts";

/** Under this many laser rounds the ammo shows as low (the NPC killer switches away from it). */
export const LOW_LASER_AMMO = 100;

/** `356,000 / 356,000`. */
export const ofMax = (value: number, max: number) => `${num(value)} / ${num(max)}`;

/** Laser ammo running out; rockets and the launcher's ammo never show as low. */
export const lowAmmo = (a: AmmoView) =>
  a.item.startsWith("ammunition_laser_") && a.count < LOW_LASER_AMMO;

/** The target's hull left, in whole percent; none before its hull is known. */
export function hullPercent(hull?: number, hullMax?: number): number | null {
  return hull != null && hullMax ? Math.round((hull / hullMax) * 100) : null;
}
