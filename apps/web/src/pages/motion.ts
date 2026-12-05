type Flying = { x: number; y: number; target: { x: number; y: number } | null; arrivesIn: number };

/** Where something flying is `elapsed` milliseconds after the server said. */
export function at(p: Flying, elapsed: number) {
  if (!p.target || p.arrivesIn <= 0) return { x: p.x, y: p.y };
  const done = Math.min(1, elapsed / p.arrivesIn);
  return { x: p.x + (p.target.x - p.x) * done, y: p.y + (p.target.y - p.y) * done };
}
