// The Fleet: every account. Chips that filter by status, the rates, a grouped table (folding
// groups, multi-select, drag order, chosen columns) and a bulk bar over the selection.

import { useNavigate, useSearch } from "@tanstack/react-router";
import {
  Menu,
  MenuCheckboxItem,
  MenuContent,
  MenuGroup,
  MenuGroupLabel,
  MenuItem,
  MenuItemIndicator,
  MenuSeparator,
  MenuTrigger,
} from "@ui-sdk/react/menu";
import {
  CheckIcon,
  ChevronDownIcon,
  Columns3Icon,
  EllipsisIcon,
  GripVerticalIcon,
  PauseIcon,
  PlayIcon,
  PlugIcon,
  PlusIcon,
  PowerIcon,
} from "lucide-react";
import { useState, type ReactNode } from "react";
import { accountsWindow, NEW } from "../accounts/accounts-window";
import { connectAll, toggleBot, toggleConnection, toggleWatch } from "../accounts/actions";
import { grouped, serverOf, Swatch } from "../accounts/groups";
import { call, useClient, useAccounts } from "../client";
import type { AccountGroup } from "../generated/AccountGroup";
import type { AccountView } from "../generated/AccountView";
import { MODULES } from "../settings/scheduler";
import { Button, buttonClass } from "../ui/button";
import { connectionLabel, FLEET_FILTERS, StatusDot, statusText } from "../ui/status";
import { popup, popupItem, sectionLabel } from "../ui/styles";
import { useStored } from "../ui/stored";
import {
  BulkBar,
  ConfirmBulkDialog,
  disconnect,
  GroupSub,
  ids,
  logOut,
  SelectBox,
} from "./fleet-bulk";
import { AccountGroupsDialog } from "./fleet-groups";
import { IngameGroups } from "./fleet-ingame";
import { RedeemVoucherDialog } from "./fleet-voucher";
import {
  SegmentedControl,
  SegmentedControlIndicator,
  SegmentedControlItem,
} from "@ui-sdk/react/segmented-control";
import { attempt } from "../ui/attempt";
import { SearchField } from "../ui/search-field";
import { num, uptime } from "../ui/format";
import { Meter, MeterIndicator, MeterTrack } from "@ui-sdk/react/meter";
import { lowerHalf, moveBefore, toggle } from "../ui/list";
import { matches, words } from "../ui/words";

