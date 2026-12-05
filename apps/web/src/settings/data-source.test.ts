import assert from "node:assert/strict";
import { test } from "node:test";
import type { AccountView } from "../generated/AccountView.ts";
import { dataSource } from "./data-source.ts";

const account = (id: string, profile: string, status: string) =>
  ({ id, name: id, profile, status }) as unknown as AccountView;

void test("game data comes from a live account that runs the profile", () => {
  const a = account("a", "Leveling", "running");
  const b = account("b", "Auction", "running");
  const c = account("c", "Auction", "offline");
  // None open (the fleet page): b runs the profile.
  assert.equal(dataSource([a, c, b], undefined, "Auction")?.id, "b");
  // The open account runs it: that one.
  const b2 = account("b2", "Auction", "online");
  assert.equal(dataSource([b, b2], b2, "Auction")?.id, "b2");
  // The open one runs another profile: still the profile's.
  assert.equal(dataSource([a, b], a, "Auction")?.id, "b");
  // Nobody runs it: the open one, else any live one.
  assert.equal(dataSource([a, c], a, "Auction")?.id, "a");
  assert.equal(dataSource([c, a], undefined, "Auction")?.id, "a");
});
