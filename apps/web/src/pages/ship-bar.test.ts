import assert from "node:assert/strict";
import { test } from "node:test";
import { hullPercent, lowAmmo, ofMax } from "./ship-bar.ts";

void test("meters read in full, thousands grouped", () => {
  assert.equal(ofMax(356_000, 356_000), "356,000 / 356,000");
  assert.equal(ofMax(112, 2000), "112 / 2,000");
});

const ammo = (item: string, count: number) => ({ item, count, selected: true });

void test("only laser ammo under 100 is low", () => {
  assert.equal(lowAmmo(ammo("ammunition_laser_lcb-10", 3)), true);
  assert.equal(lowAmmo(ammo("ammunition_laser_lcb-10", 100)), false);
  assert.equal(lowAmmo(ammo("ammunition_rocket_plt-2026", 3)), false);
});

void test("the target's hull in whole percent, once known", () => {
  assert.equal(hullPercent(3903, 6000), 65);
  assert.equal(hullPercent(undefined, 6000), null);
  assert.equal(hullPercent(0, 0), null);
});
