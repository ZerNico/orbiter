// The hero's map: the hero, where it flies, the ships and things around. A click flies there; a
// right-click or long press offers a menu for what's near that point.
//
// The server sends the map a few times a second, with each flight's target and time to get
// there; between updates the ships fly on here, every frame.

import { Menu, MenuContent, MenuContextTrigger, MenuItem, MenuSeparator } from "@ui-sdk/react/menu";
import {
  useEffect,
  useId,
  useMemo,
  useState,
  type MouseEvent,
  type PointerEvent,
  type ReactNode,
} from "react";

import { arrivedAt, call, useAccount, useClient } from "../client";
import type { GameView } from "../generated/GameView";
import type { MapAction } from "../generated/MapAction";
import type { MapZone } from "../generated/MapZone";
import type { Profile } from "../generated/Profile";
import type { ShipKind } from "../generated/ShipKind";
import { zoneRects } from "../settings/maps";
import { useMapDisplay, type MapDisplay } from "./map-display";
import { MapLayers } from "./map-overlays";
import { at } from "./motion";
import { popup, popupItem } from "../ui/styles";
import { attempt } from "../ui/attempt";

/** A map's picture, as Bigpoint's web pages show it: 700 × 436, the shape of every map. */
export function minimap(mapId: number) {
  return `https://darkorbit-22.bpsecure.com/spacemap/graphics/minimaps/minimap-${mapId}-700.jpg`;
}

/** The color each kind of thing is drawn in; boxes by their type. */
const entityColor: Record<string, string> = {
  box: "fill-ok",
  // Booty and event boxes, which need keys.
  otherBox: "fill-amber-400",
  ore: "fill-accent",
  mine: "fill-danger",
};

/** Other ships: NPCs, players on our side, players against us. */
const shipColor: Record<ShipKind, string> = {
  npc: "fill-danger/70",
  ally: "fill-ok",
  enemy: "fill-danger stroke-fg",
  pet: "fill-accent",
};

/** Players without faction colors: all one. */
const playerColor = "fill-warn";

/** A name under what's at `x`/`y`, in its color. */
function Name({
  x,
  y,
  unit,
  className,
  children,
}: {
  x: number;
  y: number;
  unit: number;
  className: string;
  children: string;
}) {
  return (
    <text
      x={x}
      y={y + unit * 5.5}
      fontSize={unit * 3.5}
      textAnchor="middle"
      paintOrder="stroke"
      strokeWidth={unit * 0.8}
      className={`pointer-events-none stroke-bg ${className}`}
    >
      {children}
    </text>
  );
}

/** The hero's way of the last seconds, by map and account: where it was, when (a point each
 * 15 units moved). */
type TrailPoint = { x: number; y: number; at: number };
const trails = new Map<string, { mapId: number; points: TrailPoint[] }>();
/** How many shades the trail fades through, oldest faintest. */
const TRAIL_SHADES = 8;
/** A stretch of the trail and how recent it is, 0 oldest to 1 newest. */
type TrailShade = { points: string; shade: number };

/** Notes where the hero is now, and gives the trail of the last `seconds` in shades. */
function heroTrail(id: string, game: GameView, seconds: number, now: number): TrailShade[] {
  let trail = trails.get(id);
  if (!trail || trail.mapId !== game.mapId) {
    trail = { mapId: game.mapId, points: [] };
    trails.set(id, trail);
  }
  const points = trail.points;
  const last = points.at(-1);
  if (!last || Math.hypot(game.x - last.x, game.y - last.y) >= 15) {
    points.push({ x: game.x, y: game.y, at: now });
  }
  // Kept two minutes, the longest trail.
  const kept = points.findIndex((p) => now - p.at <= 120_000);
  if (kept > 0) points.splice(0, kept);
  else if (kept < 0) points.length = 0;
  if (seconds <= 0) return [];
  const from = points.findIndex((p) => now - p.at <= seconds * 1000);
  if (from < 0) return [];
  const recent = points.slice(from);
  // Each shade a stretch of the points, overlapping by one so the line goes on.
  const size = Math.max(1, Math.ceil(recent.length / TRAIL_SHADES));
  const shades: TrailShade[] = [];
  for (let i = 0; i < recent.length - 1; i += size) {
    shades.push({
      points: recent
        .slice(i, i + size + 1)
        .map((p) => `${p.x},${p.y}`)
        .join(" "),
      shade: (i + size) / recent.length,
    });
  }
  return shades;
}

