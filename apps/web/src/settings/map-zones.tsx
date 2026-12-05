// The Map Zones page: a map, its picture with the zone grid, and the preferred or avoided cells on
// it. Drag to mark a rectangle of cells, right-drag to unmark. Zones are per map, a grid of
// `zoneResolution` cells per side; a grid made at another precision keeps its cells by column and
// row.

import { Field, FieldLabel } from "@ui-sdk/react/field";
import { NumberInput, NumberInputControl, NumberInputGroup } from "@ui-sdk/react/number-input";
import {
  SegmentedControl,
  SegmentedControlIndicator,
  SegmentedControlItem,
} from "@ui-sdk/react/segmented-control";
import { useState, type PointerEvent } from "react";
import type { GameView } from "../generated/GameView";
import type { Profile } from "../generated/Profile";
import type { ZoneGrid } from "../generated/ZoneGrid";
import { Button } from "../ui/button";
import { inputBase } from "../ui/styles";
import { minimap, Zone } from "../pages/space-map";
import { Checkbox, type Save, Section } from "./fields";
import { MAPS, mapName, mapSize, zoneRects } from "./maps";
import { placesOf, SafetyPlaces } from "./safety-places";
import { Picker } from "../ui/select";

type Kind = "preferred" | "avoided";

/** A cell by column and row. */
type Cell = [number, number];

/** `grid`'s cells in a grid of `resolution`: by column and row. */
function resized(grid: ZoneGrid | undefined, resolution: number): ZoneGrid {
  if (!grid) return { resolution, cells: [] };
  if (grid.resolution === resolution) return grid;
  const cells = grid.cells
    .map((i) => [i % grid.resolution, Math.floor(i / grid.resolution)] as const)
    .filter(([x, y]) => x < resolution && y < resolution)
    .map(([x, y]) => x + y * resolution)
    .toSorted((a, b) => a - b);
  return { resolution, cells };
}

/** `grid` with the cells from `a` to `b` set or cleared. */
function painted(grid: ZoneGrid, a: Cell, b: Cell, on: boolean): ZoneGrid {
  const cells = new Set(grid.cells);
  const r = grid.resolution;
  for (let x = Math.min(a[0], b[0]); x <= Math.max(a[0], b[0]); x++) {
    for (let y = Math.min(a[1], b[1]); y <= Math.max(a[1], b[1]); y++) {
      if (on) cells.add(x + y * r);
      else cells.delete(x + y * r);
    }
  }
  return { resolution: r, cells: [...cells].toSorted((p, q) => p - q) };
}

/** The column (or row) of a grid of `r` that `v` is in, on a side of `size`. */
function column(v: number, size: number, r: number) {
  return Math.min(r - 1, Math.max(0, Math.floor((v / size) * r)));
}

const fill: Record<Kind, string> = {
  // A little stronger than on the map, to edit on.
  preferred: "fill-zone-preferred/35",
  avoided: "fill-zone-avoided/35",
};

