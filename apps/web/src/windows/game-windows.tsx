// The In-Game Windows window: the game's windows on the left (searchable, the favourites first, a
// badge where something waits: green ready, blue a timer), the chosen one on the right under a
// header of one fixed height (its title, how the account stands, the game's panel, how old its data
// is, its page-wide buttons). Each page reads the window from the account's game once a second
// while it shows; the server asks the game for the page's data on opening and as it goes stale.
// Its buttons do what the game client's would, once. Offline, the last page read stays, dimmed,
// with its age. Open it with `gameWindows.open({ payload })`: the account, and
// the window to show, if any.

import { AlertDialog, createConfirm } from "@ui-sdk/react/alert-dialog";
import { Button as BaseButton } from "@ui-sdk/react/button";
import {
  createDialogController,
  Dialog,
  DialogBackdrop,
  DialogContent,
} from "@ui-sdk/react/dialog";
import { Input } from "@ui-sdk/react/input";
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectGroupLabel,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@ui-sdk/react/select";
import { ArrowUpRightIcon, ChevronDownIcon, SearchIcon, StarIcon } from "lucide-react";
import { Fragment, useEffect, useRef, useState } from "react";
import { toast } from "@ui-sdk/react/toast";
import { call, useAccount, useAccountIds } from "../client";
import type { Act } from "../generated/Act";
import type { AccountView } from "../generated/AccountView";
import type { Badge } from "../generated/Badge";
import type { FieldValue } from "../generated/FieldValue";
import type { GameWindow } from "../generated/GameWindow";
import type { WindowPage } from "../generated/WindowPage";
import type { WindowView } from "../generated/WindowView";
import { ConfirmBody, ConfirmContent, DialogHeader } from "../ui/dialog";
import {
  backdrop,
  inputBase,
  popupItem,
  sectionLabel,
  selectPopup,
  selectTrigger,
  windowFrame,
} from "../ui/styles";
import { Tag, CountBadge, MoneyText } from "../ui/game-page";
import { toggle } from "../ui/list";
import { useStored } from "../ui/stored";
import { matches, words } from "../ui/words";
import {
  ActWithInputs,
  ConfirmKeyDialog,
  FormEdits,
  formValues,
  PageBody,
  PageStatus,
  RefreshButton,
  Segments,
  type Runner,
} from "./window-page";
import { attempt } from "../ui/attempt";
import { since } from "../ui/format";
import { useCall } from "../ui/call";
import { Picker } from "../ui/select";

export const gameWindows = createDialogController<{ id?: string; window?: GameWindow }>();

