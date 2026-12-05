// The HUD panels, each behind its Map display toggle (and the HUD's): under the map a card of the
// ship (name, config, formation, the fight's state, effects, hull, shield, cargo, nano hull, ammo)
// and the target beside it; over the map the status line (server time and date), the P.E.T., the group
// and the boosters top right; the session's stats top left.

import type { ReactNode, Ref } from "react";
import { arrivedAt, useStats } from "../client";
import type { AccountView } from "../generated/AccountView";
import type { GameView } from "../generated/GameView";
import type { MapDisplay } from "./map-display";
import { useNow } from "../ui/now";
import { compact, hm, num, utcClock } from "../ui/format";
import { hullPercent, lowAmmo, ofMax } from "./ship-bar";
import { itemName, npcName, sentence, shipName } from "../ui/names";
import { Meter, MeterIndicator, MeterLabel, MeterTrack, MeterValue } from "@ui-sdk/react/meter";

const panel =
  "flex flex-col gap-0.5 rounded border border-line bg-bg/75 px-2 py-1 text-[10px] backdrop-blur";

function Panel({ label, children }: { label: string; children: ReactNode }) {
  return (
    <section aria-label={label} className={`${panel} w-44`}>
      {children}
    </section>
  );
}

/** A thin bar of `value` of `max`, with the value on it. */
function Bar({ value, max, color }: { value: number; max: number; color: string }) {
  return (
    <Meter value={max > 0 ? value : 0} max={max > 0 ? max : 1} format={{ style: "decimal" }}>
      <MeterTrack className="relative block h-3 overflow-hidden rounded-sm bg-line">
        <MeterIndicator className={`block h-full ${color}`} />
        <span
          aria-hidden="true"
          className="absolute inset-0 px-1 text-[9px] leading-3 tabular-nums"
        >
          {compact(value)} / {compact(max)}
        </span>
      </MeterTrack>
    </Meter>
  );
}

/** A label and its value on one line. */
function Row({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="flex justify-between gap-2">
      <span className="truncate text-muted">{label}</span>
      <span className="shrink-0 tabular-nums">{children}</span>
    </div>
  );
}

/** The fight's states' colors. */
const combatColor: Record<string, string> = {
  "Out of range": "text-warn",
  "In range": "text-danger",
  Escaped: "text-orange-400",
  DMZ: "text-fg/70",
};

/** `ability_aegis_hp-repair` as "hp repair": the item's own part of its id. */
function abilityName(item: string) {
  return (item.split("_").at(-1) ?? item).replaceAll("-", " ");
}

const chip =
  "relative inline-flex h-4 max-w-full shrink-0 items-center overflow-hidden rounded border border-line px-1 text-[9px]";

/** The item bar's timers (an ability on, or cooling down), counted down between updates, and
 * the effects on the ship. */
function Effects({ game }: { game: GameView }) {
  const now = useNow(game.timers.length > 0, 250);
  const elapsed = Math.max(0, now - arrivedAt(game));
  const timers = game.timers
    .map((t) => ({ ...t, left: t.leftMs - elapsed }))
    .filter((t) => t.left > 0);
  if (timers.length === 0 && game.effects.length === 0) return null;
  return (
    <div className="flex min-w-0 flex-wrap gap-1">
      {timers.map((t) => (
        <span
          key={t.item}
          title={`${t.item}: ${t.active ? "on" : "cooling down"}`}
          className={`${chip} ${t.active ? "text-ok" : "text-muted"}`}
        >
          <span
            aria-hidden="true"
            className={`absolute inset-y-0 left-0 ${t.active ? "bg-ok/20" : "bg-line/60"}`}
            style={{
              width: `${t.maxMs > 0 ? Math.min(100, (t.left / t.maxMs) * 100) : 0}%`,
            }}
          />
          <span className="relative">
            {abilityName(t.item)} <span className="tabular-nums">{Math.ceil(t.left / 1000)}s</span>
          </span>
        </span>
      ))}
      {game.effects.map((e) => (
        <span key={e} title={e} className={`${chip} text-muted`}>
          <span className="truncate">{sentence(e)}</span>
        </span>
      ))}
    </div>
  );
}

/** A labeled meter of the ship bar: `value` of `max` in full on its track; dimmed and empty
 * with no reading (`max` none). */
function BarMeter({
  label,
  value = 0,
  max,
  color,
}: {
  label: string;
  value?: number;
  max?: number;
  color: string;
}) {
  const known = max != null;
  return (
    <Meter
      value={known && max > 0 ? value : 0}
      max={known && max > 0 ? max : 1}
      format={() => (known ? ofMax(value, max) : "")}
      className={`grid min-w-0 grid-cols-[2.75rem_minmax(0,1fr)] items-center gap-1.5 ${known ? "" : "opacity-40"}`}
    >
      <MeterLabel className="text-muted">{label}</MeterLabel>
      <MeterTrack className="relative block h-4 overflow-hidden rounded bg-line">
        <MeterIndicator className={`absolute inset-y-0 left-0 ${color}`} />
        <MeterValue className="relative block truncate px-1.5 leading-4 tabular-nums" />
      </MeterTrack>
    </Meter>
  );
}

