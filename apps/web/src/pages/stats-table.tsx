// The In-Game stats table and its ★ Favorites tab: a row per stat with its type badge, Init,
// Gained, Used, Session, Per hour and Total; a search, a type filter and a Columns menu (kept per
// browser). ★ on a row stars it in the profile (DISPLAY.FAVOURITE_STAT_ITEMS); the Favorites tab
// shows those, dragged into order. Narrow (the inspector), numbers are compact, in full on hover.

import {
  Menu,
  MenuCheckboxItem,
  MenuContent,
  MenuItemIndicator,
  MenuTrigger,
} from "@ui-sdk/react/menu";
import { CheckIcon, Columns3Icon, StarIcon } from "lucide-react";
import { useState } from "react";
import { call, useClient } from "../client";
import type { AccountView } from "../generated/AccountView";
import type { StatsView } from "../generated/StatsView";
import { GameIcon } from "../ui/game-icon";
import { inputBase, popup, popupItem } from "../ui/styles";
import { useStored } from "../ui/stored";
import {
  cell,
  type Column,
  COLUMNS,
  favouriteRows,
  filterRows,
  HIDDEN,
  inGameRows,
  type StatRow,
} from "./stats-rows";
import { attempt } from "../ui/attempt";
import { SearchField } from "../ui/search-field";
import { compact, num } from "../ui/format";
import { moveBefore, withItem } from "../ui/list";
import { Picker } from "../ui/select";

const HIDDEN_KEY = "orbiter.stats.hidden";

/** The hidden columns, for this browser. */
function useHidden(): [Column[], (c: Column, hide: boolean) => void] {
  const [hidden, setHidden] = useStored<Column[]>(HIDDEN_KEY, HIDDEN);
  const set = (c: Column, hide: boolean) =>
    setHidden(hide ? [...hidden.filter((h) => h !== c), c] : hidden.filter((h) => h !== c));
  return [hidden, set];
}

/** The account's profile's favourites, and a way to change them. */
function useFavourites(account: AccountView): [string[], (next: string[]) => void] {
  const profiles = useClient((s) => s.profiles);
  const profile = profiles.find((p) => p.name === account.profile)?.profile;
  const favourites = profile?.favouriteStatItems ?? [];
  const set = (next: string[]) => {
    if (!profile) return;
    void attempt("Couldn't save the favorites", () =>
      call({
        type: "PatchProfile",
        name: account.profile,
        set: [{ path: ["favouriteStatItems"], value: next }],
      }),
    );
  };
  return [favourites, set];
}

/** A type's badge. */
function Badge({ kind }: { kind: string }) {
  return (
    <span className="rounded bg-hover px-1 py-px text-[10px] whitespace-nowrap text-muted">
      {kind}
    </span>
  );
}

function ColumnsMenu({
  hidden,
  setHidden,
}: {
  hidden: Column[];
  setHidden: (c: Column, hide: boolean) => void;
}) {
  return (
    <Menu>
      <MenuTrigger
        aria-label="Columns"
        title="Columns"
        className="grid size-7 shrink-0 place-items-center rounded-md text-muted hover:bg-hover hover:text-fg"
      >
        <Columns3Icon aria-hidden="true" className="size-3.5" />
      </MenuTrigger>
      <MenuContent align="end" className={popup}>
        {COLUMNS.map((c) => (
          <MenuCheckboxItem
            key={c}
            value={c}
            checked={!hidden.includes(c)}
            onCheckedChange={(on) => setHidden(c, !on)}
            className={popupItem}
          >
            <MenuItemIndicator
              keepMounted
              className="grid size-3.5 place-items-center data-unchecked:invisible"
            >
              <CheckIcon aria-hidden="true" />
            </MenuItemIndicator>
            {c}
          </MenuCheckboxItem>
        ))}
      </MenuContent>
    </Menu>
  );
}