/** The windows by what they're for, and words a search finds them by (columns, buttons). */
export const WINDOWS: { id: GameWindow; label: string; group: string; keywords: string }[] = [
  { id: "equipment", label: "Equipment", group: "Ship", keywords: "fit config drones lasers" },
  { id: "hangar", label: "Hangar", group: "Ship", keywords: "ships switch roster" },
  { id: "pet", label: "P.E.T.", group: "Ship", keywords: "pet gear fuel launch repair" },
  { id: "heroItems", label: "Hero Items", group: "Ship", keywords: "item bar use" },
  { id: "inventory", label: "Inventory", group: "Ship", keywords: "items booty keys" },
  { id: "boosters", label: "Boosters", group: "Ship", keywords: "running time left" },
  {
    id: "galaxyGates",
    label: "Galaxy Gates",
    group: "Progress",
    keywords: "gg spin place life parts",
  },
  { id: "assembly", label: "Assembly", group: "Progress", keywords: "recipes build collect cost" },
  {
    id: "assemblyUpgrade",
    label: "Assembly: Upgrade",
    group: "Progress",
    keywords: "upgrade level copies",
  },
  { id: "quests", label: "Quests", group: "Progress", keywords: "quest giver conditions accept" },
  { id: "urgentQuest", label: "Urgent quest", group: "Progress", keywords: "objectives accept" },
  { id: "skylab", label: "Skylab", group: "Progress", keywords: "modules upgrade robots" },
  { id: "nova", label: "N.O.V.A.", group: "Progress", keywords: "nova captains perks energy" },
  {
    id: "dispatch",
    label: "Dispatch",
    group: "Progress",
    keywords: "retrievers slots send collect instant",
  },
  { id: "gateDispatch", label: "Gate Dispatch", group: "Progress", keywords: "ggeu send collect" },
  { id: "shop", label: "Shop", group: "Market", keywords: "buy tab list" },
  { id: "darkShop", label: "DarkShop", group: "Market", keywords: "payment real money" },
  { id: "auction", label: "Auction", group: "Market", keywords: "bid lots hour day week" },
  { id: "vouchers", label: "Vouchers", group: "Market", keywords: "redeemed code" },
  { id: "warp", label: "Warp", group: "Market", keywords: "ships offer warp in" },
  { id: "clan", label: "General Info", group: "Clan", keywords: "clan leader tax ranking" },
  { id: "clanMembers", label: "Members", group: "Clan", keywords: "clan kick payout credits" },
  {
    id: "clanApplications",
    label: "Applications",
    group: "Clan",
    keywords: "clan accept remove apply",
  },
  { id: "clanDiplomacy", label: "Diplomacy", group: "Clan", keywords: "clan ally nap war news" },
  { id: "clanBases", label: "Bases", group: "Clan", keywords: "clan stations deflector bonus" },
  { id: "clanBasesLogs", label: "Bases Logs", group: "Clan", keywords: "clan station history" },
  { id: "clanFind", label: "Find clan", group: "Clan", keywords: "search apply tag" },
  {
    id: "battleStation",
    label: "Battle Station",
    group: "Clan & map",
    keywords: "cbs asteroid modules clan",
  },
  { id: "starmap", label: "Starmap", group: "Clan & map", keywords: "stations asteroids jump cpu" },
  {
    id: "windows",
    label: "Windows",
    group: "Session",
    keywords: "feature bars frames placement open close",
  },
  {
    id: "userSettings",
    label: "User Settings",
    group: "Session",
    keywords: "quality gameplay display audio options game settings",
  },
  {
    id: "keyBindings",
    label: "Key Bindings",
    group: "Session",
    keywords: "keyboard shortcuts keymap keys hotkeys",
  },
  { id: "logout", label: "Logout", group: "Session", keywords: "countdown cancel" },
];

const FAVOURITES = "orbiter.gameWindows.favourites";

/** Rendered once, in the shell. */
export function GameWindowsWindow() {
  return (
    <Dialog controller={gameWindows}>
      <DialogBackdrop className={backdrop} />
      <DialogContent<{
        id?: string;
        window?: GameWindow;
      }>
        className={`${windowFrame} h-[min(52rem,calc(100dvh-2rem))] w-[min(90rem,calc(100vw-2rem))] max-sm:h-[calc(100dvh-1rem)] max-sm:w-[calc(100vw-1rem)] bg-bg`}
      >
        {(state) => (
          <Body
            key={`${state.payload?.id}/${state.payload?.window}`}
            accountId={state.payload?.id}
            start={state.payload?.window}
          />
        )}
      </DialogContent>
    </Dialog>
  );
}

const found = (w: (typeof WINDOWS)[number], typed: string[]) =>
  matches(`${w.label} ${w.keywords}`, typed);

function Body({ accountId, start }: { accountId?: string; start?: GameWindow }) {
  const ids = useAccountIds();
  const account = useAccount(accountId && ids.includes(accountId) ? accountId : ids[0]);
  const [picked, setPicked] = useState<GameWindow>(start ?? "equipment");
  const { read, refresh } = useWindowView(account?.id, picked);
  return (
    <>
      <DialogHeader>
        In-Game Windows
        {account && <span className="font-normal text-muted"> · {account.name}</span>}
      </DialogHeader>
      <Frame account={account} picked={picked} pick={setPicked} read={read} refresh={refresh} />
    </>
  );
}

