// The Events window: every event the game runs, those on now first (a badge: time left, running, or
// what waits to be claimed), each with what the game last said of it: its key numbers in a line,
// cards for what fills (missions, days, pass levels), tables for the rest, and the buttons that ask
// it for more. One account's at a time: open it with `eventsWindow.open({ payload })`, the payload
// the account's id.

import {
  createDialogController,
  Dialog,
  DialogBackdrop,
  DialogContent,
} from "@ui-sdk/react/dialog";
import { Button as BaseButton } from "@ui-sdk/react/button";
import { Tabs, TabsList, TabsPanel, TabsTab } from "@ui-sdk/react/tabs";
import { StarIcon } from "lucide-react";
import { useRef, useState } from "react";
import { call, useClient } from "../client";
import type { EventPage } from "../generated/EventPage";
import type { PanelState } from "../generated/PanelState";
import type { EventTable } from "../generated/EventTable";
import { SideList, type SideItem } from "../settings/side-list";
import { Button } from "../ui/button";
import { Checkbox } from "../ui/checkbox";
import { GameIcon } from "../ui/game-icon";
import { Banner, Cards, CountBadge, Summary } from "../ui/game-page";
import { backdrop, inputBase, sectionLabel, windowFrame } from "../ui/styles";
import { toggle } from "../ui/list";
import { useStored } from "../ui/stored";
import { matches, words } from "../ui/words";
import { attempt } from "../ui/attempt";
import { DialogHeader } from "../ui/dialog";
import { SearchField } from "../ui/search-field";
import { useCall } from "../ui/call";
import { Picker } from "../ui/select";

export const eventsWindow = createDialogController<string>();

/** Rendered once, in the shell. */
export function EventsWindow() {
  return (
    <Dialog controller={eventsWindow}>
      <DialogBackdrop className={backdrop} />
      <DialogContent<string>
        className={`${windowFrame} h-[min(48rem,calc(100dvh-2rem))] w-[min(80rem,calc(100vw-2rem))] max-sm:h-[calc(100dvh-1rem)] max-sm:w-[calc(100vw-1rem)] bg-surface`}
      >
        {(state) => <Body key={state.payload} accountId={state.payload} />}
      </DialogContent>
    </Dialog>
  );
}

/** Favourites are this browser's. */
const FAVOURITES = "orbiter.events.favourites";

function Body({ accountId }: { accountId: string | undefined }) {
  const { accounts } = useClient();
  const inGame = accounts.filter((a) => a.game);
  const [chosen, setChosen] = useState(accountId);
  const account = accounts.find((a) => a.id === chosen) ?? inGame[0];
  const [picked, setPicked] = useState<string | undefined>(undefined);
  const [query, setQuery] = useState("");
  const [onlyAvailable, setOnlyAvailable] = useState(false);
  const [favourites, setFavourites] = useStored<string[]>(FAVOURITES, []);
  const search = useRef<HTMLInputElement>(null);

  // What the game said, read again each second while the window's open.
  const id = account?.id;
  const pages: EventPage[] =
    useCall(
      () => (id ? call({ type: "EventPages", id }).then((r) => r.pages) : undefined),
      [id],
      1000,
    ).data ?? [];

  function star(page: string) {
    setFavourites(toggle(favourites, page));
  }

  // Every word typed is in the page's title or one of its labels.
  const typed = words(query);
  const found = (p: EventPage) =>
    matches(
      [
        p.title,
        ...p.stats.flatMap((s) => s.cells.map(([label]) => label)),
        ...p.tables.flatMap((t) => [t.title, ...t.columns]),
      ].join(" "),
      typed,
    );
  const available = pages.filter((p) => p.available).length;
  const shown = pages.filter((p) => found(p) && (!onlyAvailable || p.available));
  const group = (p: EventPage) =>
    favourites.includes(p.id) ? "Favourites" : p.available ? "Available now" : "Other";
  const order = ["Favourites", "Available now", "Other"];
  const sorted = shown.toSorted((a, b) => order.indexOf(group(a)) - order.indexOf(group(b)));
  const items: SideItem[] = sorted.map((p) => ({
    id: p.id,
    label: p.title,
    group: group(p),
    end: (
      <>
        {p.badge && <CountBadge badge={p.badge} />}
        <BaseButton
          aria-label={favourites.includes(p.id) ? `Unstar ${p.title}` : `Star ${p.title}`}
          onClick={() => star(p.id)}
          className={`rounded p-0.5 ${favourites.includes(p.id) ? "text-warn" : "text-muted/40 hover:text-muted"}`}
        >
          <StarIcon
            aria-hidden="true"
            className="size-3"
            fill={favourites.includes(p.id) ? "currentColor" : "none"}
          />
        </BaseButton>
      </>
    ),
  }));
  const page = sorted.find((p) => p.id === picked) ?? sorted[0];

  return (
    <div
      className="flex min-h-0 flex-1 flex-col"
      onKeyDown={(e) => {
        if (e.key === "k" && (e.metaKey || e.ctrlKey)) {
          e.preventDefault();
          search.current?.focus();
        }
      }}
    >
      <DialogHeader
        actions={
          inGame.length > 0 && (
            <>
              <span className="text-xs text-muted max-sm:hidden">Account</span>
              <Picker
                label="Account"
                className={`${inputBase} h-7 w-40 sm:w-44`}
                value={account?.id ?? null}
                options={inGame.map((a) => a.id)}
                name={(a) => accounts.find((x) => x.id === a)?.name ?? a}
                onChange={(a) => a && setChosen(a)}
              />
            </>
          )
        }
      >
        Events
      </DialogHeader>

      <div className="flex shrink-0 items-center gap-3 border-b border-line px-4 py-2 max-sm:flex-wrap max-sm:gap-y-2 max-sm:px-3">
        <SearchField
          ref={search}
          label="Find an event"
          value={query}
          onValueChange={setQuery}
          className="flex-1 max-sm:basis-full"
        />
        <Checkbox checked={onlyAvailable} onChange={setOnlyAvailable}>
          Available now
        </Checkbox>
        <span className="text-xs text-muted tabular-nums">{available} on</span>
      </div>

      <div className="min-h-0 flex-1 p-3 sm:p-4">
        {!account ? (
          <p className="text-muted">No account in the game.</p>
        ) : !account.game ? (
          <Banner>Offline. Connect {account.name} to read its events.</Banner>
        ) : !page ? (
          <p className="text-muted">{pages.length ? "Nothing found." : "Loading…"}</p>
        ) : (
          <SideList label="Events" items={items} picked={page.id} pick={setPicked}>
            <Detail key={page.id} account={account.id} page={page} />
          </SideList>
        )}
      </div>
    </div>
  );
}

