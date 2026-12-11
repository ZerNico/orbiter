// The session's stats, for the account's inspector: its tabs as views the inspector's rail picks.
// Stats: the rates as a table, the deaths, then what was killed, collected, sold and looted. Items:
// the inventory's resources. Deaths, gate runs and the event rewards the server confirmed.

import { type ReactNode, useEffect, useState } from "react";
import { call, useStats } from "../client";
import type { AccountView } from "../generated/AccountView";
import type { GateRunView } from "../generated/GateRunView";
import type { StatCount } from "../generated/StatCount";
import type { StatsView } from "../generated/StatsView";
import { GameIcon, itemIcon } from "../ui/game-icon";
import { replayWindow } from "./replay-window";
import { rateRows, replayFor } from "./stats-rows";
import { Favourites, InGame } from "./stats-table";
import { attempt } from "../ui/attempt";
import { sectionLabel } from "../ui/styles";
import { compact, minSec, num } from "../ui/format";
import { boxName, itemName, npcName } from "../ui/names";

/** A row's name for people: box types in words, NPCs undecorated. */
function rowName(name: string) {
  const box = boxName(name);
  return box === name ? npcName(name) : box;
}

/** Rows by name, most first, under a heading with their sum; nothing if there are none. */
function Counts({ title, rows }: { title: string; rows: (StatCount & { icon?: string })[] }) {
  if (rows.length === 0) return null;
  const sum = rows.reduce((n, r) => n + r.count, 0);
  return (
    <section className="flex flex-col gap-1">
      <Heading title={title}>{num(sum)}</Heading>
      <div className="flex flex-col">
        {rows.map((r) => (
          <div key={r.name} className="flex items-center justify-between gap-4 py-0.5 text-xs">
            <span className="flex min-w-0 items-center gap-1.5">
              {r.icon && <GameIcon icon={r.icon} px={18} />}
              <span className="truncate text-muted">{rowName(r.name)}</span>
            </span>
            <span className="tabular-nums">{num(r.count)}</span>
          </div>
        ))}
      </div>
    </section>
  );
}

const clock = new Intl.DateTimeFormat(undefined, {
  hour: "2-digit",
  minute: "2-digit",
  second: "2-digit",
  hourCycle: "h23",
});

/** A section's heading: a title, and on the right what sums it up. */
function Heading({ title, children }: { title: string; children?: ReactNode }) {
  return (
    <h3 className={`flex justify-between gap-3 ${sectionLabel}`}>
      <span>{title}</span>
      <span className="tabular-nums">{children}</span>
    </h3>
  );
}

const empty = (text: string) => <p className="text-xs text-muted">{text}</p>;

/** The inventory's resources: now, and the change since the session
 * started (the start on hover). */
function Items({ stats }: { stats: StatsView }) {
  if (stats.resources.length === 0) return empty("No resources");
  return (
    <div className="flex flex-col">
      {stats.resources.map((r) => {
        const change = r.now - r.init;
        return (
          <div
            key={r.name}
            className="flex gap-3 py-0.5 text-xs"
            title={`${num(r.init)} at the start`}
          >
            <span className="min-w-0 flex-1 truncate text-muted">{r.name}</span>
            <span
              className={`tabular-nums ${change > 0 ? "text-ok" : change < 0 ? "text-danger" : "text-muted"}`}
            >
              {change === 0 ? "" : `${change > 0 ? "+" : ""}${num(change)}`}
            </span>
            <span className="min-w-14 text-right tabular-nums">{num(r.now)}</span>
          </div>
        );
      })}
    </div>
  );
}

/** The account's death replays, unix seconds; asked again as deaths come (a moment later, as
 * one is saved in the background). */
function useDeathReplays(id: string, deaths: number) {
  const [saved, setSaved] = useState<number[]>([]);
  useEffect(() => {
    let live = true;
    const ask = () =>
      call({ type: "DeathReplays", id }).then(
        (r) => live && setSaved(r.saved),
        () => {},
      );
    void ask();
    const later = setTimeout(() => void ask(), 3000);
    return () => {
      live = false;
      clearTimeout(later);
    };
  }, [id, deaths]);
  return saved;
}

/** Every death this session, newest first: who and their clan, where (and the gate's wave) and
 * when, and its replay (with its log) when one was saved. */
