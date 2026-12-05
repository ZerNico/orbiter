// The connection to the server: login over HTTP, then one WebSocket for calls and events.
// State lives here, outside React; components read it with `useClient()`.

import { useSyncExternalStore } from "react";
import type { AccountGroup } from "./generated/AccountGroup";
import type { AccountView } from "./generated/AccountView";
import type { CaptchaView } from "./generated/CaptchaView";
import type { NanaView } from "./generated/NanaView";
import type { Call } from "./generated/Call";
import type { ClientMsg } from "./generated/ClientMsg";
import type { FleetEvent } from "./generated/FleetEvent";
import type { GameView } from "./generated/GameView";
import type { Health } from "./generated/Health";
import type { LoadoutCatalogue } from "./generated/LoadoutCatalogue";
import type { LoadoutTemplate } from "./generated/LoadoutTemplate";
import type { LoginRequest } from "./generated/LoginRequest";
import type { NamedProfile } from "./generated/NamedProfile";
import type { NamedRotationPlan } from "./generated/NamedRotationPlan";
import type { NamedSchedule } from "./generated/NamedSchedule";
import type { Reply } from "./generated/Reply";
import type { ServerMsg } from "./generated/ServerMsg";
import type { QuestView } from "./generated/QuestView";
import type { UpgradeTarget } from "./generated/UpgradeTarget";
import type { Assert } from "./ui/assert";

export type Connection = "connecting" | "open" | "offline" | "loggedOut";

type State = {
  connection: Connection;
  /** When the connection to the server was lost (`performance.now()`), until it's back. */
  lostAt: number | null;
  /** When the next try to reach the server starts (`performance.now()`), while one waits. */
  retryAt: number | null;
  /** False until the first snapshot arrives; `accounts` is empty then, not known to be empty. */
  loaded: boolean;
  accounts: AccountView[];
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
  /** The hulls and items a template can name. */
  loadoutCatalogue: LoadoutCatalogue;
  /** The captcha solver's settings, for every account. */
  captcha: CaptchaView;
  /** NaNaClient's settings, for every account. */
  nana: NanaView;
  /** The account groups, in their order. */
  groups: AccountGroup[];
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
  accounts: [],
  profiles: [],
  schedules: [],
  rotationPlans: [],
  upgradeTargets: [],
  quests: [],
  loadouts: [],
  loadoutCatalogue: {
    hulls: [],
    items: [],
    best: [],
    cpus: [],
    stock: [],
    families: [],
    secondaries: [],
  },
  captcha: { enabled: true, provider: "Manual", hasKey: false, manual: false },
  nana: { path: "", hasKey: false, available: false },
  groups: [],
};
const listeners = new Set<() => void>();
let socket: WebSocket | null = null;
let protocol: number | null = null;
let nextId = 1;
let retry: ReturnType<typeof setTimeout> | null = null;
const pending = new Map<number, { resolve: (reply: Reply) => void; reject: (e: Error) => void }>();

export function useClient(): State {
  return useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    () => state,
  );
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
  }
}

/** A fleet event: a settings list replaced, or the accounts changed. */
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
      update({
        profiles: event.profiles,
        schedules: event.schedules,
        rotationPlans: event.rotationPlans,
        upgradeTargets: event.upgradeTargets,
        quests: event.quests,
        loadouts: event.loadouts,
        loadoutCatalogue: event.loadoutCatalogue,
        captcha: event.captcha,
        nana: event.nana,
        groups: event.groups,
      });
      break;
    case "Upserted":
    case "Removed":
    case "AccountOrder":
      break;
  }
  const accounts = applyFleet(state.accounts, event);
  const now = performance.now();
  for (const account of accounts) {
    if (account.game && !arrivals.has(account.game)) arrivals.set(account.game, now);
  }
  update({ loaded: true, accounts });
}

/** When each game view arrived, so the map can fly things on from there. */
const arrivals = new WeakMap<GameView, number>();

/** When `game` arrived, in `performance.now()` time. */
export function arrivedAt(game: GameView): number {
  return arrivals.get(game) ?? 0;
}

function applyFleet(
  accounts: AccountView[],
  event: Extract<FleetEvent, { type: "Snapshot" | "Upserted" | "Removed" | "AccountOrder" }>,
): AccountView[] {
  switch (event.type) {
    case "Snapshot":
      return event.accounts;
    case "Upserted": {
      const { account } = event;
      return accounts.some((a) => a.id === account.id)
        ? accounts.map((a) => (a.id === account.id ? account : a))
        : [...accounts, account];
    }
    case "Removed":
      return accounts.filter((a) => a.id !== event.id);
    case "AccountOrder": {
      const at = new Map(event.ids.map((id, i) => [id, i]));
      return accounts.toSorted((a, b) => (at.get(a.id) ?? 0) - (at.get(b.id) ?? 0));
    }
  }
}
