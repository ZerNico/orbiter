// The bar across the top: which account, its controls, then the app's tools.

import { DialogTrigger } from "@ui-sdk/react/dialog";
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@ui-sdk/react/menu";
import { SelectValue } from "@ui-sdk/react/select";
import { useShortcutHint } from "@ui-sdk/react/shortcuts";
import { Link, useNavigate } from "@tanstack/react-router";
import {
  ChevronDownIcon,
  EllipsisIcon,
  LayoutGridIcon,
  OrbitIcon,
  PlusIcon,
  SearchIcon,
  SlidersHorizontalIcon,
  UsersIcon,
} from "lucide-react";
import { accountsWindow, NEW } from "../accounts/accounts-window";
import { AccountControls } from "../accounts/controls";
import { useAccount, useAccounts } from "../client";
import type { AccountView } from "../generated/AccountView";
import { Button, buttonClass } from "../ui/button";
import { StatusDot } from "../ui/status";
import { popup, popupItem } from "../ui/styles";
import { settingsWindow } from "../settings/settings-window";
import { palette } from "./command-palette";
import { Picker } from "../ui/select";

/** `current`: the account whose page is open. */
export function Toolbar({ current: id }: { current: string | undefined }) {
  const current = useAccount(id);
  const searchHint = useShortcutHint("mod+k");
  // Below `lg` the tools show just their icons; below `sm` they move into the ⋯ menu.
  const label = "max-lg:sr-only";

  return (
    <header className="flex h-[calc(2.75rem+env(safe-area-inset-top))] shrink-0 items-center gap-2 border-b border-line bg-panel pt-[env(safe-area-inset-top)] pr-[max(0.75rem,env(safe-area-inset-right))] pl-[max(0.75rem,env(safe-area-inset-left))]">
      <OrbitIcon aria-label="Orbiter" className="mr-1 size-4 shrink-0 text-accent max-sm:hidden" />
      <AccountSwitcher current={current} />
      {current && <AccountControls account={current} collapse />}

      <div className="flex-1 max-sm:hidden" />

      <div className="flex items-center gap-2 max-sm:hidden">
        <Link
          to="/"
          activeOptions={{ exact: true, includeSearch: false }}
          className={buttonClass("ghost")}
          activeProps={{ className: "bg-active! text-fg!" }}
          title="Fleet"
        >
          <LayoutGridIcon aria-hidden="true" />
          <span className={label}>Fleet</span>
        </Link>
        <Button
          variant="ghost"
          title="Bot settings"
          onClick={() => void settingsWindow.open({ payload: current?.id })}
        >
          <SlidersHorizontalIcon aria-hidden="true" />
          <span className={label}>Bot settings</span>
        </Button>
        <Button
          variant="ghost"
          title="Accounts"
          onClick={() => void accountsWindow.open({ payload: current?.id })}
        >
          <UsersIcon aria-hidden="true" />
          <span className={label}>Accounts</span>
        </Button>
        <Button
          variant="ghost"
          aria-label="Add account"
          title="Add account"
          size="icon"
          onClick={() => void accountsWindow.open({ payload: NEW })}
        >
          <PlusIcon aria-hidden="true" />
        </Button>
      </div>
      <DialogTrigger
        controller={palette}
        shortcut="mod+k"
        title="Search"
        className={`${buttonClass()} justify-start font-normal text-muted lg:w-44 max-sm:hidden`}
      >
        <SearchIcon aria-hidden="true" />
        <span className={label}>Search</span>
        <kbd aria-hidden="true" className="ml-auto font-sans text-xs text-muted/70 max-lg:hidden">
          {searchHint.text}
        </kbd>
      </DialogTrigger>
      <MoreMenu current={current} />
    </header>
  );
}

/** The tools, on a phone. */
function MoreMenu({ current }: { current: AccountView | undefined }) {
  const navigate = useNavigate();
  return (
    <Menu>
      <MenuTrigger aria-label="More" className={`${buttonClass("ghost", "icon")} sm:hidden`}>
        <EllipsisIcon aria-hidden="true" />
      </MenuTrigger>
      <MenuContent align="end" className={popup}>
        <MenuItem className={popupItem} onSelect={() => void navigate({ to: "/" })}>
          <LayoutGridIcon aria-hidden="true" />
          Fleet
        </MenuItem>
        <MenuItem
          className={popupItem}
          onSelect={() => void settingsWindow.open({ payload: current?.id })}
        >
          <SlidersHorizontalIcon aria-hidden="true" />
          Bot settings
        </MenuItem>
        <MenuItem
          className={popupItem}
          onSelect={() => void accountsWindow.open({ payload: current?.id })}
        >
          <UsersIcon aria-hidden="true" />
          Accounts
        </MenuItem>
        <MenuItem className={popupItem} onSelect={() => void accountsWindow.open({ payload: NEW })}>
          <PlusIcon aria-hidden="true" />
          Add account
        </MenuItem>
        <MenuItem className={popupItem} onSelect={() => void palette.open()}>
          <SearchIcon aria-hidden="true" />
          Search
        </MenuItem>
      </MenuContent>
    </Menu>
  );
}

function AccountSwitcher({ current }: { current: AccountView | undefined }) {
  const navigate = useNavigate();
  const accounts = useAccounts();

  return (
    <Picker
      label="Account"
      value={current?.id ?? null}
      options={accounts.map((a) => a.id)}
      name={(id) => accounts.find((a) => a.id === id)?.name ?? id}
      renderIcon={(id) => (
        <StatusDot status={accounts.find((a) => a.id === id)?.status ?? "offline"} />
      )}
      placeholder={accounts.length ? "Choose an account" : "No accounts"}
      disabled={accounts.length === 0}
      className="h-7 w-52 shrink rounded-md border border-line bg-surface px-2 hover:bg-active max-sm:flex-1"
      trigger={
        <>
          {/* Ours, not SelectValueIcon: that keeps the icon from when the item was chosen. */}
          {current && <StatusDot status={current.status} />}
          <SelectValue className="flex-1 truncate data-placeholder:text-muted" />
          <ChevronDownIcon aria-hidden="true" className="size-3.5 text-muted" />
        </>
      }
      onChange={(id) => id && void navigate({ to: "/accounts/$id", params: { id } })}
    />
  );
}