export function MapZones({
  profile,
  game,
  save,
}: {
  profile: Profile;
  /** The account's game, for the map it's on and that map's own zones. */
  game: GameView | null | undefined;
  save: Save;
}) {
  const [map, setMap] = useState(game?.mapId ?? profile.workingMap ?? 1);
  const [kind, setKind] = useState<Kind>("preferred");
  const [drag, setDrag] = useState<{ from: Cell; to: Cell; on: boolean } | null>(null);
  const [w, h] = map === game?.mapId ? [game.mapWidth, game.mapHeight] : mapSize(map);
  const r = profile.zoneResolution;
  const grid = resized(profile[kind][map], r);
  const around = map === game?.mapId ? game.places : [];

  function store(next: ZoneGrid) {
    save((p) => ({ ...p, [kind]: { ...p[kind], [map]: next } }));
  }

  function cellAt(event: PointerEvent<SVGSVGElement>): Cell | null {
    const matrix = event.currentTarget.getScreenCTM();
    if (!matrix) return null;
    const p = new DOMPoint(event.clientX, event.clientY).matrixTransform(matrix.inverse());
    return [column(p.x, w, r), column(p.y, h, r)];
  }

  const unit = w / 400;
  const lines = Array.from({ length: r - 1 }, (_, i) => i + 1);
  const selection = drag && {
    x: (Math.min(drag.from[0], drag.to[0]) * w) / r,
    y: (Math.min(drag.from[1], drag.to[1]) * h) / r,
    width: ((Math.abs(drag.to[0] - drag.from[0]) + 1) * w) / r,
    height: ((Math.abs(drag.to[1] - drag.from[1]) + 1) * h) / r,
  };

  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-end gap-3">
        <Field className="flex flex-col gap-1.5">
          <FieldLabel className="text-xs font-medium text-muted">Map:</FieldLabel>
          <Picker
            label="Map"
            value={map}
            options={MAPS}
            name={mapName}
            className={`${inputBase} h-7 w-28`}
            onChange={(next) => next !== null && setMap(next)}
          />
        </Field>
        <span className="pb-2 text-xs text-muted tabular-nums">
          {w}x{h}
        </span>
        <Button
          disabled={grid.cells.length === 0}
          onClick={() => store({ resolution: r, cells: [] })}
        >
          Clear Zone
        </Button>
        <Field className="flex flex-col gap-1.5">
          <FieldLabel className="text-xs font-medium text-muted">Zone precision:</FieldLabel>
          <NumberInput
            key={r}
            defaultValue={r}
            min={5}
            max={128}
            step={5}
            onValueCommit={(next) => {
              if (next !== null && next !== r) save((p) => ({ ...p, zoneResolution: next }));
            }}
          >
            <NumberInputGroup className="w-20">
              <NumberInputControl className={`${inputBase} h-7 w-full`} />
            </NumberInputGroup>
          </NumberInput>
        </Field>
        <div className="pb-1.5">
          <Checkbox
            checked={profile.showZones}
            onChange={(showZones) => save((p) => ({ ...p, showZones }))}
          >
            Show Zones
          </Checkbox>
        </div>
      </div>

      <SegmentedControl
        aria-label="Zone type"
        value={kind}
        onValueChange={(value) => setKind(value as Kind)}
        className="relative isolate grid w-80 grid-cols-2 rounded-md border border-line bg-bg p-0.5"
      >
        <SegmentedControlIndicator className="absolute top-(--segmented-control-indicator-top) left-(--segmented-control-indicator-left) -z-10 h-(--segmented-control-indicator-height) w-(--segmented-control-indicator-width) rounded-[5px] bg-active transition-[left,width] duration-150 not-data-visible:hidden data-[activation-direction=none]:transition-none" />
        <SegmentedControlItem value="preferred" className={segment}>
          Preferred Zones
        </SegmentedControlItem>
        <SegmentedControlItem value="avoided" className={segment}>
          Avoided Zones
        </SegmentedControlItem>
      </SegmentedControl>

      <svg
        viewBox={`0 0 ${w} ${h}`}
        className="w-full cursor-crosshair touch-none rounded-md border border-line bg-panel select-none"
        role="img"
        aria-label={`${kind === "preferred" ? "Preferred" : "Avoided"} zones of ${mapName(map)}`}
        onContextMenu={(e) => e.preventDefault()}
        onPointerDown={(e) => {
          const cell = cellAt(e);
          if (!cell || (e.button !== 0 && e.button !== 2)) return;
          e.currentTarget.setPointerCapture(e.pointerId);
          setDrag({ from: cell, to: cell, on: e.button === 0 });
        }}
        onPointerMove={(e) => {
          const cell = cellAt(e);
          if (drag && cell) setDrag({ ...drag, to: cell });
        }}
        onPointerUp={() => {
          if (!drag) return;
          store(painted(grid, drag.from, drag.to, drag.on));
          setDrag(null);
        }}
      >
        <image href={minimap(map)} width={w} height={h} preserveAspectRatio="none" opacity={0.5} />
        {profile.showZones &&
          map === game?.mapId &&
          game.zones.map((zone) => <Zone key={zone.id} zone={zone} unit={unit} />)}
        {zoneRects(grid, [w, h]).map((rect) => (
          <rect key={`${rect.x}/${rect.y}`} {...rect} className={fill[kind]} />
        ))}
        {lines.map((i) => (
          <g key={i} className="stroke-line" strokeWidth={unit / 5}>
            <line x1={(i * w) / r} x2={(i * w) / r} y2={h} />
            <line y1={(i * h) / r} y2={(i * h) / r} x2={w} />
          </g>
        ))}
        {placesOf(profile, map, around).map((place) => (
          <circle
            key={`${place.kind}/${place.x}/${place.y}`}
            cx={place.x}
            cy={place.y}
            r={place.kind === "base" ? 250 : 200}
            className={
              place.runMode === "never"
                ? "fill-none stroke-muted"
                : "fill-[rgb(80_160_255/0.25)] stroke-[rgb(80_160_255/0.9)]"
            }
            strokeWidth={unit / 2}
          />
        ))}
        {selection && (
          <rect
            {...selection}
            className={
              drag.on
                ? "fill-[rgb(255_255_0/0.3)] stroke-[rgb(255_220_0/0.8)]"
                : "fill-[rgb(255_0_0/0.3)] stroke-[rgb(220_0_0/0.8)]"
            }
            strokeWidth={unit / 2}
          />
        )}
      </svg>

      <Section title="Safety Places">
        <SafetyPlaces profile={profile} map={map} around={around} save={save} />
      </Section>
    </div>
  );
}

const segment = "h-7 rounded-[5px] text-[13px] text-muted transition-colors data-checked:text-fg";
