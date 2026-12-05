// The Fleet's bulk actions: the floating bar over a selection, its Set and Flags menus, and the
// confirmation before what disconnects.

import { AlertDialog, createConfirm } from "@ui-sdk/react/alert-dialog";
import { Input } from "@ui-sdk/react/input";
import {
  Menu,
  MenuContent,
  MenuGroupLabel,
  MenuGroup,
  MenuItem,
  MenuSeparator,
  MenuSub,
  MenuSubContent,
  MenuSubTrigger,
  MenuTrigger,
} from "@ui-sdk/react/menu";
import { Popover, PopoverContent, PopoverTrigger } from "@ui-sdk/react/popover";
import { toast } from "@ui-sdk/react/toast";
import {
  CheckIcon,
  ChevronDownIcon,
  ChevronRightIcon,
  LogOutIcon,
  MinusIcon,
  PauseIcon,
  PlayIcon,
  RotateCwIcon,
  UnplugIcon,
  XIcon,
} from "lucide-react";
import { useSyncExternalStore } from "react";
import { serverOf, Swatch } from "../accounts/groups";
import { call, useClient } from "../client";
import type { AccountGroup } from "../generated/AccountGroup";
import type { AccountView } from "../generated/AccountView";
import type { BulkAction } from "../generated/BulkAction";
import type { BulkFlag } from "../generated/BulkFlag";
import type { ModuleKind } from "../generated/ModuleKind";
import { MODULES } from "../settings/scheduler";
import { buttonClass } from "../ui/button";
import { ConfirmBody, ConfirmContent } from "../ui/dialog";
import { StatusDot } from "../ui/status";
import { inputBase, popup, popupItem, sectionLabel } from "../ui/styles";
import { attempt } from "../ui/attempt";
import { BareCheckbox } from "../ui/checkbox";

/** Runs `action` on `ids` and says what was done. */
function bulk(ids: string[], action: BulkAction) {
  return attempt("Couldn't do that", async () => {
    const { report } = await call({ type: "Bulk", ids, action });
    toast.info(report);
  });
}

/** How many accounts `ids` are: "3 accounts", "GateGuy". */
function scope(accounts: AccountView[]) {
  return accounts.length === 1 ? (accounts[0]?.name ?? "") : `${accounts.length} accounts`;
}

type Ask = {
  title: string;
  detail: string;
  confirm: string;
  destroys?: boolean;
  accounts: AccountView[];
  /** The logins' stagger, for what logs in again. */
  stagger?: number;
};

/** Asks first before what ends sessions. Resolves whether to. */
const confirmBulk = createConfirm<Ask>();

function reconnect(accounts: AccountView[]) {
  void confirmBulk({
    title: `Reconnect ${scope(accounts)}?`,
    detail: "Close each connection and log in again.",
    confirm: "Reconnect",
    accounts,
    stagger: stagger(),
  }).then((yes) => {
    if (yes) void bulk(ids(accounts), { type: "Reconnect", stagger: stagger() });
  });
}

export function logOut(accounts: AccountView[]) {
  void confirmBulk({
    title: `Log out ${scope(accounts)} safely?`,
    detail: "Fly to safety, log out in game, then end each session (no reconnect)",
    confirm: "Log out safely",
    accounts,
  }).then((yes) => {
    if (yes) void bulk(ids(accounts), { type: "LogOut" });
  });
}

export function disconnect(accounts: AccountView[]) {
  void confirmBulk({
    title: `Disconnect ${scope(accounts)} now?`,
    detail: "Close each connection immediately, wherever the ship is",
    confirm: "Disconnect",
    destroys: true,
    accounts,
  }).then((yes) => {
    if (yes) void bulk(ids(accounts), { type: "Disconnect" });
  });
}

function moveToGroup(accounts: AccountView[], group: string | null) {
  return attempt("Couldn't move them", () =>
    call({ type: "SetAccountGroup", ids: ids(accounts), group }),
  );
}

export const ids = (accounts: AccountView[]) => accounts.map((a) => a.id);

/** Rendered once, by the Fleet page. */
export function ConfirmBulkDialog() {
  return (
    <AlertDialog controller={confirmBulk.controller}>
      <ConfirmContent<Ask>>
        {(ask) => (
          <ConfirmBody
            title={ask?.title}
            description={ask?.detail}
            confirm={ask?.confirm ?? ""}
            destroys={ask?.destroys}
          >
            <ul className="mt-1.5 max-h-40 overflow-y-auto rounded-md border border-line bg-bg py-1">
              {ask?.accounts.map((a) => (
                <li key={a.id} className="flex h-6.5 items-center gap-2 px-2.5">
                  <StatusDot status={a.status} />
                  <span className="truncate">{a.name}</span>
                  <span className="ml-auto text-[11px] text-muted/70">{serverOf(a)}</span>
                </li>
              ))}
            </ul>
            {ask?.stagger !== undefined && ask.accounts.length > 1 && (
              <p className="text-xs text-muted">
                Stagger <span className="font-medium text-fg">{ask.stagger} s</span> between
                accounts
              </p>
            )}
          </ConfirmBody>
        )}
      </ConfirmContent>
    </AlertDialog>
  );
}

