// Drone formation icons, our own: each formation as the dots of its drones round a small ship
// marker, forward up, on a 16 × 16 grid.

import type { Formation } from "../generated/Formation";

type Dot = [number, number];

/** Dots on a circle round the ship: `n` of them, `r` away, starting straight ahead. */
const ring = (n: number, r: number, from = -90): Dot[] =>
  Array.from({ length: n }, (_, i) => {
    const a = ((from + (360 / n) * i) * Math.PI) / 180;
    return [8 + r * Math.cos(a), 8 + r * Math.sin(a)];
  });

const DRONES: Record<Formation, Dot[]> = {
  standard: [
    [2, 6],
    [2, 9],
    [2, 12],
    [14, 6],
    [14, 9],
    [14, 12],
  ],
  turtle: ring(8, 6),
  arrow: [
    [8, 1],
    [6, 3],
    [10, 3],
    [4, 5],
    [12, 5],
  ],
  lance: [
    [8, 0.8],
    [8, 2.6],
    [8, 4.4],
    [6.5, 3.5],
    [9.5, 3.5],
  ],
  star: ring(5, 6.5),
  pincer: [
    [4, 1.5],
    [4, 4.5],
    [12, 1.5],
    [12, 4.5],
    [3, 8],
    [13, 8],
  ],
  doubleArrow: [
    [8, 1],
    [6, 3],
    [10, 3],
    [8, 15],
    [6, 13],
    [10, 13],
  ],
  diamond: [
    [8, 1],
    [1, 8],
    [15, 8],
    [8, 15],
  ],
  chevron: [
    [8, 14.5],
    [5, 12.5],
    [11, 12.5],
    [2, 10.5],
    [14, 10.5],
  ],
  moth: [
    [3, 4],
    [1, 8],
    [3, 12],
    [13, 4],
    [15, 8],
    [13, 12],
  ],
  crab: [
    [3, 1.5],
    [13, 1.5],
    [1.5, 5.5],
    [14.5, 5.5],
    [3, 12.5],
    [13, 12.5],
  ],
  heart: [
    [5, 2.5],
    [11, 2.5],
    [2, 5.5],
    [14, 5.5],
    [4, 11],
    [12, 11],
    [8, 14.5],
  ],
  barrage: [
    [1, 3],
    [4.5, 2],
    [8, 1.5],
    [11.5, 2],
    [15, 3],
  ],
  bat: [
    [1, 5],
    [3.5, 7.5],
    [5.5, 4],
    [10.5, 4],
    [12.5, 7.5],
    [15, 5],
  ],
  ring: ring(10, 7),
  drill: [
    [8, 0.6],
    [6.8, 2.4],
    [9.2, 2.4],
    [8, 4.2],
    [5.6, 4.2],
    [10.4, 4.2],
  ],
  veteran: [
    [2, 2],
    [8, 1],
    [14, 2],
    [1, 8],
    [15, 8],
    [2, 14],
    [8, 15],
    [14, 14],
  ],
  dome: ring(7, 6.5, -180).filter(([, y]) => y <= 8.5),
  wheel: [...ring(6, 6.5), [8, 3], [8, 13]],
  x: [
    [2, 2],
    [4.5, 4.5],
    [14, 2],
    [11.5, 4.5],
    [2, 14],
    [4.5, 11.5],
    [14, 14],
    [11.5, 11.5],
  ],
  wavy: [
    [1, 3],
    [4.5, 1.2],
    [8, 3],
    [11.5, 1.2],
    [15, 3],
  ],
};

/** Every formation, in the game's order. */
export const FORMATIONS: Formation[] = [
  "standard",
  "turtle",
  "arrow",
  "lance",
  "star",
  "pincer",
  "doubleArrow",
  "diamond",
  "chevron",
  "moth",
  "crab",
  "heart",
  "barrage",
  "bat",
  "ring",
  "drill",
  "veteran",
  "dome",
  "wheel",
  "x",
  "wavy",
];

/** A formation's name, as the game writes it: `DOUBLE ARROW`. */
export const formationName = (formation: Formation) =>
  formation.replace(/([A-Z])/g, " $1").toUpperCase();

export function FormationIcon({ formation }: { formation: Formation }) {
  return (
    <svg viewBox="0 0 16 16" aria-hidden="true" className="size-4 shrink-0">
      <path d="M8 5.6 10.2 10.6H5.8Z" className="fill-muted" />
      {DRONES[formation].map(([x, y], i) => (
        <circle key={i} cx={x} cy={y} r={1.15} className="fill-accent" />
      ))}
    </svg>
  );
}
