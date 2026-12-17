// The Scheduler page, laid out as a calendar week: days across, hours down, labelled blocks. Pick
// an activity (what the bot does: a module on a map, maybe on another profile, or off) and drag in
// the calendar; right-drag erases. Empty hours log out or pause. Schedules are shared by every
// account; each account starts its own scheduler. Hours are local time.

import { Popover, PopoverContent, PopoverTrigger } from "@ui-sdk/react/popover";
import { PencilIcon } from "lucide-react";
import { useState, type PointerEvent } from "react";
import { call, useClient } from "../client";
import type { AccountView } from "../generated/AccountView";
import type { Brush } from "../generated/Brush";
import type { ModuleKind } from "../generated/ModuleKind";
import type { Profile } from "../generated/Profile";
import type { Schedule } from "../generated/Schedule";
import { Button } from "../ui/button";
import { popup } from "../ui/styles";
import { useLatestSave } from "../ui/latest-save";
import { Checkbox, Choice, type Save, section } from "./fields";
import { MAPS, mapName } from "./maps";
import { attempt } from "../ui/attempt";
import { useNow } from "../ui/now";
import { Pill } from "../ui/pill";
import { TextField } from "../ui/text-field";
import { pad } from "../ui/format";
import { LibraryBar } from "./library-bar";

const DAYS = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const HOURS = Array.from({ length: 24 }, (_, h) => h);
/** An hour's height in the calendar, px. */
const ROW = 18;
/** The modules by name. */
export const MODULES: Record<ModuleKind, string> = {
  patrol: "Patrol",
  collect: "Collect",
  npcKiller: "NPC Killer",
  killCollect: "Kill & Collect",
  galaxyGate: "Galaxy Gate",
  vortexOfTerror: "Vortex of Terrors",
  vortexOfGreed: "Vortex of Greed",
  labyrinth: "Labyrinth module",
  voyagersAscent: "Voyager's Ascent",
  trinityTrials: "Trinity Trials",
  gauntletOfPlutus: "Gauntlet of Plutus",
  mimesisMutiny: "Mimesis Mutiny",
  kristallonApotheosis: "Kristallon Apotheosis",
  fiestaGate: "Fiesta Gate",
  follow: "Follow",
  spaceball: "Spaceball",
  unknownMap: "???-Traveller",
  cubikon: "Cubikon",
  palladium: "Palladium",
  zen: "Zen",
  hitac: "Hitac Assault",
  behemoth: "Behemoth Module",
  invoke: "Invoke Module",
  strokelight: "Strokelight",
  quest: "Quest",
  trainBuilder: "Train Builder",
  dailyQuests: "Daily Quests",
  treacherousDomain: "Treacherous Domain",
  hades: "Hades Gate",
  lowGate: "LoW Gate",
  quarantine: "Quarantine",
  eternalBlacklight: "Eternal Blacklight",
  eternalBlacklightHagel: "Eternal Blacklight (Hagel)",
  galaxyTrekDailies: "Galaxy Trek Dailies",
  deepSpaceEchoes: "Deep Space Echoes",
  pvp: "PvP Module",
  trainwreck: "Trainwreck",
  pvpHelper: "PvP Helper (idle module)",
  baseBuilder: "Base Builder",
  baseDefend: "Base Defend",
  baseDestroyer: "Base Destroyer",
};
/** Run activities' colours, by their place; off ones are grey. */
const PALETTE = ["#4f8ef7", "#3fb97a", "#e0a33a", "#c86ad8", "#2bb3c0", "#e56b6b", "#8f9cf2"];
const OFF = "#6b6b74";
const ERASER = -1;

/** An activity's name: its label, else "NPC Killer · 2-3", else "Off". */
function activityName(brush: Brush, profile: Profile) {
  if (brush.label.trim()) return brush.label.trim();
  if (!brush.run) return "Off";
  const module = MODULES[brush.module ?? profile.module];
  const map = brush.workingMap === null ? "" : ` · ${mapName(brush.workingMap)}`;
  const other = brush.profile ? ` · ${brush.profile}` : "";
  return `${module}${map}${other}`;
}

