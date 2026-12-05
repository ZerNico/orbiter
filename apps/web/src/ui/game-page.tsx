// The parts the In-Game Windows and Events pages share: a list badge, the one-line summary of
// key numbers, a banner, cards for things that fill (a bar from their `have / need` cell),
// and the In-Game Windows' chips, coins, bars, rings and numbers.

import { Meter as BaseMeter, MeterIndicator, MeterTrack } from "@ui-sdk/react/meter";
import type { ReactNode } from "react";
import type { Badge } from "../generated/Badge";
import { GameIcon } from "./game-icon";
import type { Chip as ChipData } from "../generated/Chip";
import type { Coin as CoinKind } from "../generated/Coin";
import type { Fill } from "../generated/Fill";
import type { Money } from "../generated/Money";
import type { Tone } from "../generated/Tone";
import { compact, duration, num } from "./format";

/** A list row's badge: green when something can be collected or claimed now. */
export function CountBadge({ badge }: { badge: Badge }) {
  return (
    <span
      className={`shrink-0 rounded-full px-1.5 text-[10px] leading-4 font-medium tabular-nums ${
        badge.ready ? "bg-ok/15 text-ok" : "bg-accent/15 text-accent"
      }`}
    >
      {badge.text}
    </span>
  );
}

/** Key numbers in a line: `Label value · Label value`, wrapping when narrow. */
export function Summary({ items }: { items: [string, string][] }) {
  if (!items.length) return null;
  return (
    <p className="flex flex-wrap gap-x-4 gap-y-0.5 text-xs">
      {items.map(([label, value], i) => (
        <span key={`${label}${i}`} className="min-w-0 truncate" title={`${label}: ${value}`}>
          <span className="text-muted">{label}</span> <span className="tabular-nums">{value}</span>
        </span>
      ))}
    </p>
  );
}

/** Why the page's actions can't be used, and what to do. */
export function Banner({ children }: { children: ReactNode }) {
  return <p className="rounded-md bg-warn/10 px-2.5 py-1.5 text-xs text-warn">{children}</p>;
}

/** `12 / 34`, `1,200 / 5,000 (24%)`: what fills, of what. */
const FILL = /^([\d,]+) \/ ([\d,]+)/;

function fill(cell: string): [number, number] | null {
  const m = FILL.exec(cell);
  if (!m) return null;
  const [have, need] = [Number(m[1]!.replaceAll(",", "")), Number(m[2]!.replaceAll(",", ""))];
  return need > 0 ? [have, need] : null;
}

/** A state worth seeing: ready, to claim, complete (not `claimed`, already done). */
const GOOD = /ready|● claim|claimable|^complete|^collect$|^active$/i;

function Bar({ have, need }: { have: number; need: number }) {
  const pct = Math.min(100, Math.round((have / need) * 100));
  return (
    <div
      role="meter"
      aria-valuenow={have}
      aria-valuemax={need}
      className="h-1.5 overflow-hidden rounded-full bg-white/7"
    >
      <div
        className={`h-full rounded-full ${pct >= 100 ? "bg-ok" : "bg-accent"}`}
        style={{ width: `${pct}%` }}
      />
    </div>
  );
}

type CardRow = { key: string; cells: string[]; mark?: boolean; icon?: string | null };

/**
 * Rows as cards: the icon and first cell the title, the last the state, the first `have / need`
 * cell a bar, the rest a line of details; `renderActions` at the card's foot.
 */
export function Cards({
  columns,
  rows,
  empty,
  renderActions,
}: {
  columns: string[];
  rows: CardRow[];
  empty: string;
  renderActions?: (row: CardRow) => ReactNode;
}) {
  if (!rows.length)
    return (
      <p className="rounded-lg border border-line px-3 py-4 text-center text-muted">
        {empty || "Nothing here yet"}
      </p>
    );
  return (
    <div className="grid grid-cols-[repeat(auto-fill,minmax(13rem,1fr))] gap-2">
      {rows.map((row) => {
        const last = row.cells.length - 1;
        const state = last > 0 ? row.cells[last]! : "";
        const barAt = row.cells.findIndex((c, i) => i > 0 && i < last && fill(c));
        const bar = barAt > 0 ? fill(row.cells[barAt]!) : null;
        const details = row.cells
          .map((c, i) => [columns[i] ?? "", c, i] as const)
          .filter(([, c, i]) => i > 0 && i < last && c && c !== "–");
        const good = row.mark || GOOD.test(state);
        const foot = renderActions?.(row);
        return (
          <div
            key={row.key}
            className={`flex min-w-0 flex-col gap-1.5 rounded-lg border bg-panel px-2.5 py-2 ${
              good ? "border-ok/40" : "border-line"
            }`}
          >
            <div className="flex min-w-0 items-center justify-between gap-2">
              <span className="flex min-w-0 items-center gap-2">
                {row.icon && <GameIcon icon={row.icon} px={30} />}
                <span className="truncate font-medium" title={row.cells[0]}>
                  {row.cells[0]}
                </span>
              </span>
              {state && state !== "–" && (
                <span
                  className={`shrink-0 truncate rounded-full px-1.5 text-[11px] leading-4 ${
                    good ? "bg-ok/15 text-ok" : "text-muted"
                  }`}
                >
                  {state}
                </span>
              )}
            </div>
            {bar && <Bar have={bar[0]} need={bar[1]} />}
            {details.length > 0 && (
              <p className="flex flex-wrap gap-x-3 text-xs">
                {details.map(([label, value, i]) => (
                  <span key={i} className="min-w-0 whitespace-pre-line">
                    <span className="text-muted">{label}</span>{" "}
                    <span className="tabular-nums">{value}</span>
                  </span>
                ))}
              </p>
            )}
            {foot && <div className="mt-auto flex flex-wrap gap-1.5 pt-0.5">{foot}</div>}
          </div>
        );
      })}
    </div>
  );
}

