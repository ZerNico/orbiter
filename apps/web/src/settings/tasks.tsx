// The Tasks page: background chores, listed with a switch each like the Behaviours; the one picked
// shows its settings beside the list.

import { useState } from "react";
import { call } from "../client";
import type { AutoBuyBoosterSettings } from "../generated/AutoBuyBoosterSettings";
import type { AutoBuyItem } from "../generated/AutoBuyItem";
import type { AutoBuySettings } from "../generated/AutoBuySettings";
import type { ClanCreditsSettings } from "../generated/ClanCreditsSettings";
import type { GameDetails } from "../generated/GameDetails";
import type { GameView } from "../generated/GameView";
import type { Profile } from "../generated/Profile";
import { Button } from "../ui/button";
import { BareCheckbox } from "../ui/checkbox";
import { GameIcon, itemIcon } from "../ui/game-icon";
import {
  Cell,
  Checkbox,
  Info,
  NumberField,
  type Save,
  section,
  type Setter,
  sub,
  TableHead,
  TextRow,
  Table,
  cellNumber,
  narrowOnly,
  wideOnly,
} from "./fields";
import { FeatureList, type Feature } from "./feature-list";
import { Skylab } from "./skylab";
import { attempt } from "../ui/attempt";
import { SearchField } from "../ui/search-field";
import { dhm, num } from "../ui/format";
import { itemName } from "../ui/names";

export function TasksPage({
  profile,
  game,
  details,
  accountId,
  save,
}: {
  profile: Profile;
  game: GameView | undefined;
  details: GameDetails | undefined;
  accountId: string | undefined;
  save: Save;
}) {
  const t = profile.tasks;
  const tasks = section(save, "tasks");
  const edit = <K extends keyof Profile["tasks"]>(key: K) => sub(tasks, key);
  const list: Feature[] = [
    {
      name: "Auto Buy Booster",
      about: "Buys boosters when running low",
      on: t.autoBuyBooster.enabled,
      turn: (enabled) => edit("autoBuyBooster")({ enabled }),
      settings: (
        <AutoBuyBooster value={t.autoBuyBooster} game={game} set={edit("autoBuyBooster")} />
      ),
    },
    {
      name: "Auto Buy Items",
      about: "Buys items from shop when stock is low",
      on: t.autoBuy.enabled,
      turn: (enabled) => edit("autoBuy")({ enabled }),
      settings: <AutoBuyItems value={t.autoBuy} details={details} set={edit("autoBuy")} />,
    },
    {
      name: "Username Updater",
      about: "Resolves missing player usernames in the background",
      on: t.usernameUpdater.enabled,
      turn: (enabled) => edit("usernameUpdater")({ enabled }),
      settings: null,
    },
    {
      name: "Skylab Builder",
      about: "Automatically upgrades Skylab",
      on: t.skylab.enabled,
      turn: (enabled) => edit("skylab")({ enabled }),
      settings: <Skylab value={t.skylab} seen={details?.skylab} set={edit("skylab")} />,
    },
    {
      name: "Clan Credit Sender",
      about: "Pays selected clan members credits from the clan treasury once a day",
      info: "tasks.clanCredits.enabled",
      on: t.clanCredits.enabled,
      turn: (enabled) => edit("clanCredits")({ enabled }),
      settings: (
        <ClanCredits
          value={t.clanCredits}
          details={details}
          accountId={accountId}
          set={edit("clanCredits")}
        />
      ),
    },
  ];
  return <FeatureList label="Tasks" list={list} />;
}

function Search({ label, value, set }: { label: string; value: string; set: (v: string) => void }) {
  return <SearchField small label={label} value={value} onValueChange={set} className="w-56" />;
}

