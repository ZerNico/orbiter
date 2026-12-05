// The bar at the bottom: on the left what the toolbar doesn't show (the server connection, the
// account's profile, the map display, the game server's time), on the right Fleet's counts.
// And the banner while the connection to the server is lost.

import { Link } from "@tanstack/react-router";
import { arrivedAt, retryNow, useAccount, useAccounts, useClient, useGame } from "../client";
import { Button } from "../ui/button";
import { useNow } from "../ui/now";
import { FLEET_FILTERS } from "../ui/status";
import { MapDisplayMenu, ProfilePicker } from "./status-pickers";
import { minSec, utcClock } from "../ui/format";

const sep = <span aria-hidden="true" className="h-3 w-px shrink-0 bg-line" />;

/** `m:ss`. */
const ago = (ms: number) => minSec(Math.max(0, Math.floor(ms / 1000)));

/** `current`: the account whose page is open. */
export function StatusBar({ current: id }: { current: string | undefined }) {
  const current = useAccount(id);
  const connection = useClient((s) => s.connection);
  const lostAt = useClient((s) => s.lostAt);
  const lost = connection !== "open";
  const game = useGame(current?.id);
  const serverClock = game?.serverClock;
  const now = useNow(lost || serverClock != null, 1000);
  const server = current?.session?.server;

  return (
    <footer className="flex h-[calc(1.75rem+env(safe-area-inset-bottom))] shrink-0 items-center gap-3 overflow-hidden border-t border-line bg-panel pr-[max(0.75rem,env(safe-area-inset-right))] pb-[env(safe-area-inset-bottom)] pl-[max(0.75rem,env(safe-area-inset-left))] text-xs whitespace-nowrap text-muted">
      <span
        className={`flex items-center gap-1.5 ${lost ? "text-danger" : ""}`}
        title={lost ? "Orbiter server: not connected" : "Orbiter server: connected"}
      >
        <span
          aria-hidden="true"
          className={`size-2 shrink-0 rounded-full ${lost ? "bg-danger" : "bg-ok"}`}
        />
        <span className="max-sm:sr-only">Server</span>
      </span>
      {sep}
      <div inert={lost} className={`flex min-w-0 items-center gap-3 ${lost ? "opacity-50" : ""}`}>
        {current && (
          <>
            <span className="min-w-0 truncate max-sm:hidden">{current.name}</span>
            <ProfilePicker account={current} />
          </>
        )}
        <MapDisplayMenu disabled={!current?.game} />
      </div>
      {game && serverClock != null && (
        <>
          {sep}
          <span className="tabular-nums max-md:hidden">
            {server ? `${server.toUpperCase()} · ` : ""}
            {utcClock(serverClock + Math.max(0, now - arrivedAt(game)))} server
          </span>
        </>
      )}
      <span className="flex-1" />
      {lost ? (
        lostAt !== null && <span className="tabular-nums">last data {ago(now - lostAt)} ago</span>
      ) : (
        <FleetCounts />
      )}
    </footer>
  );
}

const countDot: Record<string, string> = {
  running: "bg-ok",
  paused: "bg-accent",
  offline: "bg-muted/40",
};

/** Fleet's chips as counts; each opens Fleet filtered that way. */
function FleetCounts() {
  const accounts = useAccounts();
  return (
    <nav aria-label="Fleet" className="flex shrink-0 items-center gap-1">
      {FLEET_FILTERS.map((f) => {
        const count = accounts.filter(f.test).length;
        if (f.key === "attention" && count === 0) return null;
        const attention = f.key === "attention";
        return (
          <Link
            key={f.key}
            to="/"
            search={{ status: f.key }}
            title={`${count} ${f.label}`}
            className={`flex h-5 items-center gap-1.5 rounded px-1.5 tabular-nums hover:bg-hover hover:text-fg ${attention ? "text-danger hover:text-danger" : ""}`}
          >
            {!attention && (
              <span aria-hidden="true" className={`size-2 rounded-full ${countDot[f.key]}`} />
            )}
            {count}
            <span className={attention ? "max-sm:sr-only" : "max-md:sr-only"}>{f.label}</span>
          </Link>
        );
      })}
    </nav>
  );
}

/** Under the toolbar while the server can't be reached: what happened and when it tries again. */
export function ConnectionLost() {
  const connection = useClient((s) => s.connection);
  const retryAt = useClient((s) => s.retryAt);
  const now = useNow(connection !== "open", 250);
  if (connection === "open") return null;
  const wait = retryAt === null ? 0 : Math.ceil((retryAt - now) / 1000);

  return (
    <div
      role="alert"
      className="flex min-h-8 shrink-0 flex-wrap items-center gap-x-2 gap-y-1 border-b border-danger/30 bg-danger/12 px-3 py-1 text-xs text-[color-mix(in_srgb,var(--color-danger)_55%,var(--color-fg))]"
    >
      <span aria-hidden="true" className="size-2 shrink-0 rounded-full bg-danger" />
      <span className="font-medium">Lost the connection to the Orbiter server.</span>
      <span>{wait > 0 ? `Reconnecting in ${wait} s…` : "Reconnecting…"}</span>
      <span className="flex-1" />
      {retryAt !== null && (
        <Button variant="alert" size="sm" onClick={retryNow}>
          Retry now
        </Button>
      )}
    </div>
  );
}