/** Zones that keep the ship out (walls, the 5-x debris): filled red. */
const wallZones = new Set(["no_access", "faction_no_access", "cage"]);

/** Zones the ship may cross but that hurt (radiation, damage, mine fields): a dashed amber
 * outline over a faint fill. */
const hurtZones = new Set(["radiation", "damage", "mine_field"]);

/** A zone's outline: walls filled, hurting zones dashed, the rest only outlined. */
export function Zone({ zone, unit }: { zone: MapZone; unit: number }) {
  const className = wallZones.has(zone.kind)
    ? "fill-danger/10 stroke-danger/40"
    : hurtZones.has(zone.kind)
      ? "fill-warn/5 stroke-warn/50"
      : "fill-none stroke-muted/40";
  const dash = hurtZones.has(zone.kind) ? `${unit * 2} ${unit * 1.5}` : undefined;
  const label = <title>{zone.kind.replaceAll("_", " ")}</title>;
  return zone.shape.type === "Circle" ? (
    <circle
      cx={zone.shape.x}
      cy={zone.shape.y}
      r={zone.shape.radius}
      className={className}
      strokeWidth={unit / 3}
      strokeDasharray={dash}
    >
      {label}
    </circle>
  ) : (
    <polygon
      points={zone.shape.points.map((p) => `${p.x},${p.y}`).join(" ")}
      className={className}
      strokeWidth={unit / 3}
      strokeDasharray={dash}
    >
      {label}
    </polygon>
  );
}

/** How near the point the menu looks for things, and how soon after the login a jump may be
 * asked for. */
const MENU_REACH = 1500;
const JUMP_AFTER_LOGIN_MS = 15_000;

/** What's nearest `point` within `MENU_REACH`, if anything. */
function nearest<T extends { x: number; y: number }>(things: T[], point: { x: number; y: number }) {
  let best: T | undefined;
  let bestDistance = MENU_REACH;
  for (const thing of things) {
    const d = Math.hypot(thing.x - point.x, thing.y - point.y);
    if (d < bestDistance) [best, bestDistance] = [thing, d];
  }
  return best;
}

/** A box's or ore's name, as its tooltip says it. */
function entityName(e: { kind: string; detail: string }) {
  return (e.detail || e.kind).replaceAll("_", " ").toLowerCase();
}

/** Whether things of `kind` are shown: boxes, ores and mines by their toggle, the rest always. */
function shown(display: MapDisplay, kind: string) {
  if (kind === "box") return display.boxes;
  if (kind === "ore") return display.ores;
  if (kind === "mine") return display.mines;
  return true;
}

/** Whether things of `kind` have their name written under them. */
function named(display: MapDisplay, kind: string) {
  if (kind === "box") return display.boxNames;
  if (kind === "ore") return display.oreNames;
  return false;
}

/** The time of the current animation frame, every frame while `active`. */
function useFrameTime(active: boolean) {
  const [time, setTime] = useState(() => performance.now());
  useEffect(() => {
    if (!active) return;
    let frame = requestAnimationFrame(function tick(now) {
      setTime(now);
      frame = requestAnimationFrame(tick);
    });
    return () => cancelAnimationFrame(frame);
  }, [active]);
  return time;
}

/** What the map draws: the game's view, or a replay's moment. */
export type MapScene = Pick<
  GameView,
  | "mapId"
  | "mapWidth"
  | "mapHeight"
  | "x"
  | "y"
  | "target"
  | "arrivesIn"
  | "route"
  | "ships"
  | "entities"
  | "portals"
  | "stations"
  | "zones"
