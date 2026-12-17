// The chosen account fills the window: its map once the ship is in the game, where things stand
// until then: the map with what the bot does and where as a HUD, the ship and its target in a strip
// under it, and beside it the inspector: its session, quests, group and chat. On a phone one page:
// the map, then the inspector. Settings are the profile's, shared.

import { Link, useParams } from "@tanstack/react-router";
import { Tooltip, TooltipContent, TooltipTrigger } from "@ui-sdk/react/tooltip";
import {
  AppWindowIcon,
  CalendarDaysIcon,
  ChartColumnIcon,
  EyeIcon,
  DoorOpenIcon,
  GiftIcon,
  type LucideIcon,
  MessageSquareIcon,
  PackageIcon,
  PencilIcon,
  ScrollTextIcon,
  SkullIcon,
  StarIcon,
  Table2Icon,
  UsersIcon,
} from "lucide-react";
import { useLayoutEffect, useRef, useState } from "react";
import { accountsWindow } from "../accounts/accounts-window";
import { toggleWatch } from "../accounts/actions";
import { AccountControls } from "../accounts/controls";
import { eventsWindow } from "../events/events-window";
import { gameWindows } from "../windows/game-windows";
import { useAccount, useClient, useGame } from "../client";
import type { AccountView } from "../generated/AccountView";
import type { GameView } from "../generated/GameView";
import { Button } from "../ui/button";
import { planLine, Problem, StatusDot, statusText } from "../ui/status";
import { serverLabel } from "../accounts/servers";
import { signIn } from "./fleet";
import { SpaceMap } from "./space-map";
import { SessionPanel, type SessionView } from "./stats";
import { QuestsPage } from "./quests";
import { GroupLive } from "../settings/group";
import { ChatPanel } from "./chat";
import { useMapDisplay } from "./map-display";
import { MapHudOverlays } from "./map-overlays";
import { LeftPanels, ShipStrip } from "./map-panels";

type Panel = SessionView | "quests" | "group" | "chat";

/** The rail's views: the session's, then quests, group and chat (a line between). */
const PANELS: [Panel, string, LucideIcon][] = [
  ["stats", "Stats", ChartColumnIcon],
  ["favourites", "Favorites", StarIcon],
  ["inGame", "In-Game", Table2Icon],
  ["items", "Items", PackageIcon],
  ["deaths", "Deaths", SkullIcon],
  ["gates", "Gates", DoorOpenIcon],
  ["events", "Events", GiftIcon],
  ["quests", "Quests", ScrollTextIcon],
  ["group", "Group", UsersIcon],
  ["chat", "Chat", MessageSquareIcon],
];

/** The gap between the map and the strip under it, in px. */
const STRIP_GAP = 6;

/** The largest box of `aspect` (width / height) that fits in the element with the strip (when
 * shown) under it: where the map is drawn, so its HUD sits on it. On a phone the map takes the
 * element's width, at most the page's height (a phone on its side), and the page scrolls. */
function useFit(aspect: number) {
  const ref = useRef<HTMLDivElement>(null);
  const [strip, setStrip] = useState<HTMLDivElement | null>(null);
  const [size, setSize] = useState<{ width: number; height: number } | null>(null);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    // As the `wide` variant in styles.css.
    const wide = window.matchMedia(
      "(min-width: 48rem) and (min-height: 30rem) and (orientation: landscape)",
    );
    const page = el.parentElement;
    const fit = () => {
      const below = strip ? strip.offsetHeight + STRIP_GAP : 0;
      // The scrolling page less its padding.
      const tall = page ? page.clientHeight - 24 : Infinity;
      const width = wide.matches
        ? Math.min(el.clientWidth, Math.max(0, el.clientHeight - below) * aspect)
        : Math.min(el.clientWidth, Math.max(160, tall) * aspect);
      setSize({ width, height: width / aspect });
    };
    fit();
    const observer = new ResizeObserver(fit);
    observer.observe(el);
    if (page) observer.observe(page);
    if (strip) observer.observe(strip);
    wide.addEventListener("change", fit);
    return () => {
      observer.disconnect();
      wide.removeEventListener("change", fit);
    };
  }, [aspect, strip]);
  return [ref, setStrip, size] as const;
}

/** Chat lines heard per account when its Chat tab last showed: the rest are unread. */
const chatSeen = new Map<string, number>();

/** Small labels over the map's corners, as a game's HUD: what the bot does, where it is (its
 * spot and state as the Map display has them), the equipment ready to change; the session's
 * stats under them; bottom left the problem. */
