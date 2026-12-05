import type { AccountView } from "../generated/AccountView";

const live = (a: AccountView) => a.status === "online" || a.status === "running";

/** The account a profile's settings show game data from (auction lots, recipes, owned items):
 * the one open if it runs this profile, else a live one that does, else the one open, else any
 * live one. */
export function dataSource(
  accounts: AccountView[],
  open: AccountView | undefined,
  profile: string,
): AccountView | undefined {
  const runs = (a: AccountView) => a.profile === profile;
  if (open && runs(open) && live(open)) return open;
  return (
    accounts.find((a) => runs(a) && live(a)) ??
    (open && live(open) ? open : undefined) ??
    accounts.find(live) ??
    open
  );
}