function Deaths({ account, stats }: { account: AccountView; stats: StatsView }) {
  const saved = useDeathReplays(account.id, stats.deaths);
  return (
    <div className="flex flex-col gap-2">
      <div className="flex items-center text-xs text-muted">
        <span>
          Deaths <span className="text-fg tabular-nums">{stats.deaths}</span>
        </span>
        <button
          type="button"
          className="ml-auto rounded px-1 hover:bg-hover hover:text-fg"
          onClick={() =>
            void attempt("Couldn't reset the deaths", () =>
              call({ type: "ResetDeaths", id: account.id }),
            )
          }
        >
          Reset
        </button>
      </div>
      {stats.deathList.length === 0 && empty("No deaths")}
      <div className="flex flex-col">
        {stats.deathList.map((d, i) => (
          <div key={`${d.at}-${i}`} className="flex gap-3 py-0.5 text-xs">
            <span className="min-w-0 flex-1 truncate">
              {npcName(d.killer)}
              {d.clan && <span className="text-muted"> [{d.clan}]</span>}
            </span>
            <span className="shrink-0 text-muted tabular-nums">
              {d.map || "–"}
              {d.wave !== undefined && `, wave ${d.wave}`} · {clock.format(d.at)}
            </span>
            <ReplayLinks account={account.id} saved={replayFor(saved, d.at)} />
          </div>
        ))}
      </div>
    </div>
  );
}

/** A death replay: Play in the replay window, and the frames and the log to download. */
function ReplayLinks({ account, saved }: { account: string; saved: number | undefined }) {
  if (saved === undefined) return null;
  const file = `/api/recordings/${account}-death-${saved}`;
  return (
    <span className="flex shrink-0 gap-1">
      <button
        type="button"
        className="text-muted hover:text-fg"
        title="Watch replay"
        onClick={() => void replayWindow.open({ payload: { account, saved } })}
      >
        Play
      </button>
      <a className="text-muted hover:text-fg" href={`${file}.rec`} download title="Death replay">
        rec
      </a>
      <a className="text-muted hover:text-fg" href={`${file}.log`} download title="Its log">
        log
      </a>
    </span>
  );
}

/** `4:05`. */
const minutes = (ms: number) => minSec(Math.max(0, Math.round(ms / 1000)));

/** Each gate's runs this session: what they gave in all, then each
 * run (what it gave on hover). */
function Gates({ stats }: { stats: StatsView }) {
  if (stats.gateRuns.length === 0) return empty("No runs");
  const gates = new Map<string, GateRunView[]>();
  for (const run of stats.gateRuns) gates.set(run.gate, [...(gates.get(run.gate) ?? []), run]);
  return (
    <div className="flex flex-col gap-4">
      {[...gates].map(([gate, runs]) => (
        <GateRuns key={gate} gate={gate} runs={runs} />
      ))}
    </div>
  );
}

function GateRuns({ gate, runs }: { gate: string; runs: GateRunView[] }) {
  const totals = new Map<string, number>();
  for (const run of runs) {
    for (const r of run.rewards) totals.set(r.name, (totals.get(r.name) ?? 0) + r.count);
  }
  const done = runs.filter((r) => r.completed).length;
  // Runs by part (ABG's Alpha, a Fiesta tier), oldest part first.
  const parts = new Map<string, number>();
  for (const run of runs.toReversed()) {
    if (run.part) parts.set(run.part, (parts.get(run.part) ?? 0) + 1);
  }
  return (
    <section className="flex flex-col gap-1">
      <Heading title={gate}>
        {runs.length} {runs.length === 1 ? "run" : "runs"} · {done} done
        {[...parts].map(([part, n]) => ` · ${part} ${n}`).join("")}
      </Heading>
      <div className="flex flex-col">
        {[...totals].map(([name, count]) => (
          <div key={name} className="flex justify-between gap-4 py-0.5 text-xs">
            <span className="truncate text-muted">{name}</span>
            <span className="tabular-nums">{num(count)}</span>
          </div>
        ))}
      </div>
      <div className="mt-1 flex flex-col border-t border-line pt-1">
        {runs.map((run) => (
          <div
            key={run.started}
            className="flex gap-3 py-0.5 text-xs text-muted"
            title={
              run.rewards.map((r) => `${r.name} ${num(r.count)}`).join(" · ") || "Nothing received"
            }
          >
            <span className="tabular-nums">{clock.format(run.started)}</span>
            <span className="min-w-0 flex-1 truncate">{run.part}</span>
            <span className={run.completed ? "text-ok" : run.ended === undefined ? "text-fg" : ""}>
              {run.completed ? "Completed" : run.ended === undefined ? "In progress" : "Left"}
            </span>
            <span className="w-10 text-right tabular-nums">
              {run.ended === undefined ? "–" : minutes(run.ended - run.started)}
            </span>
          </div>
        ))}
      </div>
    </section>
  );
}