function Hud({ account, game }: { account: AccountView; game: GameView }) {
  const chip =
    "inline-flex h-6 items-center gap-1.5 rounded-full border border-line bg-bg/75 px-2.5 text-xs backdrop-blur";
  const display = useMapDisplay();
  const state = display.hudState ? game.shipState : [];
  const plan = planLine(account, game.loadoutWaiting);
  return (
    <>
      <div
        className={`pointer-events-none absolute top-2 left-2 flex max-w-[60%] flex-col items-start gap-1.5 ${display.hud ? "" : "hidden"}`}
      >
        <div className="flex flex-wrap gap-1.5">
          <span className={chip}>
            <StatusDot status={account.status} />
            {statusText(account)}
          </span>
          <span className={chip}>
            {game.mapName}
            {display.hudPosition && (
              <span className="text-muted tabular-nums">
                {game.x} / {game.y}
              </span>
            )}
          </span>
          {state.length > 0 && (
            <span
              className={`${chip} ${state.includes("PEACE") ? "text-ok" : state.includes("RADIATION") ? "text-danger" : ""}`}
            >
              {state.map((s) => `[${s}]`).join(" ")}
            </span>
          )}
          {display.hudEquipment && game.equipReady && (
            <span className={`${chip} text-ok`}>Equipment ready</span>
          )}
        </div>
        {plan && (
          <span className={`${chip} max-w-full`}>
            <span className="truncate">{plan}</span>
          </span>
        )}
        <LeftPanels account={account} display={display} />
      </div>
      {account.problem && (
        <span
          className={`${chip} pointer-events-none absolute bottom-2 left-2 max-w-[calc(100%-1rem)] text-danger`}
        >
          <span className="truncate">{account.problem}</span>
        </span>
      )}
    </>
  );
}

/** The map (its HUD on it) at the top with the ship strip under it, and the inspector beside it: a rail of icons picking one view: the
 * session's (Stats, Favorites, In-Game, Items, Deaths, Gates, Events), Quests, Group or Chat.
 * On a phone, one scrolling page: the map, then the inspector. */
function Live({
  account,
  game,
  stale = false,
}: {
  account: AccountView;
  game: GameView;
  stale?: boolean;
}) {
  const [panel, setPanel] = useState<Panel>("stats");
  const [mapBox, stripRef, size] = useFit(game.mapWidth / game.mapHeight);
  const display = useMapDisplay();
  const running = game.quests.filter((q) => q.status === "running").length;
  const seen = chatSeen.get(account.id);
  if (panel === "chat" || seen === undefined || seen > game.chatHeard) {
    chatSeen.set(account.id, game.chatHeard);
  }
  const unread = game.chatHeard - (chatSeen.get(account.id) ?? game.chatHeard);
  const badge = (key: Panel) => (key === "quests" ? running : key === "chat" ? unread : 0);
  return (
    <div className="flex min-h-0 flex-1 flex-col gap-3 overflow-auto p-3 wide:flex-row wide:overflow-hidden">
      <div
        ref={mapBox}
        className="flex shrink-0 flex-col items-center wide:min-h-0 wide:min-w-0 wide:flex-1"
        style={{ gap: STRIP_GAP }}
      >
        <div
          className="relative shrink-0"
          style={
            size
              ? { width: size.width, height: size.height }
              : { aspectRatio: `${game.mapWidth} / ${game.mapHeight}`, height: "100%" }
          }
        >
          <div className={`h-full ${stale ? "pointer-events-none opacity-60" : ""}`}>
            <SpaceMap id={account.id} game={game} />
          </div>
          <MapHudOverlays
            account={account}
            game={game}
            actions={
              <span className="contents narrow:hidden">
                <GameActions account={account} />
              </span>
            }
          />
          <Hud account={account} game={game} />
          {stale && (
            <div className="absolute inset-0 grid place-items-center">
              <span className="rounded-full border border-line bg-bg/80 px-3 py-1 text-xs text-muted backdrop-blur">
                Reconnecting…
              </span>
            </div>
          )}
        </div>
        <ShipStrip
          ref={stripRef}
          game={game}
          display={display}
          className={`max-w-full ${stale ? "opacity-60" : ""}`}
          width={size?.width}
        />
        {/* A phone's map is too small for the buttons over it: they go under the strip. */}
        <div
          className="flex w-full flex-wrap gap-1.5 wide:hidden"
          style={{ maxWidth: size?.width }}
        >
          <GameActions account={account} big />
        </div>
      </div>
      <aside className="flex shrink-0 overflow-hidden rounded-md border border-line bg-panel narrow:flex-col wide:w-80">
        <div
          role="tablist"
          aria-label="Inspector"
          className="flex shrink-0 gap-0.5 border-line p-1.5 [scrollbar-width:none] narrow:justify-between narrow:overflow-x-auto narrow:border-b wide:flex-col wide:overflow-y-auto wide:border-r"
        >
          {PANELS.map(([key, title, Icon]) => (
            <Tooltip key={key}>
              <TooltipTrigger
                render={<button type="button" />}
                role="tab"
                aria-label={title}
                aria-selected={panel === key}
                onClick={() => setPanel(key)}
                className={`relative grid size-8 shrink-0 place-items-center rounded transition-colors wide:size-7 ${
                  key === "quests"
                    ? "before:absolute before:bg-line narrow:ml-1.5 narrow:before:inset-y-1 narrow:before:-left-1.5 narrow:before:w-px wide:mt-1.5 wide:before:inset-x-1 wide:before:-top-1.5 wide:before:h-px"
                    : ""
                } ${panel === key ? "bg-active text-fg" : "text-muted hover:bg-hover hover:text-fg"}`}
              >
                <Icon aria-hidden="true" className="size-3.5" />
                {badge(key) > 0 && (
                  <span className="absolute -top-0.5 -right-0.5 grid h-3.5 min-w-3.5 place-items-center rounded-full bg-accent px-0.5 text-[9px] leading-none text-white tabular-nums">
                    {badge(key) > 99 ? "99+" : badge(key)}
                  </span>
                )}
              </TooltipTrigger>
              <TooltipContent
                side="left"
                className="rounded-md border border-line bg-surface px-2 py-1 text-xs text-fg shadow-lg"
              >
                {title}
              </TooltipContent>
            </Tooltip>
          ))}
        </div>
        <div
          key={panel}
          className="flex min-w-0 flex-1 flex-col gap-3 p-3 wide:min-h-0 wide:overflow-auto"
        >
          {panel === "chat" ? (
            <ChatPanel account={account} />
          ) : (
            <>
              <h2 className="text-xs font-semibold">
                {PANELS.find(([key]) => key === panel)?.[1]}
              </h2>
              {panel === "quests" ? (
                <QuestsPage account={account} />
              ) : panel === "group" ? (
                <GroupLive account={account} />
              ) : (
                <SessionPanel account={account} view={panel} />
              )}
            </>
          )}
        </div>
      </aside>
    </div>
  );
}