export function FleetPage() {
  const accounts = useAccounts();
  const groups = useClient((s) => s.groups);
  const { status } = useSearch({ from: "/" });
  const navigate = useNavigate();
  const [query, setQuery] = useState("");
  const [columns, setColumns] = useStored<ColumnKey[]>("orbiter.fleet.columns", DEFAULT_COLUMNS);
  const [folded, setFolded] = useStored<string[]>("orbiter.fleet.folded", []);
  const [picked, setPicked] = useState<ReadonlySet<string>>(new Set());
  const [groupsOpen, setGroupsOpen] = useState(false);
  const [voucherOpen, setVoucherOpen] = useState(false);
  const inGame = accounts.filter((a) => a.status === "online" || a.status === "running").length;
  const [view, setView] = useStored<"accounts" | "ingame">("orbiter.fleet.view", "accounts");
  const [drag, setDrag] = useState<Drag | null>(null);

  const chip = FLEET_FILTERS.find((f) => f.key === status);
  const typed = words(query);
  const groupName = (a: AccountView) => groups.find((g) => g.id === a.group)?.name ?? "";
  const shown = accounts.filter(
    (a) =>
      (!chip || chip.test(a)) &&
      matches(
        [a.name, serverOf(a), a.profile, a.game?.mapName ?? "", groupName(a)].join(" "),
        typed,
      ),
  );
  const sections = groups.length > 0 ? grouped(shown, groups) : [{ group: null, accounts: shown }];
  const selected = accounts.filter((a) => picked.has(a.id));
  const cols = COLUMNS.filter((c) => columns.includes(c.key));

  function pick(list: string[], on: boolean) {
    const next = new Set(picked);
    for (const id of list) {
      if (on) next.add(id);
      else next.delete(id);
    }
    setPicked(next);
  }

  function filterBy(key: (typeof FLEET_FILTERS)[number]["key"] | undefined) {
    void navigate({ to: "/", search: key && key !== status ? { status: key } : {} });
  }

  /** Drops the dragged account before or after `target`, into its group. */
  function drop(target: AccountView, below: boolean) {
    const moved = accounts.find((a) => a.id === drag?.id);
    setDrag(null);
    if (!moved || moved.id === target.id) return;
    const now = accounts.map((a) => a.id);
    const before = below ? (now[now.indexOf(target.id) + 1] ?? null) : target.id;
    const order = moveBefore(now, moved.id, before);
    void attempt("Couldn't move it", async () => {
      if (groups.length > 0 && moved.group !== target.group) {
        await call({ type: "SetAccountGroup", ids: [moved.id], group: target.group ?? null });
      }
      await call({ type: "ReorderAccounts", ids: order });
    });
  }

  /** Drops the dragged account into `group`. */
  function dropInto(group: AccountGroup | null) {
    const moved = accounts.find((a) => a.id === drag?.id);
    setDrag(null);
    if (!moved || moved.group === group?.id) return;
    void attempt("Couldn't move it", () =>
      call({ type: "SetAccountGroup", ids: [moved.id], group: group?.id ?? null }),
    );
  }

  const uri = sum(accounts, (a) => a.stats?.uridiumPerHour);
  const honor = sum(accounts, (a) => a.stats?.honorPerHour);
  const chips = (
    <>
      <Chip on={!chip} onClick={() => filterBy(undefined)}>
        <b className="font-medium tabular-nums">{accounts.length}</b> all
      </Chip>
      {FLEET_FILTERS.map((f) => {
        const count = accounts.filter(f.test).length;
        return (
          <Chip
            key={f.key}
            on={chip?.key === f.key}
            bad={f.key === "attention" && count > 0}
            onClick={() => filterBy(f.key)}
          >
            {f.key !== "attention" && <StatusDot status={DOT[f.key]} />}
            <b className="font-medium tabular-nums">{count}</b> {f.label}
          </Chip>
        );
      })}
    </>
  );

  return (
    <>
      <header className="flex h-12 shrink-0 items-center gap-2 border-b border-line pr-3.5 pl-5">
        <h1 className="mr-1.5 text-sm font-semibold">Fleet</h1>
        <div className="flex min-w-0 items-center gap-1.5 max-lg:hidden">{chips}</div>
        <span className="flex-1" />
        <span className="text-xs whitespace-nowrap text-muted tabular-nums max-sm:hidden">
          Uri/h <b className="font-medium text-uridium">{num(uri)}</b> · Hon/h{" "}
          <b className="font-medium text-fg">{num(honor)}</b>
        </span>
        <Button
          className="ml-1.5"
          title="Connect all"
          disabled={!accounts.some((a) => a.status === "offline")}
          onClick={() => connectAll(accounts)}
        >
          <PlugIcon aria-hidden="true" />
          <span className="max-sm:sr-only">Connect all</span>
        </Button>
        <Button
          variant="primary"
          title="Add account"
          onClick={() => void accountsWindow.open({ payload: NEW })}
        >
          <PlusIcon aria-hidden="true" />
          <span className="max-sm:sr-only">Add account</span>
        </Button>
      </header>

      <div className="relative flex min-h-0 flex-1 flex-col">
        <div className="min-h-0 flex-1 overflow-y-auto">
          {accounts.length === 0 ? (
            <div className="mx-auto mt-24 max-w-sm px-4 text-center">
              <p className="font-medium">No accounts yet</p>
              <Button
                variant="primary"
                className="mt-4"
                onClick={() => void accountsWindow.open({ payload: NEW })}
              >
                <PlusIcon aria-hidden="true" />
                Add account
              </Button>
            </div>
          ) : (
            <>
              <div className="flex flex-wrap items-center gap-1.5 px-4 pt-2.5 lg:hidden">
                {chips}
              </div>
              {/* On a phone the search takes a line of its own, under the view and menus. */}
              <div className="flex flex-wrap items-center gap-1.5 px-4 pt-2.5 pb-2 sm:pl-5">
                <SegmentedControl
                  aria-label="View"
                  value={view}
                  onValueChange={(v) => setView(v === "ingame" ? "ingame" : "accounts")}
                  className="relative isolate inline-grid shrink-0 grid-cols-2 rounded-md border border-line bg-bg p-0.5"
                >
                  <SegmentedControlIndicator className="absolute top-(--segmented-control-indicator-top) left-(--segmented-control-indicator-left) -z-10 h-(--segmented-control-indicator-height) w-(--segmented-control-indicator-width) rounded-[5px] bg-active transition-[left,width] duration-150 not-data-visible:hidden data-[activation-direction=none]:transition-none" />
                  <SegmentedControlItem value="accounts" className={segment}>
                    Accounts
                  </SegmentedControlItem>
                  <SegmentedControlItem value="ingame" className={segment}>
                    In-game groups
                  </SegmentedControlItem>
                </SegmentedControl>
                {view === "accounts" && (
                  <>
                    <SearchField
                      label="Filter accounts"
                      value={query}
                      onValueChange={setQuery}
                      className="min-w-0 max-sm:order-last max-sm:basis-full sm:w-50"
                    />
                    <span className="flex-1" />
                    <ColumnsMenu columns={columns} setColumns={setColumns} />
                    <Button variant="ghost" onClick={() => setGroupsOpen(true)}>
                      Groups…
                    </Button>
                    <Button
                      variant="ghost"
                      disabled={inGame === 0}
                      onClick={() => setVoucherOpen(true)}
                    >
                      Redeem voucher…
                    </Button>
                  </>
                )}
              </div>

              {view === "ingame" ? (
                <IngameGroups accounts={accounts} />
              ) : (
                <table className="w-full border-separate border-spacing-0">
                  <thead>
                    <tr className="text-left text-xs text-muted">
                      <th className={`${th} w-9 pr-0 pl-4 sm:pl-5`}>
                        <SelectBox
                          label="Select all"
                          checked={tri(shown, picked)}
                          onChange={(on) => pick(ids(shown), on)}
                        />
                      </th>
                      <th className={`${th} w-4 px-0 max-sm:hidden`}>
                        <span className="sr-only">Order</span>
                      </th>
                      <th className={th}>Name</th>
                      <th className={`${th} max-sm:w-full`}>Status</th>
                      {cols.map((c) => (
                        <th
                          key={c.key}
                          className={`${th} ${c.right ? "text-right" : ""} ${c.hide ?? ""}`}
                        >
                          {c.label}
                        </th>
                      ))}
                      <th className={`${th} w-[5.75rem] pr-3.5`}>
                        <span className="sr-only">Actions</span>
                      </th>
                    </tr>
                  </thead>
                  {sections.map(({ group, accounts: members }) => {
                    const key = group?.id ?? "none";
                    const closed = folded.includes(key) && groups.length > 0;
                    return (
                      <tbody key={key}>
                        {groups.length > 0 && (
                          <tr
                            className="bg-panel/60"
                            onDragOver={(e) => {
                              if (drag) e.preventDefault();
                            }}
                            onDrop={(e) => {
                              e.preventDefault();
                              dropInto(group);
                            }}
                          >
                            <td className={`${td} h-8.5 pr-0 pl-4 sm:pl-5`}>
                              <SelectBox
                                label={`Select ${group?.name ?? "Ungrouped"}`}
                                checked={tri(members, picked)}
                                onChange={(on) => pick(ids(members), on)}
                              />
                            </td>
                            <td className={`${td} h-8.5 px-0 max-sm:hidden`} />
                            <td colSpan={3 + cols.length} className={`${td} h-8.5`}>
                              <button
                                type="button"
                                aria-expanded={!closed}
                                onClick={() => setFolded(toggle(folded, key))}
                                className="flex items-center gap-2 text-xs"
                              >
                                <ChevronDownIcon
                                  aria-hidden="true"
                                  className={`size-3.5 text-muted transition-transform ${closed ? "-rotate-90" : ""}`}
                                />
                                <Swatch colour={group?.colour} />
                                <span className={`font-semibold ${group ? "" : "text-muted"}`}>
                                  {group?.name ?? "Ungrouped"}
                                </span>
                                <span className="text-muted">{summary(members)}</span>
                              </button>
                            </td>
                          </tr>
                        )}
                        {!closed &&
                          members.map((a) => (
                            <Row
                              key={a.id}
                              account={a}
                              cols={cols}
                              picked={picked.has(a.id)}
                              onPick={(on) => pick([a.id], on)}
                              onOpen={() =>
                                void navigate({ to: "/accounts/$id", params: { id: a.id } })
                              }
                              drag={drag}
                              setDrag={setDrag}
                              onDrop={(below) => drop(a, below)}
                            />
                          ))}
                      </tbody>
                    );
                  })}
                  {shown.length === 0 && (
                    <tbody>
                      <tr>
                        <td colSpan={5 + cols.length} className="py-10 text-center text-muted">
                          No accounts match
                        </td>
                      </tr>
                    </tbody>
                  )}
                </table>
              )}
              {selected.length > 0 && <div aria-hidden="true" className="h-16" />}
            </>
          )}
        </div>
        {selected.length > 0 && view === "accounts" && (
          <div className="pointer-events-none absolute inset-x-2 bottom-3.5 flex justify-center">
            <BulkBar selected={selected} onClear={() => setPicked(new Set())} />
          </div>
        )}
      </div>
      <AccountGroupsDialog open={groupsOpen} setOpen={setGroupsOpen} />
      <RedeemVoucherDialog open={voucherOpen} setOpen={setVoucherOpen} inGame={inGame} />
      <ConfirmBulkDialog />
    </>
  );
}

