import assert from "node:assert/strict";
import { test } from "node:test";
import type { AccountView } from "../generated/AccountView.ts";
import type { GroupView } from "../generated/GroupView.ts";
import type { Pact } from "../generated/Pact.ts";
import { buildGroups } from "./ingame-groups.ts";

const account = (name: string, user: number, group?: GroupView, pact?: Pact) =>
  ({
    id: name,
    name,
    status: "running",
    session: { server: "de2", userId: String(user), mapId: 1, hangars: [] },
    game: { mapName: "3-3", ...(group ? { group } : {}) },
    ...(pact ? { pact } : {}),
  }) as unknown as AccountView;

const member = (id: number, name: string, map = "3-3") => ({ id, name, map, loggedOut: false });

void test("groups merge what each member says, the leader first, and the rest are free", () => {
  const group = (leader: number, members: ReturnType<typeof member>[]) => ({
    leader,
    leading: false,
    maxSize: 8,
    open: false,
    members,
  });
  const accounts = [
    account("Volt", 2, group(1, [member(1, "Licht"), member(9, "Stranger", "3-2")])),
    account("Licht", 1, group(1, [member(2, "Volt"), member(9, "Stranger", "3-2")])),
    account("Amp", 3),
    // Forming: Ohm leads, Amp invited; neither is free.
    account("Ohm", 4, undefined, { keep: false, members: [{ id: 3, name: "Amp" }] }),
    account("Watt", 5),
  ];
  const { cards, free } = buildGroups(accounts);
  assert.deepEqual(
    cards.map((c) => [c.name, c.rows.map((r) => r.name)]),
    [
      ["Licht", ["Licht", "Volt", "Stranger"]],
      ["Ohm", ["Ohm", "Amp"]],
    ],
  );
  assert.equal(cards[0]?.leaderAccount?.name, "Licht");
  assert.equal(cards[0]?.rows[2]?.account, undefined);
  assert.equal(cards[1]?.rows[1]?.invited, true);
  assert.deepEqual(
    free.map((a) => a.name),
    ["Watt"],
  );
});