/** The list of windows and the picked one's page. */
function Frame({
  account,
  picked,
  pick: setPicked,
  read,
  refresh,
}: {
  account: AccountView | undefined;
  picked: GameWindow;
  pick: (w: GameWindow) => void;
  read: Read | null;
  refresh: () => void;
}) {
  const [search, setSearch] = useState("");
  const [favourites, setFavourites] = useStored<GameWindow[]>(FAVOURITES, []);
  const searchRef = useRef<HTMLInputElement>(null);
  // The list's badges come with each page's view; kept across a switch of page.
  const badges = new Map<GameWindow, Badge>(read?.view.badges ?? []);

  function star(id: GameWindow) {
    setFavourites(toggle(favourites, id));
  }

  const typed = words(search);
  const shown = WINDOWS.filter((w) => found(w, typed));
  const list = [
    ...shown.filter((w) => favourites.includes(w.id)).map((w) => ({ ...w, group: "Favourites" })),
    ...shown.filter((w) => !favourites.includes(w.id)),
  ];
  const label = WINDOWS.find((w) => w.id === picked)?.label ?? picked;

  return (
    <div
      className="flex min-h-0 flex-1 flex-col"
      onKeyDownCapture={(e) => {
        if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
          e.preventDefault();
          e.stopPropagation();
          searchRef.current?.focus();
        }
      }}
    >
      <div className="flex min-h-0 flex-1 flex-col sm:grid sm:grid-cols-[196px_minmax(0,1fr)]">
        {/* A narrow window picks the window in a select. */}
        <div className="shrink-0 border-b border-line bg-panel p-2 sm:hidden">
          <WindowPicker list={list} picked={picked} pick={setPicked} badges={badges} />
        </div>
        <nav
          aria-label="In-game windows"
          className="flex min-h-0 flex-col border-r border-line bg-panel max-sm:hidden"
        >
          <label className="m-2 mb-1 flex h-7 shrink-0 items-center gap-1.5 rounded-[7px] border border-line px-2 text-muted/70">
            <SearchIcon aria-hidden="true" className="size-3.5" />
            <Input
              ref={searchRef}
              aria-label="Find a window"
              placeholder="Find a window…"
              value={search}
              onValueChange={(v) => {
                setSearch(v);
                const next = words(v);
                const first = WINDOWS.find((w) => found(w, next));
                if (first && next.length) setPicked(first.id);
              }}
              className="min-w-0 flex-1 bg-transparent text-[12px] text-fg outline-none placeholder:text-muted/60"
            />
            <kbd className="text-[10.5px]">⌘K</kbd>
          </label>
          {/* The list scrolls under the search, its scrollbar only while hovered. */}
          <div className="flex min-h-0 flex-1 flex-col overflow-y-auto px-2 pb-2 [scrollbar-width:none] hover:[scrollbar-width:thin]">
            {list.map((w, i) => {
              const badge = badges.get(w.id);
              const starred = favourites.includes(w.id);
              return (
                <Fragment key={`${w.group}/${w.id}`}>
                  {w.group !== list[i - 1]?.group && (
                    <span className="mx-2 mt-2.5 mb-[3px] text-[10px] tracking-[0.07em] text-muted uppercase">
                      {w.group}
                    </span>
                  )}
                  <div
                    className={`group flex h-[25px] shrink-0 items-center gap-1.5 rounded-md pr-1 pl-2 ${
                      w.id === picked
                        ? "bg-active text-fg"
                        : "text-fg/75 hover:bg-hover hover:text-fg"
                    }`}
                  >
                    <BaseButton
                      aria-current={w.id === picked}
                      onClick={() => setPicked(w.id)}
                      className="h-full min-w-0 flex-1 truncate text-left"
                    >
                      {w.label}
                    </BaseButton>
                    {badge && <CountBadge badge={badge} />}
                    <BaseButton
                      aria-label={starred ? `Unstar ${w.label}` : `Star ${w.label}`}
                      onClick={() => star(w.id)}
                      className={`rounded p-0.5 ${starred ? "text-warn" : "text-muted/0 group-hover:text-muted/50 hover:text-muted! pointer-coarse:text-muted/50"}`}
                    >
                      <StarIcon
                        aria-hidden="true"
                        className="size-3"
                        fill={starred ? "currentColor" : "none"}
                      />
                    </BaseButton>
                  </div>
                </Fragment>
              );
            })}
            {!list.length && <p className="px-2 py-3 text-muted">No window matches.</p>}
          </div>
        </nav>
        <main className="@container flex min-h-0 min-w-0 flex-1 flex-col gap-2.5 overflow-y-auto px-3 pt-3 pb-4 sm:px-[18px] sm:pt-3.5 sm:pb-[18px]">
          <ConfirmKeyDialog />
          {!account ? (
            <p className="text-muted">No account.</p>
          ) : (
            <Page
              key={`${account.id}/${picked}`}
              account={account}
              window={picked}
              label={label}
              read={read?.window === picked ? read : null}
              refresh={refresh}
            />
          )}
        </main>
      </div>
      <ConfirmActDialog />
    </div>
  );
}