function colour(schedule: Schedule, index: number) {
  const brush = schedule.brushes[index];
  if (!brush?.run) return OFF;
  const run = schedule.brushes.slice(0, index + 1).filter((b) => b.run).length - 1;
  return PALETTE[run % PALETTE.length] ?? OFF;
}

const store = (name: string, schedule: Schedule) =>
  attempt("Couldn't save the schedule", () => call({ type: "SaveSchedule", name, schedule }));

/** The hour cell under the pointer, under any block there. */
function cellAt(e: PointerEvent<HTMLDivElement>) {
  const under = document.elementsFromPoint(e.clientX, e.clientY);
  const cell = under.find((el) => el instanceof HTMLElement && el.dataset.cell !== undefined);
  return cell instanceof HTMLElement ? Number(cell.dataset.cell) : null;
}

/** The hours a paint drag from `from` to `to` covers: those between them, on every day between
 * them (a drag across days paints the same hours on each). */
function span(from: number, to: number) {
  const days = [Math.floor(from / 24), Math.floor(to / 24)].toSorted((a, b) => a - b);
  const hours = [from % 24, to % 24].toSorted((a, b) => a - b);
  const cells: number[] = [];
  for (let d = days[0] ?? 0; d <= (days[1] ?? 0); d++) {
    for (let h = hours[0] ?? 0; h <= (hours[1] ?? 0); h++) cells.push(d * 24 + h);
  }
  return cells;
}

/** A block being moved or resized: which, how, and where the pointer took it from and to. */
type Move = {
  brush: number;
  day: number;
  start: number;
  end: number;
  edge: "move" | "top" | "bottom";
  from: number;
  to: number;
};

/** Where `move` puts its block: its day, first hour and the hour after its last. */
function moved(move: Move) {
  const { day, start, end, edge, from, to } = move;
  const toDay = Math.floor(to / 24);
  const toHour = to % 24;
  if (edge === "top") return { day, start: Math.min(toHour, end - 1), end };
  if (edge === "bottom") return { day, start, end: Math.max(toHour + 1, start + 1) };
  const length = end - start;
  const first = Math.min(Math.max(start + toHour - (from % 24), 0), 24 - length);
  return { day: toDay, start: first, end: first + length };
}

/** Now, as a cell of the week and how far into its hour (0–1). */
function nowInWeek() {
  const now = new Date();
  const day = (now.getDay() + 6) % 7;
  return { day, hour: now.getHours() + now.getMinutes() / 60 };
}

export function SchedulerPage({
  profile,
  account,
  save,
}: {
  profile: Profile;
  account: AccountView | undefined;
  save: Save;
}) {
  const schedules = useClient((s) => s.schedules);
  const active = profile.scheduler.schedule;
  const open = schedules.find((s) => s.name === active);

  const use = (name: string | null) => section(save, "scheduler")({ schedule: name });

  return (
    <div className="flex flex-col gap-3">
      <LibraryBar
        noun="schedule"
        label="Schedule"
        names={schedules.map((s) => s.name)}
        active={active}
        none="(none)"
        use={use}
        create={async (name, copy) => {
          const schedule: Schedule =
            copy && open
              ? open.schedule
              : { notes: "", brushes: [], week: Array.from({ length: 168 }, () => null) };
          await call({ type: "SaveSchedule", name, schedule });
          use(name);
        }}
        rename={(name, to) => call({ type: "RenameSchedule", name, to })}
        remove={(name) => call({ type: "DeleteSchedule", name })}
        removeDetail="Profiles on it are left without a schedule. This can't be undone."
      >
        {open && <UseSchedule profile={profile} account={account} save={save} />}
      </LibraryBar>

      {open ? (
        <Week
          key={open.name}
          name={open.name}
          schedule={open.schedule}
          profile={profile}
          save={save}
        />
      ) : (
        <p className="text-muted">Create a schedule (New) to plan the week.</p>
      )}
    </div>
  );
}