// The stagger between a bulk Start's or Reconnect's logins, remembered in this browser.
const STAGGER_KEY = "orbiter.fleet.stagger";
const staggerListeners = new Set<() => void>();
let staggerSeconds = readStagger();

function readStagger() {
  try {
    const raw = localStorage.getItem(STAGGER_KEY);
    const n = Number(raw);
    return raw !== null && Number.isFinite(n) && n >= 0 ? Math.min(n, 600) : 10;
  } catch {
    return 10;
  }
}

function stagger() {
  return staggerSeconds;
}

function setStagger(seconds: number) {
  staggerSeconds = Math.max(0, Math.min(600, Math.round(seconds)));
  try {
    localStorage.setItem(STAGGER_KEY, String(staggerSeconds));
  } catch {
    // Kept for this visit only.
  }
  for (const l of staggerListeners) l();
}

function useStagger() {
  return useSyncExternalStore((l) => {
    staggerListeners.add(l);
    return () => staggerListeners.delete(l);
  }, stagger);
}

/** One of the bar's actions: its icon, and its label where there's room. */
function barAction(label: string, Icon: typeof PlayIcon, run: () => unknown, danger = false) {
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      onClick={() => void run()}
      className={`${buttonClass("ghost")} ${danger ? "text-danger!" : "text-fg!"}`}
    >
      <Icon aria-hidden="true" />
      <span className="hidden md:inline">{label}</span>
    </button>
  );
}

/** The bar over a selection, floating at the bottom of the table. */
export function BulkBar({ selected, onClear }: { selected: AccountView[]; onClear: () => void }) {
  const seconds = useStagger();
  return (
    <div
      role="toolbar"
      aria-label="Selected accounts"
      className="pointer-events-auto flex flex-wrap items-center justify-center gap-0.5 rounded-[10px] border border-white/12 bg-surface py-1.5 pr-1.5 pl-3 whitespace-nowrap shadow-[0_16px_40px_rgb(0_0_0/0.6)]"
    >
      <span className="mr-1.5 font-semibold tabular-nums">
        {selected.length}
        <span className="hidden sm:inline"> selected</span>
      </span>
      {barAction("Start", PlayIcon, () =>
        bulk(ids(selected), { type: "Start", stagger: stagger() }),
      )}
      {barAction("Stop", PauseIcon, () => bulk(ids(selected), { type: "Stop" }))}
      {barAction("Reconnect", RotateCwIcon, () => reconnect(selected))}
      {barAction("Log out safely", LogOutIcon, () => logOut(selected))}
      {barAction("Disconnect", UnplugIcon, () => disconnect(selected), true)}
      <span aria-hidden="true" className="mx-1 h-4 w-px shrink-0 bg-line" />
      <SetMenu selected={selected} />
      <FlagsMenu selected={selected} />
      <Popover>
        <PopoverTrigger className={buttonClass("ghost")} title="Stagger between logins">
          <span className="hidden sm:inline">Stagger</span>
          <span className="text-fg tabular-nums">{seconds} s</span>
        </PopoverTrigger>
        <PopoverContent side="top" className={`${popup} flex w-52 flex-col gap-2 p-3`}>
          <label className="flex items-center gap-2 text-xs text-muted">
            Between logins
            <Input
              aria-label="Seconds between logins"
              inputMode="numeric"
              value={String(seconds)}
              onValueChange={(v) => setStagger(Number(v.replace(/\D/g, "")) || 0)}
              className={`${inputBase} h-7 w-16 text-right tabular-nums`}
            />
            s
          </label>
        </PopoverContent>
      </Popover>
      <button
        type="button"
        aria-label="Clear the selection"
        onClick={onClear}
        className={buttonClass("ghost", "icon")}
      >
        <XIcon aria-hidden="true" />
      </button>
    </div>
  );
}

const sub = `${popup} max-h-(--available-height) overflow-y-auto`;

