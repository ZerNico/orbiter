import assert from "node:assert/strict";
import { test } from "node:test";
import type { Profile } from "../generated/Profile.ts";
import { dropTag, tagUses } from "./player-tags.ts";

// Only the parts the tags touch.
const profile = {
  playerTags: [
    { name: "Group", color: "#e53935" },
    { name: "Foes", color: "#1e88e5" },
  ],
  players: {
    "1": { username: "A", clan: "", tags: ["Group", "Foes"] },
  },
  playerLookups: [{ name: "B", tags: ["Group"], attempts: 0, error: null }],
  group: { inviteTag: "Group", acceptTag: "Group" },
  behaviours: { groupManager: { leaderTag: null } },
  running: { enemyTag: "Foes" },
  pvp: { targeting: { whitelistTag: "Group" } },
} as unknown as Profile;

void test("a tag's uses are found wherever a setting names it", () => {
  assert.deepEqual(
    [...tagUses(profile)],
    [
      ["Group", ["Group invite", "Group accept", "PvP: never attacked"]],
      ["Foes", ["Run from"]],
    ],
  );
});

void test("a dropped tag is gone from players, lookups and every setting", () => {
  const p = dropTag(profile, "Group") as unknown as typeof profile & {
    group: { inviteTag: string | null; acceptTag: string | null };
    running: { enemyTag: string | null };
  };
  assert.deepEqual(
    p.playerTags.map((t) => t.name),
    ["Foes"],
  );
  assert.deepEqual(p.players[1]?.tags, ["Foes"]);
  assert.deepEqual(p.playerLookups[0]?.tags, []);
  assert.equal(p.group.inviteTag, null);
  assert.equal(p.group.acceptTag, null);
  assert.equal(p.running.enemyTag, "Foes");
});