/** Whether the profile's accounts follow the schedule, and what the open account does now. */
function UseSchedule({
  profile,
  account,
  save,
}: {
  profile: Profile;
  account: AccountView | undefined;
  save: Save;
}) {
  const on = profile.scheduler.enabled;
  const status = account?.scheduler;
  return (
    <span className="ml-auto flex items-center gap-3">
      {on && status && (
        <span className="flex items-center gap-1.5 text-xs text-muted">
          <span
            aria-hidden="true"
            className={`size-1.5 rounded-full ${status.startsWith("Running") ? "bg-ok" : "bg-muted/60"}`}
          />
          {account?.name}: {status}
        </span>
      )}
      <Checkbox checked={on} onChange={(enabled) => section(save, "scheduler")({ enabled })}>
        Use schedule
      </Checkbox>
    </span>
  );
}

function Week({
  name,
  schedule,
  profile,
  save,
}: {
  name: string;
  schedule: Schedule;
  profile: Profile;
  save: Save;
}) {
  const profiles = useClient((s) => s.profiles);
  const [picked, setPicked] = useState(schedule.brushes.length > 0 ? 0 : ERASER);
  const [drag, setDrag] = useState<{ from: number; to: number; erase: boolean } | null>(null);
  const [move, setMove] = useState<Move | null>(null);
  const [hover, setHover] = useState<number | null>(null);
  const now = useNow(true, 60_000, nowInWeek);
  const held = schedule.brushes[picked] ? picked : ERASER;
  const sent = useLatestSave<Schedule>();
  const newest = () => sent.newest(name, schedule);
  function update(change: (now: Schedule) => Schedule) {
    const next = change(newest());
    void sent.send(name, next, () => store(name, next));
  }

  /** The week with `cells` painted with the activity in hand (or erased). */
  function painted(cells: Iterable<number>, erase: boolean, base = schedule) {
    const week = [...base.week];
    for (const cell of cells) week[cell] = erase || held === ERASER ? null : held;
    return { ...base, week };
  }
  const paint = (cells: number[], erase = false) => update((s) => painted(cells, erase, s));

  /** The week with `move`'s block where the pointer took it. */
  function shifted(m: Move, base = schedule) {
    const week = [...base.week];
    for (let h = m.start; h < m.end; h++) week[m.day * 24 + h] = null;
    const to = moved(m);
    for (let h = to.start; h < to.end; h++) week[to.day * 24 + h] = m.brush;
    return week;
  }
  const week = move
    ? shifted(move)
    : drag
      ? painted(span(drag.from, drag.to), drag.erase).week
      : schedule.week;

  function addActivity() {
    const next: Brush = { run: true, profile: null, module: null, workingMap: null, label: "" };
    setPicked(newest().brushes.length);
    update((s) => ({ ...s, brushes: [...s.brushes, next] }));
  }

  function removeActivity(index: number) {
    update((s) => ({
      ...s,
      brushes: s.brushes.filter((_, i) => i !== index),
      week: s.week.map((b) => (b === null || b === index ? null : b > index ? b - 1 : b)),
    }));
    setPicked(ERASER);
  }

  const edit = (index: number, change: Partial<Brush>) =>
    update((s) => ({
      ...s,
      brushes: s.brushes.map((b, i) => (i === index ? { ...b, ...change } : b)),
    }));

  const hoverText = (() => {
    if (hover === null) return "";
    const h = hover % 24;
    const b = schedule.week[hover];
    const it = b !== null && b !== undefined ? schedule.brushes[b] : undefined;
    const what = it
      ? activityName(it, profile)
      : profile.scheduler.logoutWhenOff
        ? "empty (logged out)"
        : "empty (paused)";
    return `${DAYS[Math.floor(hover / 24)]} ${pad(h)}:00–${pad(h + 1)}:00 · ${what}`;
  })();

  return (
    <>
      <div className="flex flex-wrap items-center gap-1.5">
        {schedule.brushes.map((b, i) => (
          <span
            key={i}
            className={`inline-flex h-7 items-center rounded-md border text-xs ${
              held === i ? "border-accent bg-accent/15" : "border-line hover:bg-hover"
            }`}
          >
            <button
              type="button"
              onClick={() => setPicked(i)}
              className="flex h-full items-center gap-1.5 pl-2"
            >
              <span
                className="size-2.5 rounded-sm"
                style={{ backgroundColor: colour(schedule, i) }}
              />
              {activityName(b, profile)}
            </button>
            <ActivityEditor
              brush={b}
              profiles={profiles.map((p) => p.name)}
              onEdit={(change) => edit(i, change)}
              onRemove={() => removeActivity(i)}
            />
          </span>
        ))}
        <button
          type="button"
          onClick={addActivity}
          className="h-7 rounded-md border border-dashed border-line px-2 text-xs text-muted hover:text-fg"
        >
          + Activity
        </button>
        <Pill pressed={held === ERASER} onPick={() => setPicked(ERASER)}>
          Eraser
        </Pill>
        <span className="ml-auto">
          <Checkbox
            checked={profile.scheduler.logoutWhenOff}
            onChange={(logoutWhenOff) => section(save, "scheduler")({ logoutWhenOff })}
          >
            Log out when off
          </Checkbox>
        </span>
      </div>

      <div
        className="grid touch-none grid-cols-[2.5rem_repeat(7,1fr)] text-[11px] select-none"
        onContextMenu={(e) => e.preventDefault()}
        onPointerDown={(e) => {
          const cell = cellAt(e);
          if (cell === null || (e.button !== 0 && e.button !== 2)) return;
          const block = e.target instanceof HTMLElement ? e.target.closest("[data-block]") : null;
          if (block instanceof HTMLElement) {
            const at = (key: string) => Number(block.dataset[key]);
            const [brush, day, start, end] = [at("brush"), at("day"), at("start"), at("end")];
            // Right-click a block: it goes.
            if (e.button === 2) {
              const hours = Array.from({ length: end - start }, (_, i) => day * 24 + start + i);
              paint(hours, true);
              return;
            }
            const edge = (e.target as HTMLElement).dataset.edge;
            e.currentTarget.setPointerCapture(e.pointerId);
            setMove({
              brush,
              day,
              start,
              end,
              edge: edge === "top" || edge === "bottom" ? edge : "move",
              from: cell,
              to: cell,
            });
            return;
          }
          e.currentTarget.setPointerCapture(e.pointerId);
          setDrag({ from: cell, to: cell, erase: e.button === 2 });
        }}
        onPointerMove={(e) => {
          const cell = cellAt(e);
          setHover(cell);
          if (cell === null) return;
          if (move && move.to !== cell) setMove({ ...move, to: cell });
          if (drag && drag.to !== cell) setDrag({ ...drag, to: cell });
        }}
        onPointerLeave={() => setHover(null)}
        onPointerUp={() => {
          if (move) {
            // A click on a block picks its activity; a drag moves or resizes it.
            if (move.to === move.from) setPicked(move.brush);
            else update((s) => ({ ...s, week: shifted(move, s) }));
            setMove(null);
          }
          if (drag) {
            paint(span(drag.from, drag.to), drag.erase);
            setDrag(null);
          }
        }}
      >
        <span />
        {DAYS.map((day, d) => (
          <button
            key={day}
            type="button"
            title={`Paint all of ${day}`}
            onClick={() => paint(HOURS.map((h) => d * 24 + h))}
            className={`h-6 hover:text-fg ${d === now.day ? "font-semibold text-fg" : "text-muted"}`}
          >
            {day}
          </button>
        ))}
        <div className="relative" style={{ height: ROW * 24 }}>
          {HOURS.filter((h) => h % 2 === 0).map((h) => (
            <span
              key={h}
              className="absolute right-2 -translate-y-1/2 text-muted"
              style={{ top: h * ROW }}
            >
              {pad(h)}
            </span>
          ))}
        </div>
        {DAYS.map((_, d) => (
          <div
            key={d}
            className="relative cursor-crosshair border-l border-line"
            style={{ height: ROW * 24 }}
          >
            {HOURS.map((h) => (
              <div
                key={h}
                data-cell={d * 24 + h}
                className={`border-line ${h % 2 === 0 ? "border-t" : "border-t border-dashed border-t-line/50"}`}
                style={{ height: ROW }}
              />
            ))}
            <Blocks
              day={d}
              week={week}
              schedule={schedule}
              profile={profile}
              moving={move !== null}
            />
            {d === now.day && (
              <div
                className="pointer-events-none absolute right-0 left-0 h-0.5 bg-danger"
                style={{ top: now.hour * ROW }}
              />
            )}
          </div>
        ))}
      </div>
      <p className="h-4 text-xs text-muted">
        {hoverText ||
          "Drag on empty hours to add the picked activity. Drag a block to move it, its edges to resize, right-click to remove. Hours are local time."}
      </p>
    </>
  );
}