type Drag = { id: string; over?: { id: string; below: boolean } };

function Row({
  account: a,
  cols,
  picked,
  onPick,
  onOpen,
  drag,
  setDrag,
  onDrop,
}: {
  account: AccountView;
  cols: Column[];
  picked: boolean;
  onPick: (on: boolean) => void;
  onOpen: () => void;
  drag: Drag | null;
  setDrag: (drag: Drag | null) => void;
  onDrop: (below: boolean) => void;
}) {
  const [grabbed, setGrabbed] = useState(false);
  const over = drag?.over?.id === a.id ? drag.over : undefined;
  const line = over
    ? over.below
      ? "shadow-[inset_0_-2px] shadow-accent"
      : "shadow-[inset_0_2px] shadow-accent"
    : "";
  const cell = `${td} ${picked ? "bg-accent/8" : ""} ${line}`;
  return (
    <tr
      draggable={grabbed}
      onDragStart={(e) => {
        e.dataTransfer.effectAllowed = "move";
        setDrag({ id: a.id });
      }}
      onDragEnd={() => {
        setGrabbed(false);
        setDrag(null);
      }}
      onDragOver={(e) => {
        if (!drag) return;
        e.preventDefault();
        const b = lowerHalf(e);
        if (drag.over?.id !== a.id || drag.over.below !== b) {
          setDrag({ ...drag, over: { id: a.id, below: b } });
        }
      }}
      onDrop={(e) => {
        e.preventDefault();
        onDrop(lowerHalf(e));
      }}
      onClick={(e) => {
        const target = e.target as HTMLElement;
        if (!target.closest("button, a, input, [role=menu], [role=checkbox]")) onOpen();
      }}
      className={`group/row cursor-default ${drag?.id === a.id ? "opacity-40" : ""}`}
    >
      <td className={`${cell} pr-0 pl-4 sm:pl-5`}>
        <SelectBox label={`Select ${a.name}`} checked={picked} onChange={onPick} />
      </td>
      <td className={`${cell} px-0 max-sm:hidden`}>
        <span
          aria-hidden="true"
          onPointerDown={() => setGrabbed(true)}
          onPointerUp={() => setGrabbed(false)}
          className="flex cursor-grab text-muted/60 opacity-0 group-hover/row:opacity-100"
        >
          <GripVerticalIcon className="size-3.5" />
        </span>
      </td>
      <td className={`${cell} max-w-40 max-sm:max-w-28`}>
        <span className="flex min-w-0 items-baseline gap-2">
          <span className="truncate font-medium">{a.name}</span>
          <span className="shrink-0 text-[11px] text-muted/70">{serverOf(a)}</span>
        </span>
      </td>
      <td className={`${cell} max-w-64 max-sm:max-w-0`}>
        <span className="flex min-w-0 items-center gap-1.5" title={a.problem ?? undefined}>
          {a.problem ? (
            <>
              <span aria-hidden="true" className="size-2 shrink-0 rounded-full bg-danger" />
              <span className="truncate text-danger">{a.problem}</span>
            </>
          ) : (
            <>
              <StatusDot status={a.status} />
              <span className="truncate">{a.scheduler ?? statusText(a)}</span>
            </>
          )}
        </span>
      </td>
      {cols.map((c) => (
        <td
          key={c.key}
          className={`${cell} whitespace-nowrap tabular-nums ${c.right ? "text-right" : ""} ${c.hide ?? ""}`}
        >
          {c.cell(a) ?? <span className="text-muted/50">–</span>}
        </td>
      ))}
      <td className={`${cell} pr-3.5 text-right`}>
        <span className="inline-flex justify-end gap-0.5">
          <IconButton
            label={a.running ? "Stop" : "Start"}
            tone={a.running ? undefined : "text-ok"}
            onClick={() => toggleBot(a)}
          >
            {a.running ? <PauseIcon aria-hidden="true" /> : <PlayIcon aria-hidden="true" />}
          </IconButton>
          <IconButton label={connectionLabel(a.status)} onClick={() => toggleConnection(a)}>
            <PowerIcon aria-hidden="true" />
          </IconButton>
          <RowMenu account={a} />
        </span>
      </td>
    </tr>
  );
}