/** Set ▾: module, profile, group, scheduler. */
function SetMenu({ selected }: { selected: AccountView[] }) {
  const profiles = useClient((s) => s.profiles);
  const groups = useClient((s) => s.groups);
  const to = (action: BulkAction) => bulk(ids(selected), action);
  return (
    <Menu>
      <MenuTrigger className={`${buttonClass()} ml-0.5`}>
        Set
        <ChevronDownIcon aria-hidden="true" className="text-muted" />
      </MenuTrigger>
      <MenuContent side="top" align="start" className={sub}>
        <MenuSub>
          <MenuSubTrigger className={popupItem}>
            Set module
            <ChevronRightIcon aria-hidden="true" className="ml-auto" />
          </MenuSubTrigger>
          <MenuSubContent className={sub}>
            {(Object.entries(MODULES) as [ModuleKind, string][]).map(([module, label]) => (
              <MenuItem
                key={module}
                className={popupItem}
                onSelect={() => to({ type: "SetModule", module })}
              >
                {label}
              </MenuItem>
            ))}
          </MenuSubContent>
        </MenuSub>
        <MenuSub>
          <MenuSubTrigger className={popupItem}>
            Set profile
            <ChevronRightIcon aria-hidden="true" className="ml-auto" />
          </MenuSubTrigger>
          <MenuSubContent className={sub}>
            {profiles.map((p) => (
              <MenuItem
                key={p.name}
                className={popupItem}
                onSelect={() => to({ type: "SetProfile", profile: p.name })}
              >
                {p.name}
              </MenuItem>
            ))}
          </MenuSubContent>
        </MenuSub>
        <GroupSub accounts={selected} groups={groups} />
        <MenuSeparator className="my-1 h-px bg-line" />
        <MenuItem className={popupItem} onSelect={() => to({ type: "Scheduler", on: true })}>
          Start scheduler
        </MenuItem>
        <MenuItem className={popupItem} onSelect={() => to({ type: "Scheduler", on: false })}>
          Stop scheduler
        </MenuItem>
      </MenuContent>
    </Menu>
  );
}

/** Move to group ›, for a menu. */
export function GroupSub({
  accounts,
  groups,
}: {
  accounts: AccountView[];
  groups: AccountGroup[];
}) {
  return (
    <MenuSub>
      <MenuSubTrigger className={popupItem}>
        Move to group
        <ChevronRightIcon aria-hidden="true" className="ml-auto" />
      </MenuSubTrigger>
      <MenuSubContent className={sub}>
        {groups.map((g) => (
          <MenuItem key={g.id} className={popupItem} onSelect={() => moveToGroup(accounts, g.id)}>
            <Swatch colour={g.colour} />
            {g.name}
          </MenuItem>
        ))}
        <MenuItem className={popupItem} onSelect={() => moveToGroup(accounts, null)}>
          <Swatch />
          Ungrouped
        </MenuItem>
      </MenuSubContent>
    </MenuSub>
  );
}

const FLAGS: [BulkFlag, string, (a: AccountView) => boolean][] = [
  ["AutoLogin", "Auto login", (a) => a.options.connectOnLaunch],
  ["AutoStart", "Auto start", (a) => a.options.startOnConnect],
  ["Proxy", "Proxy", (a) => a.proxy?.enabled === true],
];

/** Flags ▾: each flag on, off or mixed over the selection; a click sets it for all. */
function FlagsMenu({ selected }: { selected: AccountView[] }) {
  return (
    <Menu>
      <MenuTrigger className={`${buttonClass()} ml-1`}>
        Flags
        <ChevronDownIcon aria-hidden="true" className="text-muted" />
      </MenuTrigger>
      <MenuContent side="top" align="start" className={`${popup} min-w-52`}>
        <MenuGroup>
          <MenuGroupLabel className={`px-2 py-1 ${sectionLabel}`}>{scope(selected)}</MenuGroupLabel>
          {FLAGS.map(([flag, label, on]) => {
            const count = selected.filter(on).length;
            const state = count === 0 ? false : count === selected.length ? true : "mixed";
            return (
              <MenuItem
                key={flag}
                closeOnSelect={false}
                className={popupItem}
                onSelect={() => bulk(ids(selected), { type: "Flag", flag, on: state !== true })}
              >
                <TriBox checked={state} />
                {label}
                {state === "mixed" && (
                  <span className="ml-auto pl-3 text-[11px] text-muted tabular-nums">
                    {count} of {selected.length}
                  </span>
                )}
              </MenuItem>
            );
          })}
        </MenuGroup>
        <MenuSeparator className="my-1 h-px bg-line" />
        <p className="px-2 py-1 text-[11.5px] text-muted/70">Applies at the account's next login</p>
      </MenuContent>
    </Menu>
  );
}

/** A check box's look, on, off or mixed, for inside a menu item. */
function TriBox({ checked }: { checked: boolean | "mixed" }) {
  return (
    <span
      aria-hidden="true"
      className={`grid size-3.5 shrink-0 place-items-center rounded-[3px] border ${checked ? "border-accent bg-accent text-white" : "border-line bg-bg"} [&_svg]:!size-2.5 [&_svg]:!text-white`}
    >
      {checked === "mixed" ? (
        <MinusIcon strokeWidth={3} />
      ) : checked ? (
        <CheckIcon strokeWidth={3} />
      ) : null}
    </span>
  );
}

/** A table's check box, which can be mixed: a group's or the whole list's. */
export function SelectBox({
  checked,
  onChange,
  label,
}: {
  checked: boolean | "mixed";
  onChange: (checked: boolean) => void;
  label: string;
}) {
  return (
    <BareCheckbox
      label={label}
      checked={checked}
      onChange={onChange}
      onClick={(e) => e.stopPropagation()}
    />
  );
}
