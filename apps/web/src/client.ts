// The connection to the server: login over HTTP, then one WebSocket for calls and events.
// State lives here, outside React. Components read the slice they show with a selector hook
// (`useClient(s => s.profiles)`, `useAccount(id)`, `useGame(id)`…) and render again only when
// it changes. The accounts come as topics the socket subscribes to while something shows them.

import { useEffect, useSyncExternalStore } from "react";
import type { AccountGroup } from "./generated/AccountGroup";
import type { AccountView } from "./generated/AccountView";
import type { CaptchaView } from "./generated/CaptchaView";
import type { DetailsView } from "./generated/DetailsView";
import type { NanaView } from "./generated/NanaView";
import type { Call } from "./generated/Call";
import type { ClientMsg } from "./generated/ClientMsg";
import type { FleetEvent } from "./generated/FleetEvent";
import type { FleetView } from "./generated/FleetView";
import type { GameDetails } from "./generated/GameDetails";
import type { GameView } from "./generated/GameView";
import type { Health } from "./generated/Health";
import type { LiveView } from "./generated/LiveView";
import type { LoadoutCatalogue } from "./generated/LoadoutCatalogue";
import type { LoadoutTemplate } from "./generated/LoadoutTemplate";
import type { LoginRequest } from "./generated/LoginRequest";
import type { NamedProfile } from "./generated/NamedProfile";
import type { NamedRotationPlan } from "./generated/NamedRotationPlan";
import type { NamedSchedule } from "./generated/NamedSchedule";
import type { Reply } from "./generated/Reply";
import type { ServerMsg } from "./generated/ServerMsg";
import type { StatsView } from "./generated/StatsView";
import type { QuestView } from "./generated/QuestView";
import type { UpgradeTarget } from "./generated/UpgradeTarget";
import { accountList, merge } from "./topics";
import type { Assert } from "./ui/assert";

export type Connection = "connecting" | "open" | "offline" | "loggedOut";

export type State = {
  connection: Connection;
  /** When the connection to the server was lost (`performance.now()`), until it's back. */
  lostAt: number | null;
  /** When the next try to reach the server starts (`performance.now()`), while one waits. */
  retryAt: number | null;
  /** False until the accounts first arrive; there are none then, not known to be none. */
  loaded: boolean;
  /** The bot profiles, by name. */
  profiles: NamedProfile[];
  /** The schedules, by name, shared by every account. */
  schedules: NamedSchedule[];
  /** Auto Rotation's plans, by name, shared by every account. */
  rotationPlans: NamedRotationPlan[];
  /** The items Auto Upgrade can raise. */
  upgradeTargets: UpgradeTarget[];
  /** Every quest the accounts were shown (no status or progress). */
  quests: QuestView[];
  /** The loadout templates, shared by every account. */
  loadouts: LoadoutTemplate[];
  /** The captcha solver's settings, for every account. */
  captcha: CaptchaView;
  /** NaNaClient's settings, for every account. */
  nana: NanaView;
  /** The account groups, in their order. */
  groups: AccountGroup[];
  /** Each subscribed topic's value, as the server last said: `fleet`, `game:<id>`,
   * `details:<id>`, `catalogue`. */
  topics: Record<string, unknown>;
};

/** The reply to a call is the `Reply` variant with the call's name. */
type ReplyOf<C extends Call> = Extract<Reply, { type: C["type"] }>;

/** Fails to compile if a `Call` variant has no `Reply` variant of the same name. */
export type EveryCallHasAReply = Assert<
  [Exclude<Call["type"], Reply["type"]>] extends [never] ? true : false
>;

const RETRY_MS = 2000;

let state: State = {
  connection: "connecting",
  lostAt: null,
  retryAt: null,
  loaded: false,
  profiles: [],
  schedules: [],
  rotationPlans: [],
  upgradeTargets: [],
  quests: [],
  loadouts: [],
  captcha: { enabled: true, provider: "Manual", hasKey: false, apiUrl: "", manual: false },
  nana: { path: "", hasKey: false, available: false },
  groups: [],
  topics: {},
};
const listeners = new Set<() => void>();
let socket: WebSocket | null = null;
let protocol: number | null = null;
let nextId = 1;
let retry: ReturnType<typeof setTimeout> | null = null;
const pending = new Map<number, { resolve: (reply: Reply) => void; reject: (e: Error) => void }>();

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => void listeners.delete(listener);
}

/** The slice of the state `select` picks; the component renders again only when it changes
 * (`Object.is`), so `select` returns what's in the state, not something made from it. */
export function useClient<T>(select: (state: State) => T): T {
  return useSyncExternalStore(subscribe, () => select(state));
}

