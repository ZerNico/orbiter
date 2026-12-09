import assert from "node:assert/strict";
import { test } from "node:test";
import { profileChanges } from "./profile-changes.ts";

void test("only the settings changed are sent, by their paths", () => {
  const before = {
    autoCpu: { enabled: false, rocket: true },
    npcKiller: { npcs: { "..::{ Boss Sibelon }::..": { radius: 560, kill: true } } },
    maps: [1, 2],
  };
  const after = {
    autoCpu: { enabled: true, rocket: true },
    npcKiller: { npcs: { "..::{ Boss Sibelon }::..": { radius: 570, kill: true } } },
    maps: [1, 2, 3],
  };
  assert.deepEqual(profileChanges(before, after), [
    { path: ["autoCpu", "enabled"], value: true },
    { path: ["npcKiller", "npcs", "..::{ Boss Sibelon }::..", "radius"], value: 570 },
    { path: ["maps"], value: [1, 2, 3] },
  ]);
  assert.deepEqual(profileChanges(before, before), []);
});

void test("a row deleted sets its map whole, a new one is added", () => {
  const before = { npcs: { a: { radius: 1 }, b: { radius: 2 } } };
  assert.deepEqual(profileChanges(before, { npcs: { a: { radius: 1 } } }), [
    { path: ["npcs"], value: { a: { radius: 1 } } },
  ]);
  const added = { npcs: { ...before.npcs, c: { radius: 3 } } };
  assert.deepEqual(profileChanges(before, added), [{ path: ["npcs", "c"], value: { radius: 3 } }]);
});