>;

/** The map's picture, inside an `<svg viewBox="0 0 {mapWidth} {mapHeight}">`: `elapsed`
 * milliseconds after `scene`, with the profile's zones if given, and `layers` over the ships (sized by the map's width / 400). */
export function MapDrawing({
  scene,
  elapsed,
  zones,
  layers,
  trail,
}: {
  scene: MapScene;
  elapsed: number;
  zones?: Pick<Profile, "preferred" | "avoided">;
  layers?: ReactNode;
  trail?: TrailShade[];
}) {
  const display = useMapDisplay();
  const ships = Object.values(scene.ships).filter((s) =>
    s.kind === "npc" ? display.npcs : display.players,
  );
  const entities = Object.values(scene.entities).filter((e) => shown(display, e.kind));
  const hero = at(scene, elapsed);
  const { mapWidth: width, mapHeight: height } = scene;
  // Sizes in map units that read the same whatever the map's size.
  const unit = width / 400;
  // React's ids have characters that `url(#…)` may not take.
  const frame = `map-${useId().replaceAll(/[^\w-]/g, "")}`;
  const profileZones = display.zones ? zones : undefined;
  return (
    <>
      {/* The frame goes round the map itself, not the space the map is fitted into. */}
      <clipPath id={frame}>
        <rect width={width} height={height} rx={unit * 2} />
      </clipPath>
      <g clipPath={`url(#${frame})`}>
        <rect width={width} height={height} className="fill-panel" />
        <image
          href={display.background ? minimap(scene.mapId) : undefined}
          width={width}
          height={height}
          preserveAspectRatio="none"
          opacity={0.6}
        />
        {Array.from({ length: Math.ceil(width / 1000) - 1 }, (_, i) => (
          <line
            key={`x${i}`}
            x1={(i + 1) * 1000}
            x2={(i + 1) * 1000}
            y2={height}
            className="stroke-line"
            strokeWidth={unit / 4}
          />
        ))}
        {Array.from({ length: Math.ceil(height / 1000) - 1 }, (_, i) => (
          <line
            key={`y${i}`}
            y1={(i + 1) * 1000}
            y2={(i + 1) * 1000}
            x2={width}
            className="stroke-line"
            strokeWidth={unit / 4}
          />
        ))}

        {/* The profile's zones on this map. */}
        {zoneRects(profileZones?.preferred[scene.mapId], [width, height]).map((r) => (
          <rect key={`p${r.x}/${r.y}`} {...r} className="fill-zone-preferred/16" />
        ))}
        {zoneRects(profileZones?.avoided[scene.mapId], [width, height]).map((r) => (
          <rect key={`a${r.x}/${r.y}`} {...r} className="fill-zone-avoided/16" />
        ))}
        {(display.pois ? scene.zones : []).map((zone) => (
          <Zone key={zone.id} zone={zone} unit={unit} />
        ))}
        {(display.portals ? scene.portals : []).map((portal) => (
          <g key={portal.id}>
            <circle
              cx={portal.x}
              cy={portal.y}
              r={unit * 4}
              className="fill-none stroke-fg/70"
              strokeWidth={unit / 1.5}
            >
              <title>Portal</title>
            </circle>
            {display.portalNames && portal.to && (
              <Name x={portal.x} y={portal.y + unit * 3} unit={unit} className="fill-fg/80">
                {portal.to}
              </Name>
            )}
          </g>
        ))}
        {(display.assets ? scene.stations : []).map((station) => {
          const size = station.kind === "battlestation" ? unit * 3 : unit * 1.2;
          const color = station.ours ? "fill-ok/60" : "fill-danger/60";
          return (
            <g key={station.id}>
              <rect
                x={station.x - size}
                y={station.y - size}
                width={size * 2}
                height={size * 2}
                transform={`rotate(45 ${station.x} ${station.y})`}
                className={color}
              >
                <title>
                  {station.name} ({station.kind.replaceAll("_", " ")})
                </title>
              </rect>
              {display.assetNames && station.name && (
                <Name x={station.x} y={station.y + size} unit={unit} className={color}>
                  {station.name}
                </Name>
              )}
            </g>
          );
        })}
        {entities.map((e) => {
          const color =
            entityColor[e.kind === "box" && e.detail !== "BONUS_BOX" ? "otherBox" : e.kind] ??
            "fill-muted";
          return (
            // Out of sight, remembered from before.
            <g key={e.id} opacity={e.inSight ? 1 : 0.35}>
              <rect
                x={e.x - unit}
                y={e.y - unit}
                width={unit * 2}
                height={unit * 2}
                className={color}
              >
                <title>
                  {entityName(e)}
                  {e.inSight ? "" : " (out of sight)"}
                </title>
              </rect>
              {named(display, e.kind) && (
                <Name x={e.x} y={e.y} unit={unit} className={color}>
                  {entityName(e)}
                </Name>
              )}
            </g>
          );
        })}
        {ships.map((ship) => {
          const p = at(ship, elapsed);
          const isNpc = ship.kind === "npc";
          const own = ship.kind === "pet";
          const color = isNpc || own || display.factionColors ? shipColor[ship.kind] : playerColor;
          return (
            <g key={ship.id}>
              <circle
                cx={p.x}
                cy={p.y}
                r={unit * (own ? 1 : 1.5)}
                className={color}
                strokeWidth={unit / 2}
              >
                <title>{ship.name}</title>
              </circle>
              {(isNpc ? display.npcNames : display.playerNames) && (
                <Name x={p.x} y={p.y} unit={unit} className={color.split(" ")[0] ?? color}>
                  {ship.name}
                </Name>
              )}
            </g>
          );
        })}

        {layers}

        {trail?.map((t) => (
          <polyline
            key={t.shade}
            points={t.points}
            className="fill-none stroke-accent"
            strokeOpacity={0.15 + 0.7 * t.shade}
            strokeWidth={(unit / 3) * (1 + t.shade)}
            strokeLinecap="round"
            strokeLinejoin="round"
          />
        ))}

        {display.path && scene.target && (
          <>
            {/* The way, around what's in the way: the next waypoint, then the rest. */}
            <polyline
              points={[hero, scene.target, ...scene.route].map((p) => `${p.x},${p.y}`).join(" ")}
              className="fill-none stroke-accent/60"
              strokeWidth={unit / 2}
              strokeDasharray={`${unit * 2} ${unit * 2}`}
            />
            <circle
              cx={(scene.route.at(-1) ?? scene.target).x}
              cy={(scene.route.at(-1) ?? scene.target).y}
              r={unit * 1.5}
              className="fill-none stroke-accent"
              strokeWidth={unit / 2}
            />
          </>
        )}
        <circle cx={hero.x} cy={hero.y} r={unit * 2.5} className="fill-accent" />
      </g>
      {/* Half a stroke inside the map: a stroke straddles its outline, and the half outside
      would be cut off wherever the map meets the edge of the space it's fitted into. */}
      <rect
        x={unit / 4}
        y={unit / 4}
        width={width - unit / 2}
        height={height - unit / 2}
        rx={unit * 2}
        className="pointer-events-none fill-none stroke-line"
        strokeWidth={unit / 2}
      />
    </>
  );
}