const fleetOf = (s: State) => s.topics.fleet as FleetView | undefined;

let accounts: AccountView[] = [];
function accountsOf(s: State): AccountView[] {
  accounts = accountList(fleetOf(s), accounts);
  return accounts;
}

/** Every account in summary, in their order; the list changes when one of them does. */
export function useAccounts(): AccountView[] {
  return useClient(accountsOf);
}

/** The accounts' ids, in their order. */
export function useAccountIds(): string[] {
  return useClient((s) => fleetOf(s)?.ids ?? NO_IDS);
}
const NO_IDS: string[] = [];

/** An account in summary. */
export function useAccount(id: string | undefined): AccountView | undefined {
  return useClient((s) => (id === undefined ? undefined : fleetOf(s)?.accounts[id]));
}

/** An account's game in full, while it's in the game; the socket is sent it while shown. */
export function useGame(id: string | undefined): GameView | undefined {
  useTopic(id && `game:${id}`);
  return useClient((s) => live(s, id)?.game);
}

/** An account's stats in full, while it has any; the socket is sent them while shown. */
export function useStats(id: string | undefined): StatsView | undefined {
  useTopic(id && `game:${id}`);
  return useClient((s) => live(s, id)?.stats);
}

const live = (s: State, id: string | undefined) =>
  id === undefined ? undefined : (s.topics[`game:${id}`] as LiveView | undefined);

/** What only the settings show of an account's game, while it's in the game. */
export function useDetails(id: string | undefined): GameDetails | undefined {
  useTopic(id && `details:${id}`);
  return useClient((s) =>
    id === undefined ? undefined : (s.topics[`details:${id}`] as DetailsView | undefined)?.details,
  );
}

const NO_CATALOGUE: LoadoutCatalogue = {
  hulls: [],
  items: [],
  best: [],
  cpus: [],
  stock: [],
  families: [],
  secondaries: [],
};

/** The hulls and items a loadout template can name; empty until it came. */
export function useCatalogue(): LoadoutCatalogue {
  useTopic("catalogue");
  return useClient((s) => (s.topics.catalogue as LoadoutCatalogue | undefined) ?? NO_CATALOGUE);
}

/** How many components show each topic; the accounts' summaries always. */
const shown = new Map<string, number>([["fleet", 1]]);
/** The topics the socket was last told. */
let subscribed = new Set<string>();

function useTopic(topic: string | undefined) {
  useEffect(() => {
    if (!topic) return;
    shown.set(topic, (shown.get(topic) ?? 0) + 1);
    syncSoon();
    return () => {
      const left = (shown.get(topic) ?? 1) - 1;
      if (left > 0) shown.set(topic, left);
      else shown.delete(topic);
      syncSoon();
    };
  }, [topic]);
}

/** Once the effects of a render ran: a page left for another showing the same account keeps
 * its topics without a round trip. */
let syncing = false;
function syncSoon() {
  if (syncing) return;
  syncing = true;
  queueMicrotask(() => {
    syncing = false;
    sync();
  });
}

/** Tells the socket the topics shown now, if they changed; what's no longer shown is dropped. */
function sync() {
  if (socket?.readyState !== WebSocket.OPEN || protocol === null) return;
  const topics = [...shown.keys()];
  if (topics.length === subscribed.size && topics.every((t) => subscribed.has(t))) return;
  subscribed = new Set(topics);
  const kept = Object.entries(state.topics).filter(([t]) => subscribed.has(t));
  if (kept.length < Object.keys(state.topics).length) update({ topics: Object.fromEntries(kept) });
  call({ type: "Subscribe", topics }).catch(() => {
    // Disconnected: the next socket subscribes again.
  });
}

function update(next: Partial<State>) {
  state = { ...state, ...next };
  notify();
}

/** A render waits for the next frame: what arrived meanwhile shows at once, as it stands. A
 * hidden window draws no frames, and a webview holds its messages back while hidden and hands
 * them over in a burst on return; drawn one by one, the map would replay the minutes missed. */
let notifying = false;
function notify() {
  if (notifying) return;
  notifying = true;
  const flush = () => {
    notifying = false;
    for (const listener of listeners) listener();
  };
  if (typeof requestAnimationFrame === "function") requestAnimationFrame(flush);
  else setTimeout(flush, 0);
}

/** Connects if logged in. A closed socket can't say why it closed, so health tells. */
export async function start() {
  const health = await fetch("/api/health")
    .then((res) => (res.ok ? (res.json() as Promise<Health>) : null))
    .catch(() => null);
  if (health === null) {
    update({ connection: "offline" });
    retryLater();
  } else if (!health.authed) {
    update({ connection: "loggedOut" });
  } else {
    open();
  }
}

