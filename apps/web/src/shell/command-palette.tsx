// Ctrl/⌘+K: jump to any page or account, or run an action.

import {
  Command,
  CommandEmpty,
  CommandGroup,
  CommandGroupLabel,
  CommandInput,
  CommandItem,
  CommandItemIcon,
  CommandList,
} from "@ui-sdk/react/command";
import {
  createDialogController,
  Dialog,
  DialogBackdrop,
  DialogContent,
  DialogTitle,
} from "@ui-sdk/react/dialog";
import { useNavigate, useParams } from "@tanstack/react-router";
import {
  AppWindowIcon,
  CalendarDaysIcon,
  LayoutGridIcon,
  PlayIcon,
  PlugIcon,
  PlusIcon,
  SearchIcon,
  SlidersHorizontalIcon,
  SquareIcon,
  UnplugIcon,
  UserIcon,
  UsersIcon,
} from "lucide-react";
import type { ReactNode } from "react";
import { accountsWindow, NEW } from "../accounts/accounts-window";
import { connectAll, toggleBot, toggleConnection } from "../accounts/actions";
import type { AccountView } from "../generated/AccountView";
import { eventsWindow } from "../events/events-window";
import { settingsWindow } from "../settings/settings-window";
import { gameWindows, WINDOWS } from "../windows/game-windows";
import { connectionLabel } from "../ui/status";
import { backdrop, popupItem } from "../ui/styles";

export const palette = createDialogController();

type Item = { value: string; label: string; icon: ReactNode; keywords?: string[]; run: () => void };

export function CommandPalette({ accounts }: { accounts: AccountView[] }) {
  const navigate = useNavigate();
  const account = useParams({ strict: false }).id;

  const goTo: Item[] = [
    {
      value: "go/fleet",
      label: "Fleet",
      icon: <LayoutGridIcon />,
      keywords: ["home", "overview"],
      run: () => void navigate({ to: "/" }),
    },
    ...accounts.map((a) => ({
      value: `go/${a.id}`,
      label: a.name,
      icon: <UserIcon />,
      keywords: [a.login.type === "Password" ? a.login.username : "session id", a.server ?? ""],
      run: () => void navigate({ to: "/accounts/$id", params: { id: a.id } }),
    })),
  ];
  const actions: Item[] = [
    {
      value: "accounts",
      label: "Manage accounts",
      icon: <UsersIcon />,
      keywords: ["edit", "settings"],
      run: () => void accountsWindow.open(),
    },
    {
      value: "bot-settings",
      label: "Bot settings",
      icon: <SlidersHorizontalIcon />,
      keywords: ["profile", "config", "module"],
      run: () => void settingsWindow.open(),
    },
    ...WINDOWS.map((w) => ({
      value: `window/${w.id}`,
      label: `In-game: ${w.label}`,
      icon: <AppWindowIcon />,
      keywords: ["in-game", "window", ...w.keywords.split(" ")],
      run: () => void gameWindows.open({ payload: { id: account, window: w.id } }),
    })),
    {
      value: "events",
      label: "Events",
      icon: <CalendarDaysIcon />,
      keywords: ["event", "season pass", "galaxy trek", "calendar"],
      run: () => void eventsWindow.open(),
    },
    {
      value: "add-account",
      label: "Add account",
      icon: <PlusIcon />,
      keywords: ["new", "create"],
      run: () => void accountsWindow.open({ payload: NEW }),
    },
    {
      value: "connect-all",
      label: "Connect all",
      icon: <PlugIcon />,
      keywords: ["login"],
      run: () => void connectAll(accounts),
    },
    ...accounts.flatMap((a): Item[] => [
      {
        value: `bot/${a.id}`,
        label: `${a.running ? "Stop" : "Start"} ${a.name}`,
        icon: a.running ? <SquareIcon /> : <PlayIcon />,
        run: () => void toggleBot(a),
      },
      {
        value: `connection/${a.id}`,
        label: `${connectionLabel(a.status)} ${a.name}`,
        icon: a.status === "offline" ? <PlugIcon /> : <UnplugIcon />,
        keywords: ["login", "logout"],
        run: () => void toggleConnection(a),
      },
    ]),
  ];

  function run(value: string) {
    palette.close();
    [...goTo, ...actions].find((item) => item.value === value)?.run();
  }

  return (
    <Dialog controller={palette}>
      <DialogBackdrop className={backdrop} />
      <DialogContent className="fixed top-[12vh] left-1/2 w-[min(36rem,calc(100vw-2rem))] -translate-x-1/2 overflow-hidden rounded-xl border border-line bg-surface text-fg shadow-2xl transition-opacity duration-100 data-ending-style:opacity-0 data-starting-style:opacity-0">
        <DialogTitle className="sr-only">Command palette</DialogTitle>
        <Command onAction={run}>
          <div className="flex items-center gap-2 border-b border-line px-3">
            <SearchIcon aria-hidden="true" className="size-4 text-muted" />
            <CommandInput
              aria-label="Search"
              placeholder="Search accounts and actions…"
              className="h-11 flex-1 bg-transparent outline-none placeholder:text-muted/60"
            />
          </div>
          <CommandEmpty className="text-center text-muted data-empty:p-6">
            Nothing found.
          </CommandEmpty>
          <CommandList className="max-h-[min(20rem,calc(100dvh-12vh-5rem))] overflow-y-auto p-1.5">
            <Group label="Go to" items={goTo} />
            <Group label="Actions" items={actions} />
          </CommandList>
        </Command>
      </DialogContent>
    </Dialog>
  );
}

function Group({ label, items }: { label: string; items: Item[] }) {
  return (
    <CommandGroup className="mb-1">
      <CommandGroupLabel className="px-2 pt-1.5 pb-1 text-xs text-muted">{label}</CommandGroupLabel>
      {items.map((item) => (
        <CommandItem
          key={item.value}
          value={item.value}
          keywords={item.keywords}
          className={popupItem}
        >
          <CommandItemIcon>{item.icon}</CommandItemIcon>
          {item.label}
        </CommandItem>
      ))}
    </CommandGroup>
  );
}