function AutoBuyBooster({
  value: s,
  game,
  set,
}: {
  value: AutoBuyBoosterSettings;
  game: GameView | undefined;
  set: Setter<AutoBuyBoosterSettings>;
}) {
  const [search, setSearch] = useState("");
  const shown = s.boosters.filter(
    (b) => !search || b.loot.toLowerCase().includes(search.toLowerCase()),
  );
  const left = (loot: string) => game?.boosters.find((b) => b.loot === loot)?.leftS;
  const tick = (loot: string, autoBuy: boolean) =>
    set((now) => ({
      boosters: now.boosters.map((b) => (b.loot === loot ? { ...b, autoBuy } : b)),
    }));
  return (
    <>
      <NumberField
        label="Check every (min)"
        value={s.checkEveryMin}
        min={1}
        max={60}
        onCommit={(checkEveryMin) => set({ checkEveryMin })}
      />
      <NumberField
        label="Buy when below"
        value={s.buyBelowMin}
        min={0}
        max={1440}
        step={10}
        onCommit={(buyBelowMin) => set({ buyBelowMin })}
      />
      <div className="flex flex-col gap-2">
        <Search label="Search boosters" value={search} set={setSearch} />
        <Table>
          <TableHead columns={["Booster", "Auto buy", "Remaining"]} />
          <tbody>
            {shown.map((b) => {
              const secs = left(b.loot);
              return (
                <tr key={b.loot} className="border-b border-line/60">
                  <td className="py-1 pr-2">
                    <span className="flex items-center gap-1.5">
                      <GameIcon icon={itemIcon(b.loot)} px={18} />
                      {itemName(b.loot)}
                    </span>
                  </td>
                  <td className="py-1 pr-2">
                    <BareCheckbox
                      label={`Auto buy ${b.loot}`}
                      checked={b.autoBuy}
                      onChange={(on) => tick(b.loot, on)}
                    />
                  </td>
                  <td className="py-1 text-muted tabular-nums">{secs ? dhm(secs) : "–"}</td>
                </tr>
              );
            })}
          </tbody>
        </Table>
      </div>
    </>
  );
}

const GALAXY_COUPON = "resource_collectable_galaxy-coupon";
/** The coupon row is on exactly while its own checkbox is. */
const coupon = (r: AutoBuyItem) => r.loot === GALAXY_COUPON;

function AutoBuyItems({
  value: s,
  details,
  set,
}: {
  value: AutoBuySettings;
  details: GameDetails | undefined;
  set: Setter<AutoBuySettings>;
}) {
  const [search, setSearch] = useState("");
  const words = search.toLowerCase();
  const shown = s.items.filter(
    (r) => !words || r.name.toLowerCase().includes(words) || r.loot.includes(words),
  );
  const have = (loot: string) => details?.stock.find((h) => h.loot === loot)?.have;
  const setRow = (loot: string, change: Partial<AutoBuyItem>) =>
    set((now) => ({
      items: now.items.map((r) => (r.loot === loot ? { ...r, ...change } : r)),
    }));
  const enable = (r: AutoBuyItem, enabled: boolean) =>
    coupon(r) ? set({ buyGalaxyCoupons: enabled }) : setRow(r.loot, { enabled });
  return (
    <>
      <NumberField
        label="Check every (min)"
        value={s.checkEveryMin}
        min={1}
        max={60}
        onCommit={(checkEveryMin) => set({ checkEveryMin })}
      />
      <Checkbox
        checked={s.buyFullDailyLimit}
        onChange={(buyFullDailyLimit) => set({ buyFullDailyLimit })}
      >
        Luminaflux: buy full daily limit
      </Checkbox>
      <Checkbox
        checked={s.buyGalaxyCoupons}
        onChange={(buyGalaxyCoupons) => set({ buyGalaxyCoupons })}
      >
        Galaxy Coupon (Fiesta): buy daily limit
      </Checkbox>
      <div className="flex flex-col gap-2">
        <Search label="Search items" value={search} set={setSearch} />
        <Table>
          <TableHead
            columns={["Name", "Enabled", "Have", "Min Stock", "Buy Amount"]}
            wide={["Have"]}
          />
          <tbody>
            {shown.map((r) => {
              const n = have(r.loot);
              const owned = n === undefined ? "–" : num(n);
              return (
                <tr key={r.loot} className="border-b border-line/60">
                  <td className="min-w-28 py-1 pr-2">
                    <span className="flex items-center gap-1.5">
                      <GameIcon icon={itemIcon(r.loot)} px={18} />
                      <span>
                        {r.name}
                        {n !== undefined && (
                          <span className={`block text-xs text-muted tabular-nums ${narrowOnly}`}>
                            have {owned}
                          </span>
                        )}
                      </span>
                    </span>
                  </td>
                  <td className="py-1 pr-2">
                    <BareCheckbox
                      label={`Buy ${r.name}`}
                      checked={coupon(r) ? s.buyGalaxyCoupons : r.enabled}
                      onChange={(enabled) => enable(r, enabled)}
                    />
                  </td>
                  <td className={`py-1 pr-2 text-muted tabular-nums ${wideOnly}`}>{owned}</td>
                  <td className="py-1 pr-2">
                    <Cell
                      label={`${r.name} min stock`}
                      value={r.minStock}
                      min={0}
                      max={2000000000}
                      width={cellNumber}
                      onCommit={(minStock) => setRow(r.loot, { minStock })}
                    />
                  </td>
                  <td className="py-1">
                    <Cell
                      label={`${r.name} buy amount`}
                      value={r.buyAmount}
                      min={1}
                      max={2000000000}
                      width={cellNumber}
                      onCommit={(buyAmount) => setRow(r.loot, { buyAmount })}
                    />
                  </td>
                </tr>
              );
            })}
          </tbody>
        </Table>
      </div>
    </>
  );
}

