// Which settings name a player tag: every `…Tag` field of the profile, wherever it is.

import type { Profile } from "../generated/Profile";

/** What a tag does, by the field naming it. */
const USES: Record<string, string> = {
  inviteTag: "Group invite",
  acceptTag: "Group accept",
  leaderTag: "Group leader",
  enemyTag: "Run from",
  whitelistTag: "PvP: never attacked",
  blacklistTag: "PvP: focus",
  trainLeaderTag: "PvP: train leader",
  citadelPriorityTag: "PvP: Citadel first",
  playerTag: "Trainwreck master",
  playersTag: "Push quest",
};

/** Each tag named somewhere, and what for (each use once, in a fixed order). */
export function tagUses(profile: Profile): Map<string, string[]> {
  const uses = new Map<string, Set<string>>();
  walk(profile, (key, value) => {
    const use = USES[key];
    if (use && typeof value === "string") {
      uses.set(value, (uses.get(value) ?? new Set()).add(use));
    }
  });
  const order = Object.values(USES);
  return new Map([...uses].map(([tag, set]) => [tag, order.filter((u) => set.has(u))] as const));
}

/** The profile with `tag` gone: from the tag list, every player, and every setting naming it. */
export function dropTag(profile: Profile, tag: string): Profile {
  const cleared = clear(profile, tag) as Profile;
  return {
    ...cleared,
    playerTags: cleared.playerTags.filter((t) => t.name !== tag),
    players: Object.fromEntries(
      Object.entries(cleared.players).map(([id, p]) => [
        id,
        p && { ...p, tags: p.tags.filter((t) => t !== tag) },
      ]),
    ),
    playerLookups: cleared.playerLookups.map((l) => ({
      ...l,
      tags: l.tags.filter((t) => t !== tag),
    })),
  };
}

function walk(value: unknown, visit: (key: string, value: unknown) => void) {
  if (Array.isArray(value)) {
    for (const v of value) walk(v, visit);
  } else if (value && typeof value === "object") {
    for (const [k, v] of Object.entries(value)) {
      visit(k, v);
      walk(v, visit);
    }
  }
}

/** A copy with every tag field naming `tag` unset. */
function clear(value: unknown, tag: string): unknown {
  if (Array.isArray(value)) return value.map((v) => clear(v, tag));
  if (!value || typeof value !== "object") return value;
  return Object.fromEntries(
    Object.entries(value).map(([k, v]) => [k, k in USES && v === tag ? null : clear(v, tag)]),
  );
}
