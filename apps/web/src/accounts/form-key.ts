// When the Accounts window rebuilds its form. Pure, for the tests (`node --test`).

import type { AccountView } from "../generated/AccountView";

/** What the form shows of a saved account, as a string to compare; `""` for none yet. */
export function savedFields(account: AccountView | undefined): string {
  if (!account) return "";
  const { name, server, login, options, proxy, profile, group } = account;
  return JSON.stringify({ name, server, login, options, proxy, profile, group });
}

/** The form's key. It is rebuilt for another account, on Revert, and when the saved fields
 * change (a save arriving after the call returned, say), but not while it has unsaved edits:
 * `held` is then the saved fields it was built from. */
export function formKey(
  selected: string,
  revision: number,
  saved: string,
  held: string | null,
): string {
  return `${selected}/${revision}/${held ?? saved}`;
}
