// The safe places of a map: when the safety may run to each, and when it jumps through a portal.
// Places come from the map the account is on; only changed ones are kept, per map.

import type { MapPlace } from "../generated/MapPlace";
import type { Profile } from "../generated/Profile";
import type { SafetyPlace } from "../generated/SafetyPlace";
import { Choice, type Save, TableHead } from "./fields";
import { capitalize } from "../ui/names";

const RUN_MODES = ["always", "enemyFleeOnly", "repairOnly", "refresh", "never"];
const JUMP_MODES = ["never", "escaping", "fleeing", "repairing", "always", "alwaysOtherSide"];

/** The modes' names: `enemyFleeOnly` → "Enemy flee only". */
const modeName = (mode: string) => capitalize(mode.replace(/[A-Z]/g, (c) => ` ${c.toLowerCase()}`));

const KIND_NAME = { portal: "Portal", cbs: "Battle station", base: "Station" } as const;

/** The same place: of a kind, within 100. */
const same = (a: SafetyPlace, b: SafetyPlace) =>
  a.kind === b.kind && Math.abs(a.x - b.x) < 100 && Math.abs(a.y - b.y) < 100;

/** The map's places as the safety sees them: those around with the changes on top, then the
 * changed ones not around. */
export function placesOf(profile: Profile, map: number, around: MapPlace[]): MapPlace[] {
  const set = profile.safetyPlaces[map] ?? [];
  const live = around.map((p) => {
    const changed = set.find((s) => same(s, p));
    return changed ? { ...p, runMode: changed.runMode, jumpMode: changed.jumpMode } : p;
  });
  const away = set
    .filter((s) => !around.some((p) => same(s, p)))
    .map((s) => ({ ...s, name: KIND_NAME[s.kind] }));
  return [...live, ...away];
}

export function SafetyPlaces({
  profile,
  map,
  around,
  save,
}: {
  profile: Profile;
  map: number;
  /** The map's places with their defaults, when the account is on it. */
  around: MapPlace[];
  save: Save;
}) {
  const places = placesOf(profile, map, around);

  function change(place: MapPlace, next: Partial<SafetyPlace>) {
    const { name: _, ...edited } = { ...place, ...next };
    const fallback = around.find((p) => same(p, edited));
    const isDefault = fallback?.runMode === edited.runMode && fallback.jumpMode === edited.jumpMode;
    save((p) => {
      const rest = (p.safetyPlaces[map] ?? []).filter((s) => !same(s, edited));
      const list = isDefault ? rest : [...rest, edited];
      return { ...p, safetyPlaces: { ...p.safetyPlaces, [map]: list } };
    });
  }

  if (places.length === 0) {
    return <p className="text-xs text-muted">Places show once the account is on this map.</p>;
  }
  return (
    <table className="w-full text-left">
      <TableHead columns={["Place", "Position", "Use condition", "Portal - Jump condition"]} />
      <tbody>
        {places
          .toSorted((a, b) => a.kind.localeCompare(b.kind) || a.name.localeCompare(b.name))
          .map((place) => (
            <tr key={`${place.kind}/${place.x}/${place.y}`} className="border-b border-line/60">
              <td className="py-1 pr-2">{place.name}</td>
              <td className="py-1 pr-2 text-muted tabular-nums">
                {place.x}, {place.y}
              </td>
              <td className="py-1 pr-2">
                <Choice
                  compact
                  label={`${place.name} use condition`}
                  value={place.runMode}
                  options={RUN_MODES}
                  name={modeName}
                  onChange={(v) => v && change(place, { runMode: v as SafetyPlace["runMode"] })}
                />
              </td>
              <td className="py-1">
                {place.kind === "portal" && (
                  <Choice
                    compact
                    label={`${place.name} jump condition`}
                    value={place.jumpMode}
                    options={JUMP_MODES}
                    name={modeName}
                    onChange={(v) => v && change(place, { jumpMode: v as SafetyPlace["jumpMode"] })}
                  />
                )}
              </td>
            </tr>
          ))}
      </tbody>
    </table>
  );
}