function IconButton({
  label,
  tone,
  onClick,
  children,
}: {
  label: string;
  tone?: string;
  onClick: () => unknown;
  children: ReactNode;
}) {
  return (
    <Button
      variant="ghost"
      aria-label={label}
      title={label}
      onClick={onClick}
      size="icon-sm"
      className={tone ?? ""}
    >
      {children}
    </Button>
  );
}

/** A row's ⋯ menu. */
function RowMenu({ account: a }: { account: AccountView }) {
  const navigate = useNavigate();
  const groups = useClient((s) => s.groups);
  const nanaView = useClient((s) => s.nana);
  // NaNaClient opens on the server's computer: only the desktop app's.
  const nana = nanaView.available;
  const offline = a.status === "offline";
  return (
    <Menu>
      <MenuTrigger aria-label="More" className={buttonClass("ghost", "icon-sm")}>
        <EllipsisIcon aria-hidden="true" />
      </MenuTrigger>
      <MenuContent align="end" className={`${popup} max-h-(--available-height) overflow-y-auto`}>
        <MenuGroup>
          <MenuGroupLabel className={`px-2 py-1 ${sectionLabel}`}>{a.name}</MenuGroupLabel>
          <MenuItem
            className={popupItem}
            onSelect={() => void accountsWindow.open({ payload: a.id })}
          >
            Account settings
          </MenuItem>
          {nana && (
            <MenuItem className={popupItem} disabled={offline} onSelect={() => toggleWatch(a)}>
              {a.watching ? "Hide the game" : "Show the game"}
            </MenuItem>
          )}
          <MenuItem
            className={popupItem}
            onSelect={() => void navigate({ to: "/accounts/$id", params: { id: a.id } })}
          >
            Open on the Main tab
          </MenuItem>
        </MenuGroup>
        <MenuSeparator className="my-1 h-px bg-line" />
        <GroupSub accounts={[a]} groups={groups} />
        <MenuItem className={popupItem} disabled={offline} onSelect={() => logOut([a])}>
          Log out safely
        </MenuItem>
        <MenuItem
          className={`${popupItem} text-danger`}
          disabled={offline}
          onSelect={() => disconnect([a])}
        >
          Disconnect
        </MenuItem>
      </MenuContent>
    </Menu>
  );
}