const PANEL: Record<Exclude<PanelState, "none">, [string, string]> = {
  open: ["open in game", "border-ok/50 text-ok"],
  closed: ["closed in game", "border-line text-muted"],
  unlisted: ["not on the game's bar", "border-warn/50 text-warn"],
};

function Detail({ account, page }: { account: string; page: EventPage }) {
  const [label, tone] = page.panel === "none" ? [] : PANEL[page.panel];
  return (
    <>
      <div className="flex min-h-7 flex-wrap items-center gap-2">
        <h2 className="truncate text-base font-semibold">{page.title}</h2>
        {label && (
          <span className={`rounded-full border px-2 text-[11px] leading-5 ${tone}`}>{label}</span>
        )}
        <span className="flex-1" />
        {page.actions.map((a) => (
          <Button
            key={a.id}
            onClick={() =>
              attempt(`Couldn't ${a.label.toLowerCase()}`, () =>
                call({ type: "EventAction", id: account, event: page.id, action: a.id }),
              )
            }
          >
            {a.label}
          </Button>
        ))}
      </div>

      {page.stats.map((s, i) => (
        <div key={i} className="flex items-baseline gap-2">
          {s.title && <span className="shrink-0 text-xs font-semibold">{s.title}</span>}
          <Summary items={s.cells} />
        </div>
      ))}

      {page.empty && (
        <p className="grid min-h-24 place-items-center rounded-lg border border-line p-6 text-center text-muted">
          {page.empty}
        </p>
      )}

      {page.tabbed && page.tables.length > 0 ? (
        <Tabs defaultValue="0" className="flex min-h-0 flex-col">
          <TabsList aria-label={page.title} className="flex gap-1 border-b border-line">
            {page.tables.map((t, i) => (
              <TabsTab
                key={i}
                value={String(i)}
                className="-mb-px border-b-2 border-transparent px-2.5 py-1.5 text-muted hover:text-fg data-selected:border-accent data-selected:text-fg"
              >
                {t.title}
              </TabsTab>
            ))}
          </TabsList>
          {page.tables.map((t, i) => (
            <TabsPanel key={i} value={String(i)} className="pt-2">
              <Table table={t} />
            </TabsPanel>
          ))}
        </Tabs>
      ) : (
        page.tables.map((t, i) => (
          <section key={i} className="flex flex-col gap-1.5">
            {t.title && <Heading>{t.title}</Heading>}
            <Table table={t} />
          </section>
        ))
      )}
    </>
  );
}

function Heading({ children }: { children: string }) {
  return <h3 className={sectionLabel}>{children}</h3>;
}

function Table({ table }: { table: EventTable }) {
  const icons = table.icons.some(Boolean);
  if (table.cards)
    return (
      <Cards
        columns={table.columns}
        rows={table.rows.map((cells, i) => ({ key: String(i), cells, icon: table.icons[i] }))}
        empty={table.empty}
      />
    );
  return (
    <div className="overflow-x-auto rounded-lg border border-line">
      <table className="w-full border-separate border-spacing-0 text-left">
        <thead>
          <tr>
            {icons && <th aria-label="Icon" className="w-0 border-b border-line" />}
            {table.columns.map((c) => (
              <th key={c} className="border-b border-line px-3 py-1.5 font-medium text-muted">
                {c}
              </th>
            ))}
          </tr>
        </thead>
        <tbody className="[&>tr:last-child>td]:border-b-0">
          {table.rows.length === 0 ? (
            <tr>
              <td colSpan={table.columns.length + (icons ? 1 : 0)} className="px-3 py-2 text-muted">
                {table.empty || "–"}
              </td>
            </tr>
          ) : (
            table.rows.map((row, i) => (
              <tr key={i} className="hover:bg-hover">
                {icons && (
                  <td className="border-b border-line py-0.5 pl-3">
                    {table.icons[i] && <GameIcon icon={table.icons[i]} />}
                  </td>
                )}
                {row.map((cell, j) => (
                  <td
                    key={j}
                    colSpan={row.length === 2 && row[1] === "" && j === 0 ? 2 : undefined}
                    className={`border-b border-line px-3 py-1 ${
                      cell.startsWith("── ") ? "font-semibold text-accent" : ""
                    } ${row.length === 2 && row[1] === "" && j === 1 ? "hidden" : ""}`}
                  >
                    {cell}
                  </td>
                ))}
              </tr>
            ))
          )}
        </tbody>
      </table>
    </div>
  );
}
