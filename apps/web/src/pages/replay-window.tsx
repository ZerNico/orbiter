// The replay window: a death replay played back on the map, with Play/Pause, the speed, a timeline
// to scrub (its marks: death, kill, attacked, map, captcha; the hull and shield under them), and
// beside the map the bot's log and the packets, each at the playhead. Space plays or pauses, ← →
// step a second, with Shift ten. Open it with `replayWindow.open({ payload: { account, saved } })`.

import {
  createDialogController,
  Dialog,
  DialogBackdrop,
  DialogContent,
} from "@ui-sdk/react/dialog";
import {
  Menu,
  MenuCheckboxItem,
  MenuContent,
  MenuItemIndicator,
  MenuTrigger,
} from "@ui-sdk/react/menu";
import {
  Slider,
  SliderControl,
  SliderIndicator,
  SliderThumb,
  SliderTrack,
} from "@ui-sdk/react/slider";
import { Tabs, TabsList, TabsPanel, TabsTab } from "@ui-sdk/react/tabs";
import { CheckIcon } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import type { ReplayEventKind } from "../generated/ReplayEventKind";
import type { ReplayFrame } from "../generated/ReplayFrame";
import type { ReplayView } from "../generated/ReplayView";
import { MapDisplayMenu } from "../shell/status-pickers";
import { Button, buttonClass } from "../ui/button";
import { backdrop, inputBase, popup, popupItem, windowFrame } from "../ui/styles";
import { useStored } from "../ui/stored";
import { MapDrawing, type MapScene } from "./space-map";
import { errorText } from "../ui/attempt";
import { DialogHeader } from "../ui/dialog";
import { SearchField } from "../ui/search-field";
import { minSec, utcClock } from "../ui/format";
import { useCall } from "../ui/call";
import { Picker } from "../ui/select";
import { matches, words } from "../ui/words";

export type ReplayTarget = { account: string; saved: number };

export const replayWindow = createDialogController<ReplayTarget>();

/** Rendered once, in the shell. */
export function ReplayWindow() {
  return (
    <Dialog controller={replayWindow}>
      <DialogBackdrop className={backdrop} />
      <DialogContent<ReplayTarget>
        className={`${windowFrame} h-[min(50rem,calc(100dvh-2rem))] w-[min(80rem,calc(100vw-2rem))] max-sm:h-[calc(100dvh-1rem)] max-sm:w-[calc(100vw-1rem)] bg-surface`}
      >
        {(state) =>
          state.payload && (
            <Body key={`${state.payload.account}-${state.payload.saved}`} {...state.payload} />
          )
        }
      </DialogContent>
    </Dialog>
  );
}

const SPEEDS = ["0.5x", "1x", "2x", "4x", "8x", "16x"];

/** The mark colors, by kind; the legend in this order. */
const MARKS: [ReplayEventKind, string, string][] = [
  ["death", "death", "#ef4444"],
  ["kill", "kill", "#fb923c"],
  ["attacked", "attacked", "#facc15"],
  ["map", "jump", "#22d3ee"],
  ["captcha", "captcha", "#e879f9"],
];
const markColor = Object.fromEntries(MARKS.map(([kind, , color]) => [kind, color])) as Record<
  ReplayEventKind,
  string
>;

/** The View menu's toggles, kept in this browser with the speed. */
type Prefs = { speed: string; hpStrip: boolean; log: boolean; packets: boolean };
const PREFS = "orbiter.replayView";
const DEFAULT_PREFS: Prefs = { speed: "1x", hpStrip: true, log: true, packets: true };

function usePrefs() {
  const [saved, save] = useStored<Partial<Prefs>>(PREFS, {});
  const prefs = { ...DEFAULT_PREFS, ...saved };
  return [prefs, (change: Partial<Prefs>) => save({ ...prefs, ...change })] as const;
}

/** `m:ss`. */
const span = (ms: number) => minSec(Math.max(0, Math.floor(ms / 1000)));

/** The last index whose time is at or before `t` (−1 if none), the times ascending. */
function lastAt<T>(items: T[], t: number, time: (item: T) => number) {
  let [lo, hi] = [0, items.length - 1];
  let found = -1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (time(items[mid]!) <= t) [found, lo] = [mid, mid + 1];
    else hi = mid - 1;
  }
  return found;
}