/** A day's activities as blocks: each run of equal hours, named, with its times. */
function Blocks({
  day,
  week,
  schedule,
  profile,
  moving,
}: {
  day: number;
  week: (number | null)[];
  schedule: Schedule;
  profile: Profile;
  /** A block is being dragged: the cursor stays a grab. */
  moving: boolean;
}) {
  const blocks: { start: number; end: number; brush: number }[] = [];
  for (const h of HOURS) {
    const b = week[day * 24 + h];
    if (b === null || b === undefined) continue;
    const last = blocks.at(-1);
    if (last && last.brush === b && last.end === h) last.end = h + 1;
    else blocks.push({ start: h, end: h + 1, brush: b });
  }
  return blocks.map(({ start, end, brush }) => {
    const it = schedule.brushes[brush];
    if (!it) return null;
    return (
      <div
        key={start}
        data-block=""
        data-brush={brush}
        data-day={day}
        data-start={start}
        data-end={end}
        title={`${activityName(it, profile)} ${pad(start)}:00–${pad(end)}:00`}
        className={`absolute right-0.5 left-0.5 overflow-hidden rounded px-1 py-0.5 leading-tight text-white shadow-sm ${
          moving ? "cursor-grabbing" : "cursor-grab hover:brightness-110"
        }`}
        style={{
          top: start * ROW + 1,
          height: (end - start) * ROW - 2,
          backgroundColor: colour(schedule, brush),
        }}
      >
        <div data-edge="top" className="absolute inset-x-0 top-0 h-1.5 cursor-ns-resize" />
        <div className="pointer-events-none truncate font-medium">{activityName(it, profile)}</div>
        {end - start >= 2 && (
          <div className="pointer-events-none truncate opacity-80">
            {pad(start)}–{pad(end)}
          </div>
        )}
        <div data-edge="bottom" className="absolute inset-x-0 bottom-0 h-1.5 cursor-ns-resize" />
      </div>
    );
  });
}