function ColumnsMenu({
  columns,
  setColumns,
}: {
  columns: ColumnKey[];
  setColumns: (columns: ColumnKey[]) => void;
}) {
  return (
    <Menu>
      <MenuTrigger className={buttonClass("ghost")} title="Columns">
        <Columns3Icon aria-hidden="true" className="sm:hidden" />
        <span className="max-sm:sr-only">Columns</span>
        <ChevronDownIcon aria-hidden="true" className="text-muted max-sm:hidden" />
      </MenuTrigger>
      <MenuContent align="end" className={`${popup} max-h-(--available-height) overflow-y-auto`}>
        {COLUMNS.map((c) => (
          <MenuCheckboxItem
            key={c.key}
            value={c.key}
            checked={columns.includes(c.key)}
            onCheckedChange={(on) =>
              setColumns(
                COLUMNS.map((k) => k.key).filter((k) => (k === c.key ? on : columns.includes(k))),
              )
            }
            className={popupItem}
          >
            <MenuItemIndicator
              keepMounted
              className="grid size-3.5 place-items-center data-unchecked:invisible"
            >
              <CheckIcon aria-hidden="true" />
            </MenuItemIndicator>
            {c.label}
          </MenuCheckboxItem>
        ))}
      </MenuContent>
    </Menu>
  );
}

