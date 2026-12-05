// What you can do to an account from anywhere in the UI. Failures show as toasts.

import { AlertDialog, createConfirm } from "@ui-sdk/react/alert-dialog";
import { call } from "../client";
import type { AccountView } from "../generated/AccountView";
import { ConfirmBody, ConfirmContent } from "../ui/dialog";
import { attempt } from "../ui/attempt";

/** Starts or stops the bot. Starting connects first if needed. */
export function toggleBot(account: AccountView) {
  return account.running
    ? attempt(`Couldn't stop ${account.name}`, () => call({ type: "StopAccount", id: account.id }))
    : attempt(`Couldn't start ${account.name}`, () =>
        call({ type: "StartAccount", id: account.id }),
      );
}

export function toggleConnection(account: AccountView) {
  return account.status === "offline"
    ? attempt(`Couldn't connect ${account.name}`, () =>
        call({ type: "ConnectAccount", id: account.id }),
      )
    : attempt(`Couldn't disconnect ${account.name}`, () =>
        call({ type: "DisconnectAccount", id: account.id }),
      );
}

/** Opens NaNaClient on the account's session, or closes it; the bot plays on. */
export function toggleWatch(account: AccountView) {
  return attempt(`Couldn't ${account.watching ? "close" : "open"} the game window`, () =>
    call({ type: "WatchGame", id: account.id, open: !account.watching }),
  );
}

export function connectAll(accounts: AccountView[]) {
  return Promise.all(accounts.filter((a) => a.status === "offline").map(toggleConnection));
}

/** Asks whether to delete `name`; `detail` says what that means. Resolves whether to. */
export const confirmDelete = createConfirm<{ name: string; detail: string }>();

/** Asks first. Resolves whether it was deleted; the server refuses while it's connected. */
export async function deleteAccount(account: AccountView): Promise<boolean> {
  const detail = "Its sign-in is removed from this Orbiter. This can't be undone.";
  if (!(await confirmDelete({ name: account.name, detail }))) return false;
  let deleted = false;
  await attempt(`Couldn't delete ${account.name}`, async () => {
    await call({ type: "DeleteAccount", id: account.id });
    deleted = true;
  });
  return deleted;
}

/** Rendered once, in the shell. */
export function ConfirmDeleteDialog() {
  return (
    <AlertDialog controller={confirmDelete.controller}>
      <ConfirmContent<{ name: string; detail: string }>>
        {(payload) => (
          <ConfirmBody
            title={`Delete ${payload?.name}?`}
            description={payload?.detail}
            confirm="Delete"
            destroys
          />
        )}
      </ConfirmContent>
    </AlertDialog>
  );
}
