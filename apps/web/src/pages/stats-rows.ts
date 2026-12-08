// The In-Game table's rows: the currencies, the deaths, then what was killed, collected, sold and
// looted, each with a type; and the Favorites tab's order. Pure, for the tests (`node --test`).

import type { StatCount } from "../generated/StatCount";
import type { StatsView } from "../generated/StatsView";
import { matches, words } from "../ui/words.ts";
import { boxName, itemName, npcName } from "../ui/names.ts";

/** A row: its key (what a favourite keeps), name, the game's icon for an item (`item/<loot
 * id>`), type badge, and the columns; `null` where there's nothing to say. */
export type StatRow = {
  key: string;
  name: string;
  icon?: string;
  kind: string;
  init: number | null;
  gained: number;
  used: number;
  perHour: number | null;
  total: number | null;
};

/** The columns (★ and Name always show). */
export const COLUMNS = ["Type", "Init", "Gained", "Used", "Session", "Per hour", "Total"] as const;
export type Column = (typeof COLUMNS)[number];
/** Hidden at first: the inspector is narrow, and the name needs the room. */
export const HIDDEN: Column[] = ["Type", "Init", "Used", "Session", "Total"];

/** An item's type by its loot id. */
export function lootKind(id: string) {
  const has = (...parts: string[]) => parts.some((p) => id.includes(p));
  const starts = (...parts: string[]) => parts.some((p) => id.startsWith(p));
  if (has("_ish-01", "_smb-01")) return "Special";
  if (starts("ammunition_laser_", "ammunition_spool_", "ammunition_slug_")) return "Ammo";
  if (starts("ammunition_rocket", "equipment_weapon_rocketlauncher_")) return "Rockets";
  if (starts("ammunition_mine_")) return "Mine";
  if (starts("ammunition_ggportal_", "equipment_extra_")) return "Cpu";
  if (starts("ammunition_specialammo_", "ammunition_firework_")) return "Special";
  if (starts("tech_")) return "Tech";
  if (starts("drone_formation_")) return "Formation";
  if (starts("ability_")) return "Ability";
  if (starts("equipment_petgear_", "pet_gear_", "resource_fuel_")) return "Pet";
  return "Other";
}

/** So many over `runtime` seconds, per hour; none in the first minute (a wild guess). */
const rate = (n: number, runtime: number) =>
  runtime < 60 ? null : Math.round((n * 3600) / runtime);

/** The Stats tab's rates: per hour (none in the first minute), earned this session and the
 * account's total. */
export function rateRows(stats: StatsView) {
  const rows: [string, StatsView["credits"]][] = [
    ["Credits", stats.credits],
    ["Uridium", stats.uridium],
    ["XP", stats.experience],
    ["Honor", stats.honor],
  ];
  return rows.map(([label, g]) => ({
    label,
    perHour: stats.runtime < 60 ? null : g.perHour,
    earned: g.earned,
    total: g.total ?? null,
  }));
}

/** The In-Game table's rows. */
export function inGameRows(stats: StatsView): StatRow[] {
  const { runtime } = stats;
  const row = (r: Omit<StatRow, "perHour"> & { perHour?: number | null }): StatRow => ({
    ...r,
    perHour: r.perHour === undefined ? rate(r.gained, runtime) : r.perHour,
  });
  const currencies: [string, StatsView["credits"]][] = [
    ["Credits", stats.credits],
    ["Uridium", stats.uridium],
    ["Experience", stats.experience],
    ["Honor", stats.honor],
  ];
  const counts = (rows: StatCount[], kind: string, name: (n: string) => string) =>
    rows.map((r) =>
      row({
        key: `${kind}:${r.name}`,
        name: name(r.name),
        kind,
        init: null,
        gained: r.count,
        used: 0,
        total: null,
      }),
    );
  // An ore gained (collected, received) and used (into the lab, sold, otherwise).
  const ores = new Map<string, { gained: number; used: number }>();
  const add = (rows: StatCount[], side: "gained" | "used") => {
    for (const r of rows) {
      const o = ores.get(r.name) ?? { gained: 0, used: 0 };
      o[side] += r.count;
      ores.set(r.name, o);
    }
  };
  const { collected, received, lab, sold, other } = stats.ores;
  for (const rows of [collected, received]) add(rows, "gained");
  for (const rows of [lab, sold, other]) add(rows, "used");
  return [
    ...currencies.map(([name, g]) =>
      row({
        key: `General:${name}`,
        name,
        kind: "General",
        init: g.total === undefined ? null : g.total - g.earned + g.spent,
        gained: g.earned,
        used: g.spent,
        perHour: runtime < 60 ? null : g.perHour,
        total: g.total ?? null,
      }),
    ),
    row({
      key: "Deaths",
      name: "Deaths",
      kind: "Deaths",
      init: null,
      gained: stats.deaths,
      used: 0,
      total: null,
    }),
    ...counts(stats.kills, "NPC", npcName),
    ...counts(stats.boxes, "Box", boxName),
    ...[...ores].map(([name, o]) =>
      row({ key: `Ore:${name}`, name, kind: "Ore", init: null, ...o, total: null }),
    ),
    ...stats.loot.map((r) =>
      row({
        key: `Loot:${r.name}`,
        name: itemName(r.name),
        icon: `item/${r.name}`,
        kind: lootKind(r.name),
        init: null,
        gained: r.count,
        used: 0,
        total: null,
      }),
    ),
  ];
}

/** The rows whose name or type has every word typed, case aside, of the type picked (none:
 * all types). */
export function filterRows(rows: StatRow[], text: string, kind: string | null) {
  const typed = words(text);
  return rows.filter((r) => {
    if (kind && r.kind !== kind) return false;
    return matches(`${r.name} ${r.kind}`, typed);
  });
}

/** The starred rows, in the favourites' order; a favourite with no row now is left out. */
export function favouriteRows(rows: StatRow[], favourites: string[]) {
  const byKey = new Map(rows.map((r) => [r.key, r]));
  return favourites.flatMap((key) => byKey.get(key) ?? []);
}

/** A column's cell: `–` for nothing, gains with a sign. */
export function cell(row: StatRow, column: Column, format: (n: number) => string): string {
  const n = (v: number | null) => (v === null ? "–" : format(v));
  switch (column) {
    case "Type":
      return row.kind;
    case "Init":
      return n(row.init);
    case "Gained":
      return row.gained ? `+${format(row.gained)}` : "–";
    case "Used":
      return row.used ? `-${format(row.used)}` : "–";
    case "Session": {
      const net = row.gained - row.used;
      return net > 0 ? `+${format(net)}` : net < 0 ? `-${format(-net)}` : "–";
    }
    case "Per hour":
      return n(row.perHour);
    case "Total":
      return n(row.total);
  }
}

/** The death replay saved for a death at `at` (unix ms), if any: saved once the kill screen
 * came, within a minute. */
export function replayFor(saved: number[], at: number) {
  const s = at / 1000;
  return saved.find((t) => t >= s - 5 && t <= s + 60);
}