function Body({ account, saved }: ReplayTarget) {
  const file = `${account}-death-${saved}.rec`;
  const { data: replay, error } = useCall(
    () =>
      fetch(`/api/recordings/${file}/replay`).then(async (res) => {
        if (!res.ok) throw new Error((await res.text()) || `HTTP ${res.status}`);
        return (await res.json()) as ReplayView;
      }),
    [file],
  );

  return (
    <>
      <DialogHeader>Replay: {account}</DialogHeader>
      {replay ? (
        replay.frames.length === 0 ? (
          <p className="p-4 text-muted">Nothing was recorded in that period.</p>
        ) : (
          <Player replay={replay} file={file} />
        )
      ) : (
        <p className="p-4 text-muted">
          {error === undefined ? "Reading replay…" : errorText(error)}
        </p>
      )}
    </>
  );
}

function Player({ replay, file }: { replay: ReplayView; file: string }) {
  const [prefs, setPrefs] = usePrefs();
  const [t, setT] = useState(replay.start);
  const [playing, setPlaying] = useState(false);
  const speed = Number.parseFloat(prefs.speed) || 1;
  const seek = (to: number) => setT(Math.min(replay.end, Math.max(replay.start, to)));

  // Plays on, every animation frame, until the end.
  useEffect(() => {
    if (!playing) return;
    let last = performance.now();
    let frame = requestAnimationFrame(function tick(now) {
      const dt = (now - last) * speed;
      last = now;
      setT((prev) => {
        const next = Math.min(replay.end, prev + dt);
        if (next >= replay.end) setPlaying(false);
        return next;
      });
      frame = requestAnimationFrame(tick);
    });
    return () => cancelAnimationFrame(frame);
  }, [playing, speed, replay.end]);

  const toggle = () => {
    if (!playing && t >= replay.end) setT(replay.start);
    setPlaying(!playing);
  };
  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.target instanceof HTMLInputElement && e.target.type !== "range") return;
    const step = e.shiftKey ? 10_000 : 1000;
    if (e.key === " ") toggle();
    else if (e.key === "ArrowLeft") seek(t - step);
    else if (e.key === "ArrowRight") seek(t + step);
    else return;
    e.preventDefault();
    e.stopPropagation();
  };

  const frame =
    replay.frames[
      Math.max(
        0,
        lastAt(replay.frames, t, (f) => f.at),
      )
    ]!;
  const scene: MapScene = { ...frame, ...replay.scenes[frame.scene]!, route: [] };
  const side = prefs.log || prefs.packets;

  return (
    // oxlint-disable-next-line jsx-a11y/no-static-element-interactions -- the window's keys
    <div className="flex min-h-0 flex-1 flex-col" onKeyDown={onKeyDown}>
      <div className="flex shrink-0 flex-wrap items-center gap-2 border-b border-line px-3 py-2 sm:px-4">
        <Button variant="primary" className="w-16" onClick={toggle}>
          {playing ? "Pause" : "Play"}
        </Button>
        <Picker
          label="Speed"
          className={`${inputBase} h-7 w-20`}
          value={prefs.speed}
          options={SPEEDS}
          name={(s) => s}
          onChange={(s) => s && setPrefs({ speed: s })}
        />
        <ViewMenu prefs={prefs} setPrefs={setPrefs} />
        <MapDisplayMenu label="Display…" />
        <a className={buttonClass()} href={`/api/recordings/${file}`} download>
          Export…
        </a>
        <span className="ml-2 font-mono text-xs whitespace-pre text-muted tabular-nums">
          {utcClock(replay.wallStart + t, { millis: true })}
          {"   "}
          {span(t - replay.start)} / {span(replay.end - replay.start)}
          {"   "}
          {frame.mapName} ({frame.mapId})
        </span>
        <span className="flex-1" />
        <span className="flex gap-2 text-xs text-muted">
          {MARKS.map(([kind, label, color]) => (
            <span key={kind} className="flex items-center gap-1">
              <span className="size-2" style={{ background: color }} />
              {label}
            </span>
          ))}
        </span>
      </div>

      {/* On a phone the map on top, the panes under it. */}
      <div className="flex min-h-0 flex-1 max-md:flex-col">
        <div className="grid min-w-0 flex-[7] place-items-center p-2 max-md:flex-none">
          <svg
            viewBox={`0 0 ${scene.mapWidth} ${scene.mapHeight}`}
            className="max-h-full w-full"
            role="img"
            aria-label={`Map ${frame.mapName}: the hero at ${frame.x} / ${frame.y}`}
          >
            {/* Before the first frame (the hero not known yet) the ships stay where it has them. */}
            <MapDrawing scene={scene} elapsed={Math.max(0, t - frame.at)} />
          </svg>
        </div>
        {side && (
          <SidePanes replay={replay} file={file} t={t} log={prefs.log} packets={prefs.packets} />
        )}
      </div>

      <Timeline replay={replay} t={t} seek={seek} hpStrip={prefs.hpStrip} />
    </div>
  );
}