/** A side of the ship bar; the line on its left is clipped away when it starts a row. */
const side = "flex min-w-0 flex-col gap-1.5 border-l border-line px-3";

/** The ship: its name, the hero's (as the Map display has it), config and formation, the fight's
 * state and the effects; then its hull, shield, cargo and nano hull; then the ammo (the Ammo
 * panel's), the one in use outlined, low laser ammo in the warning tone. */
function ShipSide({ game, display }: { game: GameView; display: MapDisplay }) {
  const hero = display.heroPanel;
  const name = !display.heroName
    ? null
    : display.heroClanTag && game.clanTag
      ? `[${game.clanTag}] ${game.heroName}`
      : game.heroName;
  const setup = [
    display.heroConfig && game.config != null && `Config ${game.config}`,
    display.heroFormation && game.formation && itemName(game.formation),
  ].filter(Boolean);
  const state = display.heroCombatState ? game.combatState : null;
  const ammo = display.ammoPanel ? game.ammo : [];
  if (!hero && ammo.length === 0) return null;
  return (
    <section
      aria-label="Ship"
      className={`${side} ${hero ? "flex-[5_1_24rem]" : "flex-[0_1_auto] justify-center"}`}
    >
      {hero && (
        <>
          <div className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1">
            <span className="font-semibold">{shipName(game.ship)}</span>
            {name && <span className="text-accent">{name}</span>}
            {setup.length > 0 && <span className="text-muted">{setup.join(" · ")}</span>}
            {state && (
              <span
                className={`rounded-full border border-current/40 px-1.5 text-[10px] ${combatColor[state] ?? "text-muted"}`}
              >
                {state}
              </span>
            )}
            <Effects game={game} />
          </div>
          <div className="grid grid-cols-2 gap-x-3 gap-y-1">
            <BarMeter
              label="Hull"
              value={game.hitpoints}
              max={game.hitpointsMax}
              color="bg-ok/55"
            />
            <BarMeter
              label="Shield"
              value={game.shield}
              max={game.shieldMax}
              color="bg-accent/55"
            />
            <BarMeter label="Cargo" value={game.cargo} max={game.cargoMax} color="bg-warn/55" />
            {display.heroNanoBar && game.nanoHullMax > 0 && (
              <BarMeter
                label="Nano"
                value={game.nanoHull}
                max={game.nanoHullMax}
                color="bg-ok/30"
              />
            )}
          </div>
        </>
      )}
      {ammo.length > 0 && (
        <div aria-label="Ammo" className="flex flex-wrap gap-1.5">
          {ammo.map((a) => (
            <span
              key={a.item}
              title={a.selected ? "In use" : undefined}
              className={`rounded border px-1.5 tabular-nums ${
                a.selected ? "border-accent" : lowAmmo(a) ? "border-warn/45" : "border-line"
              } ${lowAmmo(a) ? "text-warn" : ""}`}
            >
              {itemName(a.item)} {num(a.count)}
            </span>
          ))}
        </div>
      )}
    </section>
  );
}

/** What the hero fights or has selected: its name, attacking or locked, its hull left, then its
 * hull (red while attacking) and shield; with none, dimmed empty meters of the same size. */
function TargetSide({ game }: { game: GameView }) {
  const f = game.focus;
  const percent = f ? hullPercent(f.hull, f.hullMax) : null;
  return (
    <section aria-label="Target" className={`${side} flex-[4_1_16rem]`}>
      <div className="flex min-w-0 flex-wrap items-baseline gap-x-2">
        {!f ? (
          <span className="text-muted">No target</span>
        ) : (
          <>
            <span className="font-semibold">{npcName(f.name)}</span>
            <span className="text-muted tabular-nums">
              <span className={f.attacking ? "text-danger" : ""}>
                {f.attacking ? "attacking" : "locked"}
              </span>
              {percent !== null && ` · ${percent}%`}
            </span>
          </>
        )}
      </div>
      <BarMeter
        label="Hull"
        value={f?.hull}
        max={f?.hullMax}
        color={f?.attacking ? "bg-danger/55" : "bg-ok/55"}
      />
      <BarMeter
        label="Shield"
        value={f?.shield}
        max={f?.shieldMax ? f.shieldMax : undefined}
        color="bg-accent/55"
      />
    </section>
  );
}