export function SpaceMap({ id, game }: { id: string; game: GameView }) {
  const profileName = useAccount(id)?.profile;
  const profile = useClient((s) => s.profiles.find((p) => p.name === profileName)?.profile);
  const flying =
    game.target !== undefined || Object.values(game.ships).some((s) => s.target !== undefined);
  // The flights count from when this update arrived.
  const elapsed = Math.max(0, useFrameTime(flying) - arrivedAt(game));
  const hero = at(game, elapsed);
  const display = useMapDisplay();
  // Taken when the update came, so the trail changes with the updates, not every frame.
  const trail = useMemo(
    () => heroTrail(id, game, display.heroTrail, arrivedAt(game)),
    [id, game, display.heroTrail],
  );

  const { mapWidth: width, mapHeight: height } = game;

  /** The map point under the pointer, or nothing beside the map. */
  const mapPoint = (event: MouseEvent<SVGSVGElement>) => {
    const matrix = event.currentTarget.getScreenCTM();
    if (!matrix) return null;
    const point = new DOMPoint(event.clientX, event.clientY).matrixTransform(matrix.inverse());
    if (point.x < 0 || point.y < 0 || point.x > width || point.y > height) return null;
    return { x: Math.round(point.x), y: Math.round(point.y) };
  };
  // Whole units: an NPC's spot on the map is drawn between updates, so it has fractions.
  const fly = (x: number, y: number) =>
    attempt("Couldn't fly there", () =>
      call({ type: "MoveHero", id, x: Math.round(x), y: Math.round(y) }),
    );
  const flyTo = (event: MouseEvent<SVGSVGElement>) => {
    const point = mapPoint(event);
    if (point) void fly(point.x, point.y);
  };

  // The menu's point: where the right-click or long press began (from the keyboard: the hero).
  const [menuAt, setMenuAt] = useState<{ x: number; y: number } | null>(null);
  const point = menuAt ?? hero;
  const npc = nearest(
    Object.values(game.ships)
      .filter((s) => s.kind === "npc")
      .map((s) => ({ ...s, ...at(s, elapsed) })),
    point,
  );
  const gate = nearest(game.portals, point);
  const box = nearest(
    Object.values(game.entities).filter((e) => e.kind === "box" || e.kind === "ore"),
    point,
  );
  const sinceLogin = game.onlineMs + elapsed;
  const act = (action: MapAction) =>
    attempt("Couldn't do that", () => call({ type: "MapAction", id, action }));

  return (
    <Menu>
      <MenuContextTrigger
        tabIndex={0}
        render={
          <svg
            viewBox={`0 0 ${width} ${height}`}
            className="max-h-full w-full cursor-crosshair outline-none"
            onClick={flyTo}
            onPointerDown={(event: PointerEvent<SVGSVGElement>) => setMenuAt(mapPoint(event))}
            role="img"
            aria-label={`Map ${game.mapName}: the hero at ${game.x} / ${game.y}. Click to fly there.`}
          />
        }
      >
        <MapDrawing
          scene={game}
          elapsed={elapsed}
          zones={profile}
          layers={<MapLayers game={game} unit={width / 400} elapsed={elapsed} />}
          trail={trail}
        />
      </MenuContextTrigger>
      <MenuContent className={popup}>
        <MenuItem className={popupItem} onSelect={() => act({ type: "repair" })}>
          Repair Ship
        </MenuItem>
        {game.focus?.attacking && (
          <MenuItem className={popupItem} onSelect={() => act({ type: "stopAttack" })}>
            Stop Attack
          </MenuItem>
        )}
        {(npc || gate || box) && <MenuSeparator className="my-1 h-px bg-line" />}
        {/* Attack and Collect fly there; the bot does the rest. */}
        {npc && (
          <MenuItem className={popupItem} onSelect={() => fly(npc.x, npc.y)}>
            Attack {npc.name}
          </MenuItem>
        )}
        {gate &&
          (sinceLogin < JUMP_AFTER_LOGIN_MS ? (
            <MenuItem className={popupItem} disabled>
              Jump blocked ({Math.floor((JUMP_AFTER_LOGIN_MS - sinceLogin) / 1000)}s)
            </MenuItem>
          ) : (
            <MenuItem className={popupItem} onSelect={() => act({ type: "jump", portal: gate.id })}>
              Jump to {gate.to ?? "portal"}
            </MenuItem>
          ))}
        {box && (
          <MenuItem className={popupItem} onSelect={() => fly(box.x, box.y)}>
            Collect {entityName(box)}
          </MenuItem>
        )}
      </MenuContent>
    </Menu>
  );
}
