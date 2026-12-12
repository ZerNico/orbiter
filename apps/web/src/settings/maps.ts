// The maps the bot knows, by id: their names and sizes.

import type { ZoneGrid } from "../generated/ZoneGrid";
import scales from "../../../../crates/server/src/game/data/map_scales.json";

/** As the server's `map_name`. */
export function mapName(id: number) {
  if (id <= 16) return `${Math.floor((id - 1) / 4) + 1}-${((id - 1) % 4) + 1}`;
  if (id <= 28) return `${Math.floor((id - 17) / 4) + 1}-${((id - 17) % 4) + 5}`;
  if (id === 29) return "4-5";
  if (id >= 91 && id <= 94) return `5-${id - 90}`;
  if (id >= 306 && id <= 308) return `${id - 305}-BL`;
  return `map ${id}`;
}

/** The maps travel knows the way to: 1-1 to 4-5, 5-1 to 5-4 and the BL
 * maps, by name. */
export const MAPS = [
  ...Array.from({ length: 29 }, (_, i) => i + 1),
  91,
  92,
  93,
  94,
  306,
  307,
  308,
].toSorted((a, b) => mapName(a).localeCompare(mapName(b)));

/** A map's size in map units, as the server's `map_size`: 21000 × 13500 times the client's
 * scale for the map (`map_scales.json`, from its `maps-config.xml`). */
export function mapSize(id: number): [number, number] {
  const scale = (scales as Record<string, number>)[id] ?? 1;
  return [Math.round(21000 * scale), Math.round(13500 * scale)];
}

/** The set cells as rectangles in map units, each row's run of neighbours one. */
export function zoneRects(grid: ZoneGrid | undefined, [w, h]: [number, number]) {
  const rects: { x: number; y: number; width: number; height: number }[] = [];
  if (!grid) return rects;
  const r = grid.resolution;
  // Runs of cells, first and last, each within a row.
  const runs: [number, number][] = [];
  for (const cell of grid.cells) {
    const last = runs.at(-1);
    if (last && cell === last[1] + 1 && cell % r !== 0) last[1] = cell;
    else runs.push([cell, cell]);
  }
  for (const [start, end] of runs) {
    const x = start % r;
    rects.push({
      x: (x * w) / r,
      y: (Math.floor(start / r) * h) / r,
      width: ((end % r) + 1 - x) * (w / r),
      height: h / r,
    });
  }
  return rects;
}