function PetPanel({ game }: { game: GameView }) {
  const pet = game.pet;
  if (!pet) return null;
  return (
    <Panel label="P.E.T.">
      <div className="flex justify-between gap-2">
        <span className="truncate font-semibold">{pet.name || "P.E.T."}</span>
        {pet.level > 0 && <span className="text-muted">Lvl {pet.level}</span>}
      </div>
      {pet.hullMax > 0 && <Bar value={pet.hull} max={pet.hullMax} color="bg-ok/60" />}
      {pet.shieldMax > 0 && <Bar value={pet.shield} max={pet.shieldMax} color="bg-accent/60" />}
      {pet.fuelMax > 0 && <Bar value={pet.fuel} max={pet.fuelMax} color="bg-warn/60" />}
    </Panel>
  );
}

function GroupPanel({ game, names }: { game: GameView; names: boolean }) {
  const group = game.group;
  if (!group || group.members.length === 0) return null;
  return (
    <Panel label="Group">
      {group.members.map((m, i) => (
        <Row key={m.id} label={names ? m.name : `Member ${i + 1}`}>
          <span className={m.loggedOut ? "text-muted" : ""}>
            {m.id === group.leader ? "★ " : ""}
            {m.loggedOut ? "offline" : m.map}
          </span>
        </Row>
      ))}
    </Panel>
  );
}

function BoosterPanel({ game }: { game: GameView }) {
  if (game.boosters.length === 0) return null;
  return (
    <Panel label="Boosters">
      {game.boosters.map((b) => (
        <Row key={b.loot} label={itemName(b.loot)}>
          {hm(b.leftS)}
        </Row>
      ))}
    </Panel>
  );
}

function StatsPanel({ account }: { account: AccountView }) {
  const stats = useStats(account.id);
  if (!stats) return null;
  const rows = [
    ["Credits", stats.credits],
    ["Uridium", stats.uridium],
    ["Experience", stats.experience],
    ["Honor", stats.honor],
  ] as const;
  return (
    <Panel label="Stats">
      {rows.map(([label, gain]) => (
        <Row key={label} label={label}>
          {compact(gain.earned)}
          <span className="text-muted"> · {compact(gain.perHour)}/h</span>
        </Row>
      ))}
    </Panel>
  );
}

/** `18:30` and `2026-12-04` of the server's clock (read as UTC). */
function clock(ms: number) {
  return { date: new Date(ms).toISOString().slice(0, 10), time: utcClock(ms) };
}

/** The status line: the server's date and time, counted on from the update by `elapsed`. */
function StatusLine({
  game,
  display,
  elapsed,
}: {
  game: GameView;
  display: MapDisplay;
  elapsed: number;
}) {
  if (game.serverClock == null || (!display.serverDate && !display.serverTime)) return null;
  const { date, time } = clock(game.serverClock + elapsed);
  return (
    <Panel label="Status line">
      {display.serverDate && <Row label="Server date">{date}</Row>}
      {display.serverTime && <Row label="Server time">{time}</Row>}
    </Panel>
  );
}

/** The panels on the map's right, under its buttons. */
export function RightPanels({
  game,
  display,
  elapsed,
}: {
  game: GameView;
  display: MapDisplay;
  elapsed: number;
}) {
  if (!display.hud) return null;
  return (
    <div className="flex flex-col items-end gap-1 max-md:hidden">
      <StatusLine game={game} display={display} elapsed={elapsed} />
      {display.petPanel && <PetPanel game={game} />}
      {display.groupPanel && <GroupPanel game={game} names={display.groupMemberNames} />}
      {display.boosterPanel && <BoosterPanel game={game} />}
    </div>
  );
}

/** The panels on the map's left, under the HUD's labels. */
export function LeftPanels({ account, display }: { account: AccountView; display: MapDisplay }) {
  if (!display.hud || !display.statsPanel) return null;
  return (
    <div className="max-md:hidden">
      <StatsPanel account={account} />
    </div>
  );
}

/** Under the map, as wide: a card of the ship and the target (each behind its Map display
 * toggle), side by side, the target under the ship when narrow. Nothing when all of it is off. */
export function ShipStrip({
  game,
  display,
  ref,
  width,
  className = "",
}: {
  game: GameView;
  display: MapDisplay;
  ref?: Ref<HTMLDivElement>;
  width?: number;
  className?: string;
}) {
  const ship = display.heroPanel || (display.ammoPanel && game.ammo.length > 0);
  if (!display.hud || (!ship && !display.targetPanel)) return null;
  return (
    <div
      ref={ref}
      style={{ width }}
      className={`shrink-0 overflow-hidden rounded-md border border-line bg-panel py-2 text-[11px] ${className}`}
    >
      <div className="-ml-px flex flex-wrap gap-y-2">
        <ShipSide game={game} display={display} />
        {display.targetPanel && <TargetSide game={game} />}
      </div>
    </div>
  );
}
