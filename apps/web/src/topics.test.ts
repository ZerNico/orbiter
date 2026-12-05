import assert from "node:assert/strict";
import test from "node:test";
import type { AccountView } from "./generated/AccountView.ts";
import type { FleetView } from "./generated/FleetView.ts";
import { accountList, merge } from "./topics.ts";

void test("a patch changes what it names and keeps the rest's objects", () => {
  const ships = { 1: { x: 0, y: 0 }, 2: { x: 5, y: 5 } };
  const recipes = ["a", "b"];
  const game = { x: 1, ships, recipes, target: { x: 9, y: 9 } };
  const next = merge(game, { x: 2, ships: { 1: { x: 3 } }, target: null }) as typeof game;
  assert.deepEqual(next, { x: 2, ships: { 1: { x: 3, y: 0 }, 2: { x: 5, y: 5 } }, recipes });
  assert.equal(next.recipes, recipes, "untouched: the same array");
  assert.equal(next.ships[2], ships[2], "a ship that didn't move: the same object");
  assert.notEqual(next.ships, ships);
  assert.deepEqual(game.ships[1], { x: 0, y: 0 }, "the old value stays as it was");
});

void test("a full value comes whole, without nulls; an array is replaced", () => {
  assert.deepEqual(merge(undefined, { a: 1, b: { c: null, d: 2 } }), { a: 1, b: { d: 2 } });
  assert.deepEqual(merge({ list: [1, 2, 3] }, { list: [4] }), { list: [4] });
  assert.equal(merge({ a: 1 }, 5), 5);
});

const account = (id: string, name = id) => ({ id, name }) as AccountView;

void test("the account list stays the same array while no account changed", () => {
  const a = account("a");
  const b = account("b");
  const fleet: FleetView = { ids: ["b", "a"], accounts: { a, b } };
  const first = accountList(fleet, []);
  assert.deepEqual(first, [b, a]);
  const same = accountList({ ...fleet, accounts: { ...fleet.accounts } }, first);
  assert.equal(same, first);
  const renamed = account("a", "A");
  const next = accountList({ ids: fleet.ids, accounts: { a: renamed, b } }, first);
  assert.notEqual(next, first);
  assert.equal(next[0], b);
  assert.equal(accountList(undefined, first).length, 0);
});
