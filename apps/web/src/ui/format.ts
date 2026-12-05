// Numbers and durations as the UI shows them. Pure, for the tests (`node --test`).

/** `1,234,567`. */
export const num = (n: number) => Math.round(n).toLocaleString("en-US");

/** `2.4M`, `380K`, `9,999`: what fits on a tile. */
export function compact(n: number): string {
  const a = Math.abs(n);
  if (a >= 1e9) return `${+(n / 1e9).toFixed(1)}B`;
  if (a >= 1e6) return `${+(n / 1e6).toFixed(a >= 1e7 ? 0 : 1)}M`;
  if (a >= 1e4) return `${+(n / 1e3).toFixed(a >= 1e5 ? 0 : 1)}K`;
  return num(n);
}

/** `05`: `n` with leading zeros to `width` digits. */
export const pad = (n: number, width = 2) => String(n).padStart(width, "0");

/** `1d 4h`, `2h 4m`, `12m`, `4m 10s`, `45s`. */
export function duration(s: number): string {
  s = Math.max(0, Math.round(s));
  const [d, h, m, sec] = [
    Math.floor(s / 86400),
    Math.floor((s % 86400) / 3600),
    Math.floor((s % 3600) / 60),
    s % 60,
  ];
  if (d) return `${d}d ${h}h`;
  if (h) return `${h}h ${m}m`;
  if (m >= 10) return `${m}m`;
  if (m) return `${m}m ${sec}s`;
  return `${sec}s`;
}

/** `12s`, `4m`, `3h`, `2d`: how long ago, by its largest unit. */
export function since(s: number): string {
  s = Math.max(0, Math.floor(s));
  if (s < 60) return `${s}s`;
  if (s < 3600) return `${Math.floor(s / 60)}m`;
  if (s < 86400) return `${Math.floor(s / 3600)}h`;
  return `${Math.floor(s / 86400)}d`;
}

/** `3h 20m`, `12m`. */
export function hm(s: number): string {
  const h = Math.floor(s / 3600);
  const m = Math.floor(s / 60) % 60;
  return h > 0 ? `${h}h ${m}m` : `${m}m`;
}

/** `1d 2h 3m`, `2h 3m`, `3m`. */
export function dhm(s: number): string {
  const d = Math.floor(s / 86400);
  const h = Math.floor((s % 86400) / 3600);
  const m = Math.floor((s % 3600) / 60);
  return d ? `${d}d ${h}h ${m}m` : hm(s);
}

/** An uptime: `42s`, `5m 3s`, `3h 12m`. */
export function uptime(seconds: number): string {
  const s = Math.floor(seconds);
  if (s < 60) return `${s}s`;
  if (s < 3600) return `${Math.floor(s / 60)}m ${s % 60}s`;
  return `${Math.floor(s / 3600)}h ${Math.floor((s % 3600) / 60)}m`;
}

/** Time left: `1 h 05 min`, `12 min`. */
export function timeLeft(seconds: number): string {
  const m = Math.floor(seconds / 60);
  return m >= 60 ? `${Math.floor(m / 60)} h ${pad(m % 60)} min` : `${m} min`;
}

/** A UTC time of day: `18:30`, `18:30:05` or `18:30:05.250` (the log's and the server's clock). */
export function utcClock(ms: number, { seconds = false, millis = false } = {}): string {
  const d = new Date(ms);
  let s = `${pad(d.getUTCHours())}:${pad(d.getUTCMinutes())}`;
  if (seconds || millis) s += `:${pad(d.getUTCSeconds())}`;
  if (millis) s += `.${pad(d.getUTCMilliseconds(), 3)}`;
  return s;
}

/** `1:02:03`. */
export function hms(s: number): string {
  return `${Math.floor(s / 3600)}:${pad(Math.floor((s % 3600) / 60))}:${pad(s % 60)}`;
}

/** `4:05`, whole seconds. */
export function minSec(s: number): string {
  return `${Math.floor(s / 60)}:${pad(s % 60)}`;
}