/** The rows as a table: ★, Name, then the columns shown; the favourites' rows drag. */
function Table({
  rows,
  hidden,
  favourites,
  setFavourites,
  drag = false,
}: {
  rows: StatRow[];
  hidden: Column[];
  favourites: string[];
  setFavourites: (next: string[]) => void;
  drag?: boolean;
}) {
  const [dragged, setDragged] = useState<string | null>(null);
  const shown = COLUMNS.filter((c) => !hidden.includes(c));
  const right = "py-1 pl-2 text-right tabular-nums whitespace-nowrap";
  return (
    <div className="@container">
      <table className="w-full text-xs">
        <thead className="text-[11px] text-muted">
          <tr className="border-b border-line">
            <th className="w-full py-1 text-left font-medium">Name</th>
            {shown.map((c) => (
              <th key={c} className={`${right} font-medium ${c === "Type" ? "text-left" : ""}`}>
                {c}
              </th>
            ))}
            <th className="w-5 py-1 pl-2 font-medium" aria-label="Favorite" />
          </tr>
        </thead>
        <tbody>
          {rows.map((r) => {
            const starred = favourites.includes(r.key);
            return (
              <tr
                key={r.key}
                draggable={drag}
                onDragStart={() => setDragged(r.key)}
                onDragEnd={() => setDragged(null)}
                onDragOver={(e) => drag && dragged && e.preventDefault()}
                onDrop={() => {
                  if (dragged) setFavourites(moveBefore(favourites, dragged, r.key));
                  setDragged(null);
                }}
                className={`group border-b border-line/60 ${drag ? "cursor-grab" : ""} ${dragged === r.key ? "opacity-50" : ""}`}
              >
                <td className="max-w-0 py-1" title={r.name}>
                  <span className="flex min-w-0 items-center gap-1.5">
                    {r.icon && <GameIcon icon={r.icon} px={18} />}
                    <span className="truncate">{r.name}</span>
                  </span>
                </td>
                {shown.map((c) =>
                  c === "Type" ? (
                    <td key={c} className="py-1 pl-2">
                      <Badge kind={r.kind} />
                    </td>
                  ) : (
                    <Num
                      key={c}
                      full={cell(r, c, (n) => num(n))}
                      short={cell(r, c, (n) => compact(n))}
                    />
                  ),
                )}
                <td className="py-1 pl-2">
                  <button
                    type="button"
                    aria-label={starred ? `Unstar ${r.name}` : `Star ${r.name}`}
                    aria-pressed={starred}
                    onClick={() => setFavourites(withItem(favourites, r.key, !starred))}
                    className={`grid place-items-center text-muted hover:text-fg focus-visible:opacity-100 group-hover:opacity-100 pointer-coarse:opacity-100 ${starred ? "" : "opacity-0"}`}
                  >
                    <StarIcon
                      aria-hidden="true"
                      className={`size-3 ${starred ? "fill-current text-fg" : ""}`}
                    />
                  </button>
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}

/** A number's cell: compact while the table is narrow, in full on hover or with room. */
function Num({ full, short }: { full: string; short: string }) {
  return (
    <td
      className="py-1 pl-2 text-right whitespace-nowrap tabular-nums"
      title={full === short ? undefined : full}
    >
      <span className="@md:hidden">{short}</span>
      <span className="hidden @md:inline">{full}</span>
    </td>
  );
}

/** The In-Game tab. */
export function InGame({ account, stats }: { account: AccountView; stats: StatsView }) {
  const [text, setText] = useState("");
  const [kind, setKind] = useState<string | null>(null);
  const [hidden, setHidden] = useHidden();
  const [favourites, setFavourites] = useFavourites(account);
  const rows = inGameRows(stats);
  const kinds = [...new Set(rows.map((r) => r.kind))];
  return (
    <div className="flex flex-col gap-2">
      <div className="flex items-center gap-1.5">
        <SearchField
          small
          label="Filter rows"
          value={text}
          onValueChange={setText}
          className="min-w-0 flex-1"
        />
        <Picker
          className={`${inputBase} h-7 w-28`}
          label="Type"
          value={kind}
          options={kinds}
          name={(k) => k}
          none="All types"
          onChange={setKind}
        />
        <ColumnsMenu hidden={hidden} setHidden={setHidden} />
      </div>
      <Table
        rows={filterRows(rows, text, kind)}
        hidden={hidden}
        favourites={favourites}
        setFavourites={setFavourites}
      />
    </div>
  );
}

/** The ★ Favorites tab: the starred rows, dragged into order. */
export function Favourites({ account, stats }: { account: AccountView; stats: StatsView }) {
  const [hidden, setHidden] = useHidden();
  const [favourites, setFavourites] = useFavourites(account);
  const rows = favouriteRows(inGameRows(stats), favourites);
  if (rows.length === 0) {
    return <p className="text-xs text-muted">No favourites yet: tick ★ on a row of In-Game.</p>;
  }
  return (
    <div className="flex flex-col gap-2">
      <div className="flex justify-end">
        <ColumnsMenu hidden={hidden} setHidden={setHidden} />
      </div>
      <Table
        rows={rows}
        hidden={hidden}
        favourites={favourites}
        setFavourites={setFavourites}
        drag
      />
    </div>
  );
}
