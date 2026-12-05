// The app frame: toolbar, the current page, status bar, and the windows every page can open.

import { Outlet, useParams } from "@tanstack/react-router";
import { useEffect } from "react";
import { AccountsWindow, accountsWindow, NEW } from "../accounts/accounts-window";
import { ConfirmDeleteDialog } from "../accounts/actions";
import { useClient } from "../client";
import { EventsWindow } from "../events/events-window";
import { ReplayWindow } from "../pages/replay-window";
import { SettingsWindow } from "../settings/settings-window";
import { GameWindowsWindow } from "../windows/game-windows";
import { CommandPalette } from "./command-palette";
import { Login } from "./login";
import { ConnectionLost, StatusBar } from "./status-bar";
import { Toasts } from "./toasts";
import { Toolbar } from "./toolbar";

/** Open the Accounts window once per page load when there are none. */
let offeredFirstAccount = false;

export function Layout() {
  const { connection, loaded, accounts } = useClient();
  const id = useParams({ strict: false }).id;
  const current = accounts.find((a) => a.id === id);

  useEffect(() => {
    if (loaded && accounts.length === 0 && !offeredFirstAccount) {
      offeredFirstAccount = true;
      void accountsWindow.open({ payload: NEW });
    }
  }, [loaded, accounts.length]);

  if (connection === "loggedOut") return <Login />;
  if (!loaded) {
    return (
      <main className="grid h-dvh place-items-center text-muted">
        {connection === "offline" ? "Can't reach the server. Retrying…" : "Connecting…"}
      </main>
    );
  }

  // While the server can't be reached nothing here is live: dimmed, and it takes no input.
  const lost = connection !== "open";
  const dim = lost ? "pointer-events-none opacity-50 select-none" : "";

  return (
    <div className="flex h-dvh flex-col">
      <div inert={lost} className={dim}>
        <Toolbar accounts={accounts} current={current} />
      </div>
      <ConnectionLost />
      <main
        inert={lost}
        className={`flex min-h-0 flex-1 flex-col pr-[env(safe-area-inset-right)] pl-[env(safe-area-inset-left)] ${dim}`}
      >
        <Outlet />
      </main>
      <StatusBar accounts={accounts} current={current} />
      <CommandPalette accounts={accounts} />
      <AccountsWindow />
      <SettingsWindow />
      <GameWindowsWindow />
      <EventsWindow />
      <ReplayWindow />
      <ConfirmDeleteDialog />
      <Toasts />
    </div>
  );
}