function ViewMenu({ prefs, setPrefs }: { prefs: Prefs; setPrefs: (p: Partial<Prefs>) => void }) {
  const items: [keyof Prefs, string][] = [
    ["hpStrip", "HP strip on the timeline"],
    ["log", "Bot log"],
    ["packets", "Packet list"],
  ];
  return (
    <Menu>
      <MenuTrigger className={buttonClass()}>View</MenuTrigger>
      <MenuContent className={popup}>
        {items.map(([key, label]) => (
          <MenuCheckboxItem
            key={key}
            value={key}
            checked={prefs[key] as boolean}
            onCheckedChange={(on) => setPrefs({ [key]: on })}
            className={popupItem}
          >
            <MenuItemIndicator
              keepMounted
              className="grid size-3.5 place-items-center data-unchecked:invisible"
            >
              <CheckIcon aria-hidden="true" />
            </MenuItemIndicator>
            {label}
          </MenuCheckboxItem>
        ))}
      </MenuContent>
    </Menu>
  );
}

const share = (n: number, max: number) => (max > 0 ? Math.min(1, n / max) : 0);

/** The timeline: the marks above (each seeks to itself), the hull and shield on the bar. */
function Timeline({
  replay,
  t,
  seek,
  hpStrip,
}: {
  replay: ReplayView;
  t: number;
  seek: (t: number) => void;
  hpStrip: boolean;
}) {
  const { start, end } = replay;
  const length = Math.max(1, end - start);
  const x = (at: number) => ((at - start) / length) * 1000;
  const strip = (part: (f: ReplayFrame) => number) =>
    replay.frames.map((f) => `${x(f.at).toFixed(1)},${(22 - part(f) * 20).toFixed(1)}`).join(" ");
  return (
    <div className="shrink-0 border-t border-line bg-bg px-4 pt-1 pb-2">
      <div className="relative h-4">
        {replay.events.map((e, i) => (
          <button
            key={i}
            type="button"
            title={`${utcClock(replay.wallStart + e.at, { seconds: true })} ${e.text}`}
            aria-label={`${e.text} at ${utcClock(replay.wallStart + e.at, { seconds: true })}`}
            className="absolute top-0 h-4 w-1.5 -translate-x-1/2 rounded-sm hover:scale-x-150"
            style={{ left: `${(x(e.at) / 10).toFixed(2)}%`, background: markColor[e.kind] }}
            onClick={() => seek(e.at)}
          />
        ))}
      </div>
      <Slider value={t} min={start} max={end} step={100} onValueChange={(v) => seek(v)}>
        <SliderControl className="relative flex h-7 items-center">
          <SliderTrack className="relative h-6 w-full overflow-hidden rounded bg-[#181b22]">
            {hpStrip && (
              <svg
                viewBox="0 0 1000 24"
                preserveAspectRatio="none"
                className="pointer-events-none absolute inset-0 size-full"
                aria-hidden="true"
              >
                <polyline
                  points={strip((f) => share(f.hitpoints, f.hitpointsMax))}
                  fill="none"
                  stroke="rgb(74 222 128 / 0.43)"
                  strokeWidth={1.5}
                  vectorEffect="non-scaling-stroke"
                />
                <polyline
                  points={strip((f) => share(f.shield, f.shieldMax))}
                  fill="none"
                  stroke="rgb(96 165 250)"
                  strokeWidth={1}
                  vectorEffect="non-scaling-stroke"
                />
              </svg>
            )}
            <SliderIndicator className="h-full bg-white/5" />
            <SliderThumb
              aria-label="Playhead"
              className="h-full w-0.5 -translate-x-1/2 bg-white has-[:focus-visible]:ring-2 has-[:focus-visible]:ring-accent"
            />
          </SliderTrack>
        </SliderControl>
      </Slider>
    </div>
  );
}