function ClanCredits({
  value: s,
  details,
  accountId,
  set,
}: {
  value: ClanCreditsSettings;
  details: GameDetails | undefined;
  accountId: string | undefined;
  set: Setter<ClanCreditsSettings>;
}) {
  const clan = details?.clan;
  const ticked = new Set(s.members.map((m) => m.userId));
  // The roster, then those ticked who aren't in it (any more).
  const rows = [
    ...(clan?.members ?? []),
    ...s.members
      .filter((m) => !clan?.members.some((c) => c.userId === m.userId))
      .map((m) => ({ ...m, rank: null, maxPayout: null })),
  ];
  const lastSent = (userId: number) => details?.clanPaid.find((p) => p.userId === userId)?.day;
  const tick = (userId: number, name: string, on: boolean) =>
    set((now) => ({
      members: on
        ? [...now.members.filter((m) => m.userId !== userId), { userId, name }]
        : now.members.filter((m) => m.userId !== userId),
    }));
  const status = !details
    ? "Not in game yet"
    : clan
      ? `${clan.rights} · ${clan.members.length} in clan, ${s.members.length} ticked`
      : "Payout right: unknown, refresh the roster";
  return (
    <>
      <TextRow
        label="Send time (HH:MM)"
        info="tasks.clanCredits.sendTime"
        value={s.sendTime}
        trim
        onCommit={(sendTime) => set({ sendTime })}
      />
      <TextRow
        label="Reason"
        info="tasks.clanCredits.reason"
        value={s.reason}
        onCommit={(reason) => set({ reason })}
      />
      <div className="flex flex-col gap-2">
        <Table>
          <thead className="text-xs text-muted">
            <tr className="border-b border-line">
              <th className="py-1.5 font-medium">Name</th>
              <th className="py-1.5 font-medium">Rank</th>
              <th className="py-1.5 font-medium">Max payout</th>
              <th className="py-1.5 font-medium">
                Send credits <Info k="tasks.clanCredits.members" />
              </th>
              <th className="py-1.5 font-medium">Last sent</th>
            </tr>
          </thead>
          <tbody>
            {rows.map((m) => (
              <tr key={m.userId} className="border-b border-line/60">
                <td className="py-1 pr-2 whitespace-nowrap">{m.name}</td>
                <td className="py-1 pr-2 text-muted">{m.rank ?? "not in clan"}</td>
                <td className="py-1 pr-2 text-muted tabular-nums">
                  {m.maxPayout === null ? "–" : num(m.maxPayout)}
                </td>
                <td className="py-1 pr-2">
                  <BareCheckbox
                    label={`Send credits to ${m.name}`}
                    checked={ticked.has(m.userId)}
                    onChange={(on) => tick(m.userId, m.name, on)}
                  />
                </td>
                <td className="py-1 text-muted tabular-nums">{lastSent(m.userId) ?? "–"}</td>
              </tr>
            ))}
          </tbody>
        </Table>
        <div className="flex items-center gap-3">
          <Button
            disabled={!details || !accountId}
            onClick={() =>
              accountId &&
              void attempt("Couldn't refresh the roster", () =>
                call({ type: "RefreshClan", id: accountId }),
              )
            }
          >
            Refresh roster
          </Button>
          <span className="text-xs text-muted">{status}</span>
        </div>
      </div>
    </>
  );
}
