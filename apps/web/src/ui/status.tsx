// An account's status: its dot, its label, and the fleet's filters by it.

import type { AccountStatus } from "../generated/AccountStatus";
import type { AccountView } from "../generated/AccountView";

const dot: Record<AccountStatus, string> = {
  offline: "bg-muted/40",
  connecting: "bg-warn animate-pulse",
  online: "bg-accent",
  running: "bg-ok shadow-[0_0_6px] shadow-ok/60",
  loggingOut: "bg-warn animate-pulse",
};

const statusLabel: Record<AccountStatus, string> = {
  offline: "Offline",
  connecting: "Connecting…",
  online: "Online",
  running: "Running",
  loggingOut: "Logging out…",
};

/** The status in words; running, what has the ship: "Running: Ore Seller". */
export function statusText(account: AccountView) {
  const doing = account.game?.doing;
  return account.status === "running" && doing ? `Running: ${doing}` : statusLabel[account.status];
}

/** Under the status on the map, while the bot runs: what Auto Rotation does (with a plan
 * running) and what keeps Auto Loadout's template off the ship. */
export function planLine(account: AccountView, loadoutWaiting: string | undefined) {
  if (account.status !== "running") return null;
  const rotation = account.rotation.running ? account.rotationStatus?.line : undefined;
  const parts = [
    rotation && `Rotation: ${rotation}`,
    loadoutWaiting && `Loadout: ${loadoutWaiting}`,
  ].filter(Boolean);
  return parts.length > 0 ? parts.join(" · ") : null;
}

export function StatusDot({ status }: { status: AccountStatus }) {
  return (
    <span
      aria-hidden="true"
      className={`inline-block size-2 shrink-0 rounded-full ${dot[status]}`}
    />
  );
}

export function Status({ account }: { account: AccountView }) {
  return (
    <span className="inline-flex items-center gap-1.5 text-muted">
      <StatusDot status={account.status} />
      {statusText(account)}
    </span>
  );
}

/** Why the last connect failed, if it did. */
export function Problem({ text, className = "" }: { text: string | null; className?: string }) {
  if (!text) return null;
  return <p className={`text-danger ${className}`}>{text}</p>;
}

/** What the connection button does: "Connect", "Cancel" while connecting, "Disconnect" (which
 * logs out as the game does), or "Disconnect now" while that logout counts down. */
export function connectionLabel(status: AccountStatus) {
  const labels: Record<AccountStatus, string> = {
    offline: "Connect",
    connecting: "Cancel",
    online: "Disconnect",
    running: "Disconnect",
    loggingOut: "Disconnect now",
  };
  return labels[status];
}

/** Fleet's filter chips: the bot flies, connected but stopped, not connected, or
 * the last connect failed. The status bar's counts open Fleet at `/?status=<key>`. */
export const FLEET_FILTERS = [
  { key: "running", label: "running", test: (a: AccountView) => a.status === "running" },
  { key: "paused", label: "paused", test: (a: AccountView) => a.status === "online" },
  { key: "offline", label: "offline", test: (a: AccountView) => a.status === "offline" },
  { key: "attention", label: "needs attention", test: (a: AccountView) => a.problem !== undefined },
] as const;

export type FleetFilter = (typeof FLEET_FILTERS)[number]["key"];
