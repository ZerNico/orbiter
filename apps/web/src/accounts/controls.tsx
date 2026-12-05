// Start/Stop and Connect/Disconnect buttons for an account.

import { PlayIcon, PlugIcon, SquareIcon, UnplugIcon } from "lucide-react";
import type { AccountView } from "../generated/AccountView";
import { Button } from "../ui/button";
import { connectionLabel } from "../ui/status";
import { toggleBot, toggleConnection } from "./actions";

/** Start/Stop and Connect/Disconnect for one account. `quiet` for rows in a list; `collapse`
 * shows just the icons on narrow screens (the toolbar). */
export function AccountControls({
  account,
  quiet,
  collapse,
}: {
  account: AccountView;
  quiet?: boolean;
  collapse?: boolean;
}) {
  const label = collapse ? "max-md:sr-only" : "";
  const running = account.running;
  const offline = account.status === "offline";

  return (
    <>
      <Button
        variant={quiet ? "ghost" : running ? "default" : "primary"}
        onClick={() => toggleBot(account)}
      >
        {running ? <SquareIcon aria-hidden="true" /> : <PlayIcon aria-hidden="true" />}
        <span className={label}>{running ? "Stop" : "Start"}</span>
      </Button>
      <Button variant={quiet ? "ghost" : "default"} onClick={() => toggleConnection(account)}>
        {offline ? <PlugIcon aria-hidden="true" /> : <UnplugIcon aria-hidden="true" />}
        <span className={label}>{connectionLabel(account.status)}</span>
      </Button>
    </>
  );
}