// The In-Game Windows' parts: chips, coins, bars, rings and numbers as the pages show them.

export const toneText: Record<Tone, string> = {
  none: "",
  ok: "text-ok",
  run: "text-accent",
  warn: "text-warn",
  bad: "text-danger",
  mute: "text-muted",
};

const toneChip: Record<Tone, string> = {
  none: "bg-white/6 text-muted",
  ok: "bg-ok/15 text-ok",
  run: "bg-accent/16 text-accent",
  warn: "bg-warn/14 text-warn",
  bad: "bg-danger/14 text-danger",
  mute: "border border-line text-muted",
};

const toneBar: Record<Tone, string> = {
  none: "bg-accent",
  ok: "bg-ok",
  run: "bg-accent",
  warn: "bg-warn",
  bad: "bg-danger",
  mute: "bg-white/25",
};

export function Tag({ chip }: { chip: ChipData }) {
  return (
    <span
      className={`inline-flex h-[18px] shrink-0 items-center rounded-full px-[7px] text-[10.5px] whitespace-nowrap tabular-nums ${toneChip[chip.tone]}`}
    >
      {chip.text}
    </span>
  );
}

const COIN: Record<CoinKind, { letter: string; bg: string; text: string }> = {
  credits: { letter: "C", bg: "bg-credits", text: "text-credits" },
  uridium: { letter: "U", bg: "bg-uridium", text: "text-uridium" },
};

function Coin({ coin }: { coin: CoinKind }) {
  return (
    <span
      aria-label={coin}
      className={`inline-grid size-3 shrink-0 place-items-center rounded-full text-[8px] leading-none font-bold text-black ${COIN[coin].bg}`}
    >
      {COIN[coin].letter}
    </span>
  );
}

/** A coin and its amount; `tinted`: the number in the coin's colour (a wallet). */
export function MoneyText({
  money,
  tinted,
  short,
}: {
  money: Money;
  tinted?: boolean;
  short?: boolean;
}) {
  const amount = Number.isInteger(money.amount)
    ? short
      ? compact(money.amount)
      : num(money.amount)
    : String(money.amount);
  return (
    <span className="inline-flex items-center gap-1 tabular-nums">
      <Coin coin={money.coin} />
      <span className={tinted ? COIN[money.coin].text : ""}>{amount}</span>
    </span>
  );
}

/** A bar: `have` of `need`, coloured by its tone. */
export function Meter({ fill: f, thick }: { fill: Fill; thick?: boolean }) {
  return (
    <BaseMeter
      value={f.need > 0 ? f.have : 0}
      max={f.need > 0 ? f.need : 1}
      format={{ style: "decimal" }}
      getValueLabel={() => `${num(f.have)} of ${num(f.need)}`}
    >
      <MeterTrack
        className={`block ${thick ? "h-2" : "h-[5px]"} overflow-hidden rounded-full bg-line`}
      >
        <MeterIndicator className={`block h-full rounded-full ${toneBar[f.tone]}`} />
      </MeterTrack>
    </BaseMeter>
  );
}

/** A ring counting down: full when the total is unknown; amber under 15 minutes. */
export function Ring({
  left,
  total,
  size = 44,
}: {
  left: number;
  total: number | null;
  size?: number;
}) {
  const pct = total ? Math.min(100, (left / total) * 100) : 100;
  const color = left < 900 ? "var(--color-warn)" : "var(--color-accent)";
  return (
    <div
      className="grid shrink-0 place-items-center rounded-full"
      style={{
        width: size,
        height: size,
        background: `conic-gradient(${color} ${pct}%, rgb(255 255 255 / 0.08) 0)`,
      }}
    >
      <div
        className="col-start-1 row-start-1 rounded-full bg-surface"
        style={{ width: size - (size > 80 ? 12 : 8), height: size - (size > 80 ? 12 : 8) }}
      />
      <b
        className={`col-start-1 row-start-1 z-1 font-semibold tabular-nums ${size > 80 ? "text-xl" : "text-[11px]"}`}
      >
        {duration(left)}
      </b>
    </div>
  );
}
