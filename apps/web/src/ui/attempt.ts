// A failed call's text, and running a call that says in a toast when it fails.

import { toast } from "@ui-sdk/react/toast";

/** What went wrong, as text. */
export const errorText = (e: unknown) => (e instanceof Error ? e.message : String(e));

/** Runs `action`; if it fails, says so in a toast. Resolves either way. */
export async function attempt(title: string, action: () => Promise<unknown>) {
  try {
    await action();
  } catch (e) {
    toast.error(title, { description: errorText(e) });
  }
}