function SidePanes({
  replay,
  file,
  t,
  log,
  packets,
}: {
  replay: ReplayView;
  file: string;
  t: number;
  log: boolean;
  packets: boolean;
}) {
  const tab =
    "-mb-px border-b-2 border-transparent px-2.5 py-1.5 text-muted hover:text-fg data-selected:border-accent data-selected:text-fg";
  return (
    <Tabs
      defaultValue={log ? "log" : "packets"}
      className="flex min-h-0 min-w-0 flex-[3] flex-col border-line max-md:border-t md:border-l"
    >
      <TabsList aria-label="Panes" className="flex shrink-0 gap-1 border-b border-line px-2">
        {log && (
          <TabsTab value="log" className={tab}>
            Bot log
          </TabsTab>
        )}
        {packets && (
          <TabsTab value="packets" className={tab}>
            Packets
          </TabsTab>
        )}
      </TabsList>
      {log && (
        <TabsPanel value="log" className="flex min-h-0 flex-1 flex-col">
          <LogPane replay={replay} t={t} />
        </TabsPanel>
      )}
      {packets && (
        <TabsPanel value="packets" className="flex min-h-0 flex-1 flex-col">
          <PacketPane replay={replay} file={file} t={t} />
        </TabsPanel>
      )}
    </Tabs>
  );
}

function Filter({ value, set, title }: { value: string; set: (v: string) => void; title: string }) {
  return (
    <div className="shrink-0 border-b border-line p-2">
      <SearchField small label="Filter" title={title} value={value} onValueChange={set} />
    </div>
  );
}

/** Keeps the row marked current in view. */
function useFollow(current: number) {
  const list = useRef<HTMLDivElement>(null);
  useEffect(() => {
    list.current?.querySelector("[data-current]")?.scrollIntoView({ block: "nearest" });
  }, [current]);
  return list;
}

const row = "cursor-default truncate px-2 font-mono text-[11px] leading-4 whitespace-pre";

/** The bot's log lines, those after the playhead dimmed. */
function LogPane({ replay, t }: { replay: ReplayView; t: number }) {
  const [filter, setFilter] = useState("");
  const lines = useMemo(() => {
    const typed = words(filter);
    return replay.log.filter((l) => matches(l.text, typed));
  }, [replay.log, filter]);
  const current = lastAt(lines, t, (l) => l.at);
  const list = useFollow(current);
  if (replay.log.length === 0) return <p className="p-3 text-muted">This replay has no log.</p>;
  return (
    <>
      <Filter value={filter} set={setFilter} title="Show lines containing this" />
      <div ref={list} className="min-h-0 flex-1 overflow-auto py-1">
        {lines.map((l, i) => (
          <div
            key={i}
            data-current={i === current || undefined}
            className={`${row} ${i === current ? "bg-active" : i > current ? "text-muted/50" : ""}`}
            title={l.text}
          >
            {l.text}
          </div>
        ))}
      </div>
    </>
  );
}

/** Rows shown around the playhead: before it, and after. */
const BEFORE = 200;
const AFTER = 50;

/** The packets up to the playhead and a few after; one picked shows its fields below. */
function PacketPane({ replay, file, t }: { replay: ReplayView; file: string; t: number }) {
  const [filter, setFilter] = useState("");
  const [picked, setPicked] = useState<number | null>(null);
  // The packets' indexes that pass the filter.
  const shown = useMemo(() => {
    const typed = words(filter);
    const pass = replay.names.map((n) => matches(n, typed));
    return replay.packets.flatMap(([, name], i) => (pass[name] ? [i] : []));
  }, [replay, filter]);
  const current = lastAt(shown, t, (i) => replay.packets[i]![0]);
  const list = useFollow(current);
  const from = Math.max(0, current - BEFORE);
  const rows = shown.slice(from, current + 1 + AFTER);

  const detail =
    useCall(
      () =>
        picked === null
          ? undefined
          : fetch(`/api/recordings/${file}/packets/${replay.firstPacket + picked}`)
              .then((res) => (res.ok ? res.text() : `HTTP ${res.status}`))
              .catch(() => "Couldn't read it."),
      [picked, file, replay.firstPacket],
    ).data ?? "";

  return (
    <>
      <Filter value={filter} set={setFilter} title="Show packets whose name contains this" />
      <div ref={list} className="min-h-0 flex-[3] overflow-auto py-1">
        {rows.map((i, n) => {
          const [at, name] = replay.packets[i]!;
          const isCurrent = from + n === current;
          return (
            <button
              key={i}
              type="button"
              data-current={isCurrent || undefined}
              className={`${row} block w-full text-left hover:bg-hover ${
                picked === i ? "bg-accent/20" : isCurrent ? "bg-active" : ""
              } ${from + n > current ? "text-muted/50" : ""}`}
              onClick={() => setPicked(i)}
            >
              {utcClock(replay.wallStart + at, { millis: true })} {replay.names[name]}
            </button>
          );
        })}
      </div>
      {picked !== null && (
        <pre className="min-h-0 flex-[2] overflow-auto border-t border-line p-2 font-mono text-[11px] leading-4">
          {detail}
        </pre>
      )}
    </>
  );
}
