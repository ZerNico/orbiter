import assert from "node:assert/strict";
import { test } from "node:test";
import type { StatsView } from "../generated/StatsView.ts";
import {
  cell,
  favouriteRows,
  filterRows,
  inGameRows,
  lootKind,
  rateRows,
  replayFor,
} from "./stats-rows.ts";
import { moveBefore, withItem } from "../ui/list.ts";

const gain = (earned: number, spent: number, total?: number) => ({
  earned,
  spent,
  perHour: earned * 2,
  ...(total === undefined ? {} : { total }),
});

const stats: StatsView = {
  runtime: 1800,
  credits: gain(1000, 200, 5800),
  uridium: gain(50, 0),
  experience: gain(0, 0),
  honor: gain(0, 0),
  deaths: 2,
  kills: [{ name: "-=[ Streuner ]=-", count: 12 }],
  boxes: [{ name: "BONUS_BOX", count: 3 }],
  ores: {
    collected: [{ name: "Prometium", count: 30 }],
    received: [{ name: "Prometium", count: 10 }],
    lab: [{ name: "Prometium", count: 20 }],
    sold: [
      { name: "Prometium", count: 10 },
      { name: "Endurium", count: 5 },
    ],
    other: [],
  },
  loot: [{ name: "ammunition_laser_mcb-50", count: 30 }],
  resources: [],
  deathList: [],
  gateRuns: [],
  eventRewards: [],
};

void test("the rows: currencies with their start, deaths, then the counts with types", () => {
  const rows = inGameRows(stats);
  const credits = rows[0];
  assert.deepEqual(credits, {
    key: "General:Credits",
    name: "Credits",
    kind: "General",
    init: 5000,
    gained: 1000,
    used: 200,
    perHour: 2000,
    total: 5800,
  });
  assert.equal(rows[1]?.init, null, "no total, no start");
  const by = (key: string) => rows.find((r) => r.key === key);
  assert.equal(by("Deaths")?.gained, 2);
  assert.equal(by("NPC:-=[ Streuner ]=-")?.name, "Streuner");
  assert.equal(by("NPC:-=[ Streuner ]=-")?.perHour, 24);
  assert.equal(by("Box:BONUS_BOX")?.name, "Bonus box");
  assert.deepEqual([by("Ore:Prometium")?.gained, by("Ore:Prometium")?.used], [40, 30]);
  assert.deepEqual([by("Ore:Endurium")?.gained, by("Ore:Endurium")?.used], [0, 5]);
  const mcb = by("Loot:ammunition_laser_mcb-50");
  assert.deepEqual(
    [mcb?.name, mcb?.kind, mcb?.icon],
    ["MCB-50", "Ammo", "item/ammunition_laser_mcb-50"],
  );
});

void test("no rate in the first minute", () => {
  const rows = inGameRows({ ...stats, runtime: 30 });
  assert.ok(rows.every((r) => r.perHour === null));
});

void test("types by loot id", () => {
  assert.equal(lootKind("ammunition_laser_ucb-100"), "Ammo");
  assert.equal(lootKind("ammunition_rocket_plt-2026"), "Rockets");
  assert.equal(lootKind("ammunition_specialammo_emp-01"), "Special");
  assert.equal(lootKind("ammunition_mine_smb-01"), "Special");
  assert.equal(lootKind("ammunition_mine_acm-01"), "Mine");
  assert.equal(lootKind("equipment_extra_cpu_cl04k-xs"), "Cpu");
  assert.equal(lootKind("resource_fuel_pet"), "Pet");
  assert.equal(lootKind("something"), "Other");
});

void test("search: every word in the name or type, of the type picked", () => {
  const rows = inGameRows(stats);
  assert.deepEqual(
    filterRows(rows, "prom", null).map((r) => r.key),
    ["Ore:Prometium"],
  );
  assert.deepEqual(
    filterRows(rows, "", "Ammo").map((r) => r.key),
    ["Loot:ammunition_laser_mcb-50"],
  );
  assert.equal(filterRows(rows, "ore end", null).length, 1);
});

void test("favourites keep their order; starring adds last, moving puts before", () => {
  let favs = withItem<string>([], "Deaths", true);
  favs = withItem(favs, "General:Credits", true);
  favs = withItem(favs, "Gone", true);
  assert.deepEqual(
    favouriteRows(inGameRows(stats), favs).map((r) => r.key),
    ["Deaths", "General:Credits"],
  );
  assert.deepEqual(moveBefore(favs, "General:Credits", "Deaths"), [
    "General:Credits",
    "Deaths",
    "Gone",
  ]);
  assert.deepEqual(moveBefore(favs, "Deaths", null), ["General:Credits", "Gone", "Deaths"]);
  assert.deepEqual(withItem(favs, "Deaths", false), ["General:Credits", "Gone"]);
});

void test("cells", () => {
  const [credits] = inGameRows(stats);
  const f = String;
  assert.ok(credits);
  assert.equal(cell(credits, "Gained", f), "+1000");
  assert.equal(cell(credits, "Used", f), "-200");
  assert.equal(cell(credits, "Session", f), "+800");
  assert.equal(cell({ ...credits, init: null }, "Init", f), "–");
});

void test("a death's replay is the one saved within a minute after", () => {
  assert.equal(replayFor([1000, 1100], 1_095_000), 1100);
  assert.equal(replayFor([1000], 900_000), undefined);
});

void test("the rates: per hour none in the first minute, the account's total when known", () => {
  assert.deepEqual(rateRows(stats)[0], {
    label: "Credits",
    perHour: 2000,
    earned: 1000,
    total: 5800,
  });
  assert.equal(rateRows(stats)[1]?.total, null);
  assert.equal(rateRows({ ...stats, runtime: 59 })[0]?.perHour, null);
});