/** The windows in a select, the favourites first, with their badges: a phone's list. */
function WindowPicker({
  list,
  picked,
  pick,
  badges,
}: {
  list: ((typeof WINDOWS)[number] & { group: string })[];
  picked: GameWindow;
  pick: (w: GameWindow) => void;
  badges: Map<GameWindow, Badge>;
}) {
  const groups = [...new Set(list.map((w) => w.group))];
  return (
    <Select
      items={WINDOWS.map((w) => ({ value: w.id, label: w.label }))}
      value={picked}
      onValueChange={(next) => next && pick(next)}
    >
      <SelectTrigger
        aria-label="Window"
        className={`${selectTrigger} flex h-9 w-full items-center gap-2 text-left`}
      >
        <SelectValue className="flex-1 truncate" />
        <ChevronDownIcon aria-hidden="true" className="size-3.5 text-muted" />
      </SelectTrigger>
      <SelectContent className={selectPopup}>
        {groups.map((group) => (
          <SelectGroup key={group}>
            <SelectGroupLabel className={`px-2 pt-2 pb-1 ${sectionLabel}`}>
              {group}
            </SelectGroupLabel>
            {list
              .filter((w) => w.group === group)
              .map((w) => {
                const badge = badges.get(w.id);
                return (
                  <SelectItem key={w.id} value={w.id} className={popupItem}>
                    <span className="flex-1">{w.label}</span>
                    {badge && <CountBadge badge={badge} />}
                  </SelectItem>
                );
              })}
          </SelectGroup>
        ))}
      </SelectContent>
    </Select>
  );
}

/** Asks before a button with a question runs (a kick, a payout). */
const confirmAct = createConfirm<{ label: string; question: string }>();

function ConfirmActDialog() {
  return (
    <AlertDialog controller={confirmAct.controller}>
      <ConfirmContent<{ label: string; question: string }>>
        {(payload) => (
          <ConfirmBody
            title={payload?.label}
            description={payload?.question}
            confirm={payload?.label ?? ""}
            destroys
          />
        )}
      </ConfirmContent>
    </AlertDialog>
  );
}

type Read = { window: GameWindow; view: WindowView; at: number };

/** The last page read on a map, per account and window: what an offline page shows. */
const lastOnMap = new Map<string, Read>();

/** The window's view, read again each second while it shows; the last one kept meanwhile. */
export function useWindowView(id: string | undefined, window: GameWindow) {
  const [tick, setTick] = useState(0);
  const { data: read } = useCall(
    () =>
      id
        ? call({ type: "GameWindow", id, window }).then((r): Read => {
            const next = { window, view: r.view, at: Date.now() };
            if (r.view.onMap) lastOnMap.set(`${id}/${window}`, next);
            return next;
          })
        : undefined,
    [id, window, tick],
    1000,
  );
  return { read: read ?? null, refresh: () => setTick((t) => t + 1) };
}

const PANEL = {
  open: "panel open",
  closed: "panel closed",
  unlisted: "not on the game's bar",
} as const;

/** How the account stands, as the header's dot and words. */
function connection(
  account: AccountView,
  view: WindowView | null,
): { text: string; warn: boolean } {
  switch (account.status) {
    case "offline":
      return { text: "Offline", warn: true };
    case "connecting":
      return { text: "Connecting", warn: true };
    case "loggingOut":
      return { text: "Logging out", warn: true };
    case "online":
    case "running":
      if (!view?.onMap) return { text: "Not on a map", warn: true };
      return {
        text: ["On map", view.map, view.docked && "docked"].filter(Boolean).join(" · "),
        warn: false,
      };
  }
}

/** A button that doesn't need the account on a map. */
const anytime = (act: Act) =>
  act.run.type === "logOut" ||
  act.run.type === "setForm" ||
  (act.run.type === "window" && act.run.action.type === "cancelLogout");