/** The event rewards the server confirmed, newest first: the event and rank, then the items. */
function Events({ stats }: { stats: StatsView }) {
  if (stats.eventRewards.length === 0) return empty("No event rewards");
  return (
    <div className="flex flex-col gap-4">
      {stats.eventRewards.map((e, i) => (
        <section key={`${e.at}-${i}`} className="flex flex-col gap-1">
          <Heading title={e.event}>
            {e.rank > 0 ? `#${e.rank}` : "Unranked"} · {clock.format(e.at)}
          </Heading>
          {e.items.length === 0 && empty("No items")}
          {e.items.map((item, j) => (
            <div key={j} className="flex items-center justify-between gap-4 py-0.5 text-xs">
              <span className="flex min-w-0 items-center gap-1.5">
                {item.icon && <GameIcon icon={item.icon} px={18} />}
                <span className="truncate text-muted">{item.name}</span>
              </span>
              <span className="shrink-0 tabular-nums">
                {item.amount !== undefined
                  ? num(item.amount)
                  : item.level !== undefined
                    ? `Level ${item.level}`
                    : ""}
              </span>
            </div>
          ))}
        </section>
      ))}
    </div>
  );
}

export type SessionView =
  | "stats"
  | "favourites"
  | "inGame"
  | "items"
  | "deaths"
  | "gates"
  | "events";

/** One of the session's views: Stats, ★ (Favorites), In-Game, Items, Deaths, Gates or
 * Events. */
export function SessionPanel({ account, view }: { account: AccountView; view: SessionView }) {
  const stats = useStats(account.id);
  if (!stats) return <p className="text-xs text-muted">The session starts with the bot.</p>;
  return (
    <>
      {view === "stats" && <Overview account={account} stats={stats} />}
      {view === "favourites" && <Favourites account={account} stats={stats} />}
      {view === "inGame" && <InGame account={account} stats={stats} />}
      {view === "items" && <Items stats={stats} />}
      {view === "deaths" && <Deaths account={account} stats={stats} />}
      {view === "gates" && <Gates stats={stats} />}
      {view === "events" && <Events stats={stats} />}
    </>
  );
}

/** The rates as a table (per hour once a minute ran: before, it's a wild guess; this
 * session; the account's), the deaths, then the counts. */
function Overview({ account, stats }: { account: AccountView; stats: StatsView }) {
  const collected = [...stats.boxes, ...stats.ores.collected].toSorted((a, b) => b.count - a.count);
  const numCell = "py-0.5 pl-2 text-right tabular-nums whitespace-nowrap";
  return (
    <div className="flex flex-col gap-4">
      <section className="flex flex-col gap-1">
        <Heading title="Rates">
          <span className="font-normal tracking-normal normal-case">
            Deaths <span className="text-fg">{stats.deaths}</span> ·{" "}
            <button
              type="button"
              className="rounded text-fg hover:underline"
              onClick={() =>
                void attempt("Couldn't reset the stats", () =>
                  call({ type: "ResetStats", id: account.id }),
                )
              }
            >
              Reset
            </button>
          </span>
        </Heading>
        <table className="w-full text-xs">
          <thead className="text-[11px] text-muted">
            <tr>
              <th className="w-full" />
              <th className={`${numCell} font-medium`}>/h</th>
              <th className={`${numCell} font-medium`}>Session</th>
              <th className={`${numCell} font-medium`}>Account</th>
            </tr>
          </thead>
          <tbody>
            {rateRows(stats).map((r) => (
              <tr key={r.label} className="border-t border-line/60">
                <td className="py-0.5 text-muted">{r.label}</td>
                <td className={numCell} title={r.perHour === null ? undefined : num(r.perHour)}>
                  {r.perHour === null ? "–" : compact(r.perHour)}
                </td>
                <td className={numCell} title={num(r.earned)}>
                  +{compact(r.earned)}
                </td>
                <td className={numCell} title={r.total === null ? undefined : num(r.total)}>
                  {r.total === null ? "–" : compact(r.total)}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </section>
      <Counts title="Killed" rows={stats.kills} />
      <Counts title="Collected" rows={collected} />
      <Counts title="Received" rows={stats.ores.received} />
      <Counts title="Into lab" rows={stats.ores.lab} />
      <Counts title="Sold" rows={stats.ores.sold} />
      <Counts title="Other out" rows={stats.ores.other} />
      <Counts
        title="Looted"
        rows={stats.loot.map((r) => ({ ...r, name: itemName(r.name), icon: itemIcon(r.name) }))}
      />
    </div>
  );
}
