// Account groups: named and coloured, shared by every account.

import type { AccountGroup } from "../generated/AccountGroup";
import type { AccountView } from "../generated/AccountView";

/** The colours a group can have. */
export const PALETTE = [
  "#3fb97a",
  "#a77bf3",
  "#e0a33a",
  "#5b8def",
  "#e5534b",
  "#4fc1c9",
  "#8d8d98",
];

/** The accounts of each group, in the groups' order, then the ungrouped ones (`group` null).
 * Groups without accounts are left out unless `empty`. */
export function grouped(
  accounts: AccountView[],
  groups: AccountGroup[],
  empty = false,
): { group: AccountGroup | null; accounts: AccountView[] }[] {
  const known = new Set(groups.map((g) => g.id));
  const sections = groups.map((group) => ({
    group: group as AccountGroup | null,
    accounts: accounts.filter((a) => a.group === group.id),
  }));
  sections.push({
    group: null,
    accounts: accounts.filter((a) => a.group === undefined || !known.has(a.group)),
  });
  return sections.filter((s) => empty || s.accounts.length > 0);
}

/** A group's colour square; ungrouped is a faint grey one. */
export function Swatch({ colour, className = "size-2" }: { colour?: string; className?: string }) {
  return (
    <span
      aria-hidden="true"
      className={`inline-block shrink-0 rounded-[3px] ${colour ? "" : "bg-white/20"} ${className}`}
      style={colour ? { background: colour } : undefined}
    />
  );
}

/** The server an account flies on: where it landed, else the one set. */
export function serverOf(account: AccountView) {
  return account.session?.server ?? account.server ?? "";
}