function Chip({
  on,
  bad,
  onClick,
  children,
}: {
  on: boolean;
  bad?: boolean;
  onClick: () => void;
  children: ReactNode;
}) {
  const tone = on
    ? "border-accent/50 bg-accent/15 text-fg"
    : bad
      ? "border-danger/30 bg-danger/10 text-danger hover:bg-danger/15"
      : "border-line bg-surface text-muted hover:text-fg";
  return (
    <button
      type="button"
      aria-pressed={on}
      onClick={onClick}
      className={`inline-flex h-5.5 shrink-0 items-center gap-1.5 rounded-full border px-2 text-[11.5px] whitespace-nowrap transition-colors ${tone}`}
    >
      {children}
    </button>
  );
}

/** The dot each chip shows. */
const DOT = {
  running: "running",
  paused: "online",
  offline: "offline",
  attention: "offline",
} as const;

type Column = {
  key: ColumnKey;
  label: string;
  right?: boolean;
  /** Below which width it's left out, so a phone shows name, status and actions. */
  hide?: string;
  cell: (a: AccountView) => ReactNode;
};

type ColumnKey =
  | "map"
  | "module"
  | "profile"
  | "hp"
  | "cargo"
  | "uri"
  | "honor"
  | "deaths"
  | "uptime"
  | "server"
  | "proxy"
  | "autoLogin"
  | "autoStart";

const DEFAULT_COLUMNS: ColumnKey[] = ["map", "module", "profile", "hp", "uri", "uptime"];

const live = (a: AccountView) => a.status !== "offline";

const rate = (n: number | undefined) => (n ? num(n) : null);

