// The in-game groups of one game server's accounts, as the Fleet's In-game groups shows them:
// merged from what each account says of its group, and the groups the fleet is forming.

import type { AccountView } from "../generated/AccountView";

/** A member: its user id, name, map (empty: not known), logged out or not, the fleet's account
 * if it's one, and invited but not in yet. */
export type Row = {
  id: number;
  name: string;
  map: string;
  away: boolean;
  account?: AccountView;
  invited?: boolean;
};

/** A group: its leader's user id and name, the fleet's account leading it, the leader first. */
export type Card = { leader: number; name: string; leaderAccount?: AccountView; rows: Row[] };

/** In the game, its hero there. */
export const inGame = (a: AccountView) =>
  a.session !== undefined &&
  a.game !== undefined &&
  (a.status === "online" || a.status === "running");

export const userId = (a: AccountView) => Number(a.session?.userId);

/** One of the fleet's accounts as a member. */
const own = (a: AccountView): Row => ({
  id: userId(a),
  name: a.name,
  map: a.game?.mapName ?? "",
  away: false,
  account: a,
});

/** The groups of `accounts` (all on one server, in the game), by leader name, and the accounts in
 * none and not on their way into one. */
export function buildGroups(accounts: AccountView[]): { cards: Card[]; free: AccountView[] } {
  const ours = new Map(accounts.map((a) => [userId(a), a]));
  const cards = new Map<number, Card>();
  const card = (leader: number) => {
    let c = cards.get(leader);
    if (!c) {
      c = { leader, name: "", rows: [] };
      cards.set(leader, c);
    }
    return c;
  };
  const add = (c: Card, row: Row) => {
    if (!c.rows.some((r) => r.id === row.id)) c.rows.push(row);
  };
  for (const a of accounts) {
    const group = a.game?.group;
    if (!group) continue;
    const c = card(group.leader);
    add(c, own(a));
    for (const m of group.members) {
      const mine = ours.get(m.id);
      add(c, mine ? own(mine) : { id: m.id, name: m.name, map: m.map, away: m.loggedOut });
    }
  }
  // The groups being formed: their leader, and those not in yet as invited.
  for (const a of accounts) {
    const me = userId(a);
    const group = a.game?.group;
    if (!a.pact || (group && group.leader !== me)) continue;
    const c = card(me);
    add(c, own(a));
    for (const m of a.pact.members) {
      const mine = ours.get(m.id);
      add(c, {
        id: m.id,
        name: mine?.name ?? (m.name || String(m.id)),
        map: "",
        away: true,
        invited: true,
        ...(mine ? { account: mine } : {}),
      });
    }
  }
  for (const c of cards.values()) {
    const leader = ours.get(c.leader);
    if (leader) c.leaderAccount = leader;
    c.rows.sort((x, y) => Number(y.id === c.leader) - Number(x.id === c.leader));
    c.name = c.rows.find((r) => r.id === c.leader)?.name ?? String(c.leader);
  }
  const taken = new Set([...cards.values()].flatMap((c) => c.rows.map((r) => r.id)));
  return {
    cards: [...cards.values()].toSorted((x, y) => x.name.localeCompare(y.name)),
    free: accounts.filter((a) => !taken.has(userId(a))),
  };
}