function retryLater() {
  retry = setTimeout(() => {
    retry = null;
    update({ retryAt: null });
    void start();
  }, RETRY_MS);
  update({ retryAt: performance.now() + RETRY_MS });
}

/** Tries to reach the server now, instead of when the wait is up. */
export function retryNow() {
  if (retry === null) return;
  clearTimeout(retry);
  retry = null;
  update({ retryAt: null });
  void start();
}

/** Logs in with the password or a login code. Returns whether it worked. */
export async function login(secret: string): Promise<boolean> {
  const body: LoginRequest = { secret };
  const res = await fetch("/api/auth/login", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });
  if (res.ok) await start();
  return res.ok;
}

export function call<C extends Call>(request: C): Promise<ReplyOf<C>> {
  return new Promise((resolve, reject) => {
    if (socket?.readyState !== WebSocket.OPEN) {
      reject(new Error("Not connected"));
      return;
    }
    const id = nextId++;
    pending.set(id, { resolve: resolve as (reply: Reply) => void, reject });
    const message: ClientMsg = { type: "Call", id, call: request };
    socket.send(JSON.stringify(message));
  });
}

function open() {
  update({ connection: "connecting" });
  const scheme = location.protocol === "https:" ? "wss" : "ws";
  const ws = new WebSocket(`${scheme}://${location.host}/api/ws`);
  socket = ws;
  ws.addEventListener("message", (e: MessageEvent<string>) => {
    receive(JSON.parse(e.data) as ServerMsg);
  });
  ws.addEventListener("close", () => {
    socket = null;
    for (const { reject } of pending.values()) reject(new Error("Disconnected"));
    pending.clear();
    update({ connection: "connecting", lostAt: state.lostAt ?? performance.now() });
    retryLater();
  });
}

function receive(message: ServerMsg) {
  switch (message.type) {
    case "Hello":
      // A different protocol after a reconnect means the server was updated: load the new UI.
      if (protocol !== null && protocol !== message.protocol) location.reload();
      protocol = message.protocol;
      update({ connection: "open", lostAt: null });
      // A new socket knows no topics: each comes in full again.
      subscribed = new Set();
      sync();
      break;
    case "Reply":
      pending.get(message.id)?.resolve(message.reply);
      pending.delete(message.id);
      break;
    case "Error":
      if (message.id === 0) console.error("The server couldn't read a message:", message.error);
      pending.get(message.id)?.reject(new Error(message.error.message));
      pending.delete(message.id);
      break;
    case "Fleet":
      fleetEvent(message.event);
      break;
    case "Topic":
      receiveTopic(message.topic, message.full, message.patch);
      break;
  }
}

/** A topic's value, or a patch of it. One dropped meanwhile is left out, as is a patch of what
 * was dropped: the topic comes in full again once shown again. */
function receiveTopic(name: string, full: boolean, patch: unknown) {
  const was = state.topics[name];
  if (!subscribed.has(name) || (!full && was === undefined)) return;
  const value = merge(full ? undefined : was, patch);
  const game = (value as LiveView).game;
  if (name.startsWith("game:") && game && game !== (was as LiveView | undefined)?.game) {
    arrivals.set(game, performance.now());
  }
  update({ topics: { ...state.topics, [name]: value }, loaded: state.loaded || name === "fleet" });
}

/** A settings list replaced. */
function fleetEvent(event: FleetEvent) {
  switch (event.type) {
    case "Profiles":
      return update({ profiles: event.profiles });
    case "Schedules":
      return update({ schedules: event.schedules });
    case "RotationPlans":
      return update({ rotationPlans: event.plans });
    case "Loadouts":
      return update({ loadouts: event.loadouts });
    case "Quests":
      return update({ quests: event.quests });
    case "Captcha":
      return update({ captcha: event.captcha });
    case "Nana":
      return update({ nana: event.nana });
    case "AccountGroups":
      return update({ groups: event.groups });
    case "Snapshot":
      return update({
        profiles: event.profiles,
        schedules: event.schedules,
        rotationPlans: event.rotationPlans,
        upgradeTargets: event.upgradeTargets,
        quests: event.quests,
        loadouts: event.loadouts,
        captcha: event.captcha,
        nana: event.nana,
        groups: event.groups,
      });
  }
}

/** When each game view arrived, so the map can fly things on from there. */
const arrivals = new WeakMap<GameView, number>();

/** When `game` arrived, in `performance.now()` time. */
export function arrivedAt(game: GameView): number {
  return arrivals.get(game) ?? 0;
}