/** The table's columns. */
const COLUMNS: Column[] = [
  { key: "map", label: "Map", hide: "max-sm:hidden", cell: (a) => a.game?.mapName },
  { key: "module", label: "Module", hide: "max-md:hidden", cell: (a) => MODULES[a.module] },
  {
    key: "profile",
    label: "Profile",
    hide: "max-lg:hidden",
    cell: (a) => <span className="text-muted">{a.profile}</span>,
  },
  {
    key: "hp",
    label: "HP",
    hide: "max-md:hidden",
    cell: (a) => a.game && <Hp now={a.game.hitpoints} max={a.game.hitpointsMax} />,
  },
  {
    key: "cargo",
    label: "Cargo",
    right: true,
    hide: "max-lg:hidden",
    cell: (a) => a.game && `${a.game.cargo} / ${a.game.cargoMax}`,
  },
  {
    key: "uri",
    label: "Uri/h",
    right: true,
    hide: "max-sm:hidden",
    cell: (a) =>
      live(a) && rate(a.stats?.uridiumPerHour) ? (
        <span className="text-uridium">{rate(a.stats?.uridiumPerHour)}</span>
      ) : null,
  },
  {
    key: "honor",
    label: "Hon/h",
    right: true,
    hide: "max-lg:hidden",
    cell: (a) => (live(a) ? rate(a.stats?.honorPerHour) : null),
  },
  {
    key: "deaths",
    label: "Deaths",
    right: true,
    hide: "max-lg:hidden",
    cell: (a) => a.stats?.deaths,
  },
  {
    key: "uptime",
    label: "Uptime",
    right: true,
    hide: "max-lg:hidden",
    cell: (a) =>
      live(a) && a.stats ? <span className="text-muted">{uptime(a.stats.runtime)}</span> : null,
  },
  { key: "server", label: "Server", hide: "max-lg:hidden", cell: (a) => serverOf(a) || null },
  {
    key: "proxy",
    label: "Proxy",
    hide: "max-lg:hidden",
    cell: (a) =>
      a.proxy && (
        <span className={a.proxy.enabled ? "" : "text-muted/50 line-through"}>
          {a.proxy.host}:{a.proxy.port}
        </span>
      ),
  },
  {
    key: "autoLogin",
    label: "Auto login",
    hide: "max-lg:hidden",
    cell: (a) => (a.options.connectOnLaunch ? "yes" : "no"),
  },
  {
    key: "autoStart",
    label: "Auto start",
    hide: "max-lg:hidden",
    cell: (a) => (a.options.startOnConnect ? "yes" : "no"),
  },
];

function Hp({ now, max }: { now: number; max: number }) {
  const share = max > 0 ? Math.round((now / max) * 100) : 0;
  const tone = share > 50 ? "bg-ok" : share > 25 ? "bg-warn" : "bg-danger";
  return (
    <Meter value={share} aria-label="HP" className="flex w-19 items-center gap-1.5">
      <MeterTrack className="block h-1 w-11 shrink-0 overflow-hidden rounded-full bg-line">
        <MeterIndicator className={`block h-full rounded-full ${tone}`} />
      </MeterTrack>
      <span className="text-muted">{share}%</span>
    </Meter>
  );
}

/** A group's line: `3 · 2 running · 1 attention`, or `3 · all offline`. */
function summary(accounts: AccountView[]) {
  const n = accounts.length;
  const running = accounts.filter((a) => a.status === "running").length;
  const attention = accounts.filter((a) => a.problem !== undefined).length;
  if (n > 0 && accounts.every((a) => a.status === "offline" && !a.problem)) {
    return `${n} · all offline`;
  }
  const parts = [`${n}`];
  if (running > 0) parts.push(`${running} running`);
  if (attention > 0) parts.push(`${attention} attention`);
  return parts.join(" · ");
}

function tri(accounts: AccountView[], picked: ReadonlySet<string>): boolean | "mixed" {
  const n = accounts.filter((a) => picked.has(a.id)).length;
  return n === 0 ? false : n === accounts.length ? true : "mixed";
}

function sum(accounts: AccountView[], of: (a: AccountView) => number | undefined) {
  return accounts.reduce((total, a) => total + (live(a) ? (of(a) ?? 0) : 0), 0);
}

const segment =
  "h-6 rounded-[5px] px-2.5 text-xs text-muted outline-none hover:text-fg data-checked:text-fg";
const th = "h-8 border-b border-line px-2.5 font-medium whitespace-nowrap";
const td = "h-10 border-b border-line px-2.5 group-hover/row:bg-hover";

/** How an account signs in: its username, or "Session id". */
export function signIn(account: AccountView) {
  return account.login.type === "Password" ? account.login.username : "Session id";
}
