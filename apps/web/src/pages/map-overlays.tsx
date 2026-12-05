// What the map draws over the game: the P.E.T. locator's ping, the fleet's other accounts on the
// map and the NPCs they see (its crowd NPC map), the bot's uptime and the event log's last lines. Each behind
// its Map display toggle.

import type { ReactNode } from "react";
import { arrivedAt } from "../client";
import type { AccountView } from "../generated/AccountView";
import type { GameView } from "../generated/GameView";
import { useMapDisplay } from "./map-display";
import { at } from "./motion";
import { RightPanels } from "./map-panels";
import { useNow } from "../ui/now";
import { hms } from "../ui/format";
import { npcName } from "../ui/names";

/** How long a log line stays, and how long of that it fades (the server keeps them 12 s). */
const LOG_SHOWN = 12_000;
const LOG_FADE = 2_000;

/** In the map's SVG, over the ships, under the hero. */
export function MapLayers({
  game,
  unit,
  elapsed,
}: {
  game: GameView;
  unit: number;
  elapsed: number;
}) {
  const display = useMapDisplay();
  const ping = game.petLocator;
  const npcs = Object.values(game.fleetNpcs).map((npc) => ({ ...npc, ...at(npc, elapsed) }));
  const ships = game.fleetShips.map((ship) => ({ ...ship, ...at(ship, elapsed) }));
  return (
    <>
      {display.fleetShips &&
        ships.map((ship) => (
          <g key={`s${ship.name}`} className="pointer-events-none">
            <circle
              cx={ship.x}
              cy={ship.y}
              r={unit * 2}
              className="fill-none stroke-ok/70"
              strokeWidth={unit / 2.5}
            />
            <text
              x={ship.x}
              y={ship.y + unit * 5.5}
              fontSize={unit * 3.5}
              textAnchor="middle"
              paintOrder="stroke"
              strokeWidth={unit * 0.8}
              className="fill-ok/70 stroke-bg"
            >
              {ship.name}
            </text>
          </g>
        ))}
      {display.fleetNpcs &&
        npcs.map((npc) => (
          <rect
            key={`f${npc.id}`}
            x={npc.x - unit * 1.5}
            y={npc.y - unit * 1.5}
            width={unit * 3}
            height={unit * 3}
            className="fill-none stroke-danger/60"
            strokeWidth={unit / 2.5}
          >
            <title>
              {npcName(npc.name)} (seen by {npc.by})
            </title>
          </rect>
        ))}
      {display.fleetNpcs &&
        display.npcNames &&
        npcs.map((npc) => (
          <text
            key={`fn${npc.id}`}
            x={npc.x}
            y={npc.y + unit * 5.5}
            fontSize={unit * 3.5}
            textAnchor="middle"
            paintOrder="stroke"
            strokeWidth={unit * 0.8}
            className="pointer-events-none fill-danger/60 stroke-bg"
          >
            {npcName(npc.name)}
          </text>
        ))}
      {display.petLocator && ping && (
        <g className="fill-none stroke-warn" strokeWidth={unit / 2}>
          <title>P.E.T. locator</title>
          <circle cx={ping.x} cy={ping.y} r={unit * 6} opacity={0.5} />
          <circle cx={ping.x} cy={ping.y} r={unit * 2.5} />
          {[
            [0, -1],
            [0, 1],
            [-1, 0],
            [1, 0],
          ].map(([dx = 0, dy = 0]) => (
            <line
              key={`${dx}/${dy}`}
              x1={ping.x + dx * unit * 4}
              y1={ping.y + dy * unit * 4}
              x2={ping.x + dx * unit * 8}
              y2={ping.y + dy * unit * 8}
            />
          ))}
        </g>
      )}
    </>
  );
}

/** Over the map's top right corner: the account's game buttons and the uptime, then the log's
 * lines of the last seconds. */
export function MapHudOverlays({
  account,
  game,
  actions,
}: {
  account: AccountView;
  game: GameView;
  actions?: ReactNode;
}) {
  const display = useMapDisplay();
  const since = arrivedAt(game);
  const runtime = display.uptime && account.running ? account.stats?.runtime : undefined;
  const clock =
    display.hud && (display.serverTime || display.serverDate) && game.serverClock != null;
  const now = useNow((display.log && game.log.length > 0) || runtime != null || clock, 1000);
  // Counted on from when the view came.
  const elapsed = Math.max(0, now - since);
  const lines = display.log
    ? game.log.map((l) => ({ ...l, age: l.ageMs + elapsed })).filter((l) => l.age < LOG_SHOWN)
    : [];

  return (
    <div className="pointer-events-none absolute top-2 right-2 flex max-w-[60%] flex-col narrow:max-w-[40%] items-end gap-1 text-xs">
      <div className="pointer-events-auto flex items-center gap-1.5">
        {actions}
        {runtime != null && (
          <span className="inline-flex h-6 items-center rounded-full border border-line bg-bg/75 px-2.5 font-medium tabular-nums backdrop-blur">
            {hms(runtime + Math.floor(elapsed / 1000))}
          </span>
        )}
      </div>
      <RightPanels game={game} display={display} elapsed={elapsed} />
      {lines.map((l, i) => (
        <span
          key={`${i}:${l.text}`}
          className="max-w-full truncate rounded bg-bg/75 px-1.5 py-0.5 text-muted backdrop-blur transition-opacity duration-1000"
          style={{ opacity: Math.min(1, (LOG_SHOWN - l.age) / LOG_FADE) }}
        >
          {l.text}
        </span>
      ))}
    </div>
  );
}