function Page({
  account,
  window,
  label,
  read,
  refresh,
}: {
  account: AccountView;
  window: GameWindow;
  label: string;
  read: Read | null;
  refresh: () => void;
}) {
  // Offline: the last page read on a map, if any, as it was.
  const stale =
    account.status === "offline" && read && !read.view.onMap
      ? (lastOnMap.get(`${account.id}/${window}`) ?? null)
      : null;
  const shown = stale ?? read;
  const view = shown?.view ?? null;
  const live = connection(account, read?.view ?? null);
  // A new notice (a refused buy, a failed step) also pops up, so it's seen however far down the
  // page is scrolled.
  const notice = stale ? null : (view?.page?.notice ?? null);
  const said = useRef<string | null>(null);
  useEffect(() => {
    if (notice && notice !== said.current) {
      const title = WINDOWS.find((w) => w.id === window)?.label ?? "In-game";
      toast({ title, description: notice, type: "error" });
    }
    said.current = notice;
  }, [notice, window]);
  // The form fields' edits, until saved or reverted.
  const [edits, setEdits] = useState<Record<string, FieldValue>>({});
  const runner: Runner = {
    off: (act) =>
      stale
        ? "Offline"
        : anytime(act) || view?.onMap
          ? null
          : account.status === "offline"
            ? "Offline"
            : "Not on a map",
    run: (act, values) =>
      attempt(`${label}: couldn't do it`, async () => {
        if (act.confirm && !(await confirmAct({ label: act.label, question: act.confirm }))) return;
        const run = act.run;
        switch (run.type) {
          case "window": {
            const action = { ...run.action } as Record<string, unknown>;
            for (const [field, value] of Object.entries(values)) {
              action[field] = typeof action[field] === "number" ? Number(value) : value;
            }
            await call({ type: "WindowAction", id: account.id, action: action as never });
            break;
          }
          case "switchHangar":
            await call({ type: "SwitchHangar", id: account.id, hangar: run.hangar });
            break;
          case "acceptQuest":
            await call({
              type: "AcceptQuest",
              id: account.id,
              quest: run.quest,
              urgent: run.urgent,
            });
            break;
          case "cancelQuest":
            await call({ type: "CancelQuest", id: account.id, quest: run.quest });
            break;
          case "visitQuestGiver":
            await call({ type: "VisitQuestGiver", id: account.id });
            break;
          case "logOut":
            await call({ type: "DisconnectAccount", id: account.id });
            break;
          case "form":
            await call({
              type: "WindowAction",
              id: account.id,
              action: { ...run.action, values: formValues(view?.page, edits) } as never,
            });
            setEdits({});
            break;
          case "setForm":
            setEdits(run.values);
            return;
        }
        refresh();
      }),
  };
  // A page read again (a Refresh, a new map's server) keeps showing what it showed, so its
  // tabs, filters and scroll stay as they were.
  const [ready, setReady] = useState<WindowPage | null>(null);
  const fresh = view?.page;
  if (fresh?.state.type === "ready" && fresh !== ready) setReady(fresh);
  const page =
    fresh?.state.type === "loading" && ready ? { ...ready, update: "asking" as const } : fresh;
  const [tab, setTab] = useState<string | null>(null);
  const pageTab = tab ?? page?.tabs.find((t) => t.on)?.id ?? page?.tabs[0]?.id ?? null;
  const panel = view && view.panel !== "none" ? PANEL[view.panel] : null;
  const openPanel: Act | null =
    view && view.panel !== "none" && view.panel !== "open" && window !== "logout"
      ? {
          label: "Open in game",
          run: { type: "window", action: { type: "openPanel", window } },
          style: "plain",
          disabled: null,
          inputs: [],
          confirm: null,
        }
      : null;

  return (
    <>
      <div className="flex shrink-0 items-center gap-2.5 max-sm:min-h-[30px] max-sm:flex-wrap max-sm:gap-y-1.5 sm:h-[30px]">
        {/* A phone's picker above names the window. */}
        <h3 className="text-[15px] font-semibold max-sm:hidden">{label}</h3>
        <span
          className={`inline-flex items-center gap-1.5 text-[11px] ${live.warn ? "text-warn" : "text-muted"}`}
        >
          <i className={`size-1.5 rounded-full ${live.warn ? "bg-warn" : "bg-ok"}`} />
          {live.text}
        </span>
        {panel && (
          <span className="inline-flex h-[18px] items-center rounded-full border border-line px-[7px] text-[10.5px] text-muted">
            {panel}
          </span>
        )}
        {page?.chip && <Tag chip={page.chip} />}
        <span className="flex-1" />
        {page && page.pick.length > 0 && (
          <Picker
            label="Ship"
            value={page.pick.find((t) => t.on)?.id ?? null}
            options={page.pick.map((t) => t.id)}
            name={(id) => page.pick.find((t) => t.id === id)?.label ?? id}
            className={`${inputBase} h-[26px] w-40 text-[11.5px]`}
            onChange={(id) => {
              const act = page.pick.find((t) => t.id === id)?.act;
              if (act && !runner.off(act)) void runner.run(act, {});
            }}
          />
        )}
        {page && page.tabs.length > 0 && (
          <Segments tabs={page.tabs} value={pageTab ?? ""} pick={setTab} label="Tab" />
        )}
        {page && page.wallet.length > 0 && (
          <span className="flex items-center gap-2.5 text-[12px]">
            {page.wallet.map((m) => (
              <MoneyText key={m.coin} money={m} tinted short={page.wallet.length > 1} />
            ))}
          </span>
        )}
        {page?.actions.map((a) => (
          <ActWithInputs
            key={a.label}
            act={a}
            runner={runner}
            id={`page/${a.label}`}
            size="header"
          />
        ))}
        {page && !stale && (page.age || page.update === "noAnswer") && (
          <span
            className={`text-[11px] tabular-nums ${page.update === "noAnswer" ? "text-warn" : "text-muted/70"}`}
            title={page.update === "noAnswer" ? "The last Refresh got no answer" : undefined}
          >
            {page.update === "noAnswer" && "No answer · "}
            {page.age && `${page.age.what} ${since(page.age.secs)} ago`}
            {page.update === "asking" && (page.age ? " · updating…" : "Updating…")}
          </span>
        )}
        {page?.refresh && (
          <RefreshButton act={page.refresh} runner={runner} asking={page.update === "asking"} />
        )}
        {openPanel && (
          <BaseButton
            aria-label="Open in game"
            title={runner.off(openPanel) ?? "Open in game"}
            disabled={!!runner.off(openPanel)}
            onClick={() => runner.run(openPanel, {})}
            className="grid size-[26px] place-items-center rounded-md border border-line bg-surface text-muted hover:bg-active hover:text-fg disabled:opacity-40"
          >
            <ArrowUpRightIcon aria-hidden="true" className="size-3.5" />
          </BaseButton>
        )}
      </div>
      {stale && (
        <div className="flex h-[30px] shrink-0 items-center gap-2 rounded-[7px] bg-warn/8 px-2.5 text-[11.5px] text-warn">
          As of {since(((read?.at ?? stale.at) - stale.at) / 1000)} ago
          <span className="flex-1" />
          <BaseButton
            className="h-[22px] rounded-md border border-line bg-surface px-2 text-[11.5px] text-fg hover:bg-active"
            onClick={() =>
              attempt("Couldn't connect", () => call({ type: "ConnectAccount", id: account.id }))
            }
          >
            Connect
          </BaseButton>
        </div>
      )}
      {!stale && account.status === "offline" && (
        <div className="flex h-[30px] shrink-0 items-center gap-2 rounded-[7px] bg-warn/8 px-2.5 text-[11.5px] text-warn">
          Offline · nothing read yet
          <span className="flex-1" />
          <BaseButton
            className="h-[22px] rounded-md border border-line bg-surface px-2 text-[11.5px] text-fg hover:bg-active"
            onClick={() =>
              attempt("Couldn't connect", () => call({ type: "ConnectAccount", id: account.id }))
            }
          >
            Connect
          </BaseButton>
        </div>
      )}
      {page?.notice && !stale && (
        <div className="flex min-h-[30px] shrink-0 items-center rounded-[7px] bg-danger/8 px-2.5 text-[11.5px] text-danger">
          {page.notice}
        </div>
      )}
      {!page ? (
        <PageStatus
          state={{ type: "loading", text: "Reading…", kpis: 4, look: "table" }}
          kpis={0}
          refresh={null}
          runner={runner}
        />
      ) : (
        <div className={`flex flex-col gap-3.5 ${stale ? "opacity-50 saturate-[.4]" : ""}`}>
          <FormEdits.Provider value={{ edits, set: (f, v) => setEdits((o) => ({ ...o, [f]: v })) }}>
            <PageBody page={page} runner={runner} tab={pageTab} />
          </FormEdits.Provider>
        </div>
      )}
    </>
  );
}