/** An activity's settings, from the pencil on its chip. */
function ActivityEditor({
  brush,
  profiles,
  onEdit,
  onRemove,
}: {
  brush: Brush;
  profiles: string[];
  onEdit: (change: Partial<Brush>) => void;
  onRemove: () => void;
}) {
  return (
    <Popover>
      <PopoverTrigger
        aria-label="Edit activity"
        className="flex h-full items-center px-1.5 text-muted hover:text-fg [&_svg]:size-3"
      >
        <PencilIcon aria-hidden="true" />
      </PopoverTrigger>
      <PopoverContent className={`${popup} flex w-64 flex-col gap-3 p-3`}>
        <Checkbox checked={brush.run} onChange={(run) => onEdit({ run })}>
          Run the bot
        </Checkbox>
        {brush.run && (
          <>
            <Choice
              label="Module"
              value={brush.module}
              names={MODULES}
              none="The profile's module"
              width="w-full"
              onChange={(m) => onEdit({ module: m })}
            />
            <Choice
              label="Working map"
              value={brush.workingMap}
              options={MAPS}
              name={mapName}
              none="The profile's map"
              width="w-full"
              onChange={(workingMap) => onEdit({ workingMap })}
            />
          </>
        )}
        <Choice
          label="Profile"
          value={brush.profile}
          options={profiles}
          name={(p) => p}
          none="Stay on the current profile"
          width="w-full"
          onChange={(p) => onEdit({ profile: p })}
        />
        <TextField
          key={brush.label}
          label="Name (optional)"
          defaultValue={brush.label}
          onBlur={(e) => {
            const label = e.target.value.trim();
            if (label !== brush.label) onEdit({ label });
          }}
        />
        <Button variant="danger" onClick={onRemove}>
          Remove activity
        </Button>
      </PopoverContent>
    </Popover>
  );
}