const hudButton =
  "inline-flex h-6 items-center gap-1.5 rounded-full border border-line bg-bg/75 px-2.5 text-xs backdrop-blur hover:bg-active [&_svg]:size-3.5 [&_svg]:text-muted";

/** The account's own game, from the map's corner: its in-game windows, its events, and
 * NaNaClient on the session (to watch; the bot plays on). */
function GameActions({ account, big = false }: { account: AccountView; big?: boolean }) {
  const className = big ? `${hudButton} h-9 flex-1 justify-center px-3` : hudButton;
  // NaNaClient opens on the server's computer: only the desktop app's.
  const nana = useClient((s) => s.nana.available);
  return (
    <>
      <button
        type="button"
        className={className}
        onClick={() => void gameWindows.open({ payload: { id: account.id } })}
      >
        <AppWindowIcon aria-hidden="true" />
        In-game
      </button>
      <button
        type="button"
        className={className}
        onClick={() => void eventsWindow.open({ payload: account.id })}
      >
        <CalendarDaysIcon aria-hidden="true" />
        Events
      </button>
      {nana && (
        <button
          type="button"
          aria-pressed={account.watching}
          title={account.watching ? "Close NaNaClient" : "Watch in NaNaClient"}
          className={`${className} ${account.watching ? "border-accent/60 text-accent [&_svg]:text-accent" : ""}`}
          onClick={() => void toggleWatch(account)}
        >
          <EyeIcon aria-hidden="true" />
          Watch
        </button>
      )}
    </>
  );
}

/** Each account's last game, shown while it reconnects. */
const lastGame = new Map<string, GameView>();

export function AccountPage() {
  const { id } = useParams({ from: "/accounts/$id" });
  const account = useAccount(id);
  const live = useGame(id);

  // While it reconnects (a jump to another server, a dropped connection), the last game stays
  // up, dimmed, so the page keeps its shape; gone once the account is offline. (The game and the
  // fleet's summary come apart: the game can end before the status says connecting.)
  if (live) lastGame.set(id, live);
  else if (account?.status === "offline") lastGame.delete(id);
  const game = account && (live ?? lastGame.get(id));
  if (account && game) {
    return <Live account={account} game={game} stale={!live} />;
  }
  // In the game, its view on the way.
  if (account?.game) return <div className="flex-1" />;

  return (
    <div className="grid flex-1 place-items-center p-4">
      {account ? (
        <div className="flex max-w-sm flex-col items-center gap-1.5 text-center">
          <h1 className="flex items-center gap-2 text-base font-semibold">
            <StatusDot status={account.status} />
            {account.name}
          </h1>
          <p className="text-muted">
            {statusText(account)} · {signIn(account)} ·{" "}
            {account.server ? serverLabel(account.server) : "current server"}
          </p>
          <Problem text={account.problem ?? null} className="max-w-sm" />
          <div className="mt-4 flex gap-2">
            <AccountControls account={account} />
          </div>
          <Button
            variant="ghost"
            className="mt-1"
            onClick={() => void accountsWindow.open({ payload: account.id })}
          >
            <PencilIcon aria-hidden="true" />
            Edit account
          </Button>
        </div>
      ) : (
        <p className="text-muted">
          No such account; it may have been deleted.{" "}
          <Link to="/" className="text-fg underline">
            Back to the fleet
          </Link>
        </p>
      )}
    </div>
  );
}
