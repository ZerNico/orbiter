// Auto Auction: the bid mode, and per slot when to bid and the lots, with their last results.

import type { AuctionLot } from "../generated/AuctionLot";
import type { AuctionLotView } from "../generated/AuctionLotView";
import type { AuctionResultView } from "../generated/AuctionResultView";
import type { AuctionSettings } from "../generated/AuctionSettings";
import type { AuctionSlot } from "../generated/AuctionSlot";
import { BareCheckbox } from "../ui/checkbox";
import { compact } from "../ui/format";
import { GameIcon, itemIcon } from "../ui/game-icon";
import {
  Cell,
  Checkbox,
  Choice,
  Info,
  NumberField,
  type Setter,
  Table,
  cellNumber,
} from "./fields";

/** The auction's slots: their settings' key, wire name and label. */
const AUCTION_SLOTS = [
  ["hourly", "hour", "Hourly"],
  ["daily", "day", "Daily"],
  ["weekly", "week", "Weekly"],
] as const;

export function Auction({
  value: a,
  lots,
  results,
  set,
}: {
  value: AuctionSettings;
  lots: AuctionLotView[] | undefined;
  results: AuctionResultView[] | undefined;
  set: Setter<AuctionSettings>;
}) {
  return (
    <>
      <Choice
        label="Bid mode"
        info="behaviours.auction.bidMax"
        value={a.bidMax ? "max" : "raise"}
        options={["max", "raise"]}
        name={(m) => (m === "max" ? "Bid my max" : "Smallest raise up to max")}
        onChange={(m) => m && set({ bidMax: m === "max" })}
      />
      <NumberField
        label="Raise step"
        info="behaviours.auction.raiseStep"
        value={a.raiseStep}
        min={10000}
        max={100000000}
        step={10000}
        onCommit={(raiseStep) => set({ raiseStep })}
      />
      {AUCTION_SLOTS.map(([key, kind, label]) => (
        <AuctionSlotFields
          key={key}
          label={label}
          slot={a[key]}
          lots={(lots ?? []).filter((l) => l.kind === kind)}
          results={(results ?? []).filter((r) => r.kind === kind)}
          set={(change) => set((now) => ({ [key]: { ...now[key], ...change(now[key]) } }))}
        />
      ))}
    </>
  );
}

function AuctionSlotFields({
  label,
  slot,
  lots,
  results,
  set,
}: {
  label: string;
  slot: AuctionSlot;
  lots: AuctionLotView[];
  results: AuctionResultView[];
  set: (change: (now: AuctionSlot) => Partial<AuctionSlot>) => void;
}) {
  // The lots listed now or in the last results, then the ones saved that aren't.
  const listed = [
    ...new Map([...lots, ...results].map((l) => [l.loot, l.group] as const)).entries(),
  ];
  const last = new Map(results.map((r) => [r.loot, r]));
  const saved = Object.entries(slot.items)
    .filter(([loot]) => !listed.some(([l]) => l === loot))
    .map(([loot, e]) => [loot, e.group] as [string, string])
    .toSorted((x, y) => x[1].localeCompare(y[1]) || x[0].localeCompare(y[0]));
  const setLot = (loot: string, group: string, change: Partial<AuctionLot>) =>
    set((now) => {
      const was = now.items[loot] ?? { bid: false, maxBid: 10000, group };
      return { items: { ...now.items, [loot]: { ...was, group: was.group || group, ...change } } };
    });
  return (
    <div className="flex flex-col gap-3 border-t border-line pt-3">
      <Checkbox
        checked={slot.enabled}
        onChange={(enabled) => set(() => ({ enabled }))}
        info="behaviours.auction.slot.enabled"
      >
        Bid on {label.toLowerCase()} lots
      </Checkbox>
      <div className="flex flex-wrap items-end gap-3">
        <NumberField
          label="Bid before end (minutes)"
          info="behaviours.auction.slot.beforeMin"
          value={slot.beforeMin}
          min={0}
          max={59}
          onCommit={(beforeMin) => set(() => ({ beforeMin }))}
        />
        <NumberField
          label="Bid before end (seconds)"
          info="behaviours.auction.slot.beforeS"
          value={slot.beforeS}
          min={0}
          max={59}
          onCommit={(beforeS) => set(() => ({ beforeS }))}
        />
      </div>
      {listed.length + saved.length === 0 ? (
        <p className="text-xs text-muted">
          No lots yet: an account running this profile with Auto Auction on lists them.
        </p>
      ) : (
        <Table>
          <thead className="text-xs text-muted">
            <tr className="border-b border-line">
              <th className="py-1.5 font-medium">
                Item <Info k="behaviours.auction.slot.items" />
              </th>
              <th className="py-1.5 font-medium">Category</th>
              <th className="py-1.5 font-medium">Last</th>
              <th className="py-1.5 font-medium">Max bid</th>
              <th className="py-1.5 font-medium">Bid</th>
            </tr>
          </thead>
          <tbody>
            {[...listed, ...saved].map(([loot, group]) => {
              const e = slot.items[loot] ?? { bid: false, maxBid: 10000, group };
              const r = last.get(loot);
              return (
                <tr key={loot} className="border-b border-line/60">
                  <td className="py-1 pr-2">
                    <span className="flex items-center gap-1.5">
                      <GameIcon icon={itemIcon(loot)} px={18} />
                      {loot}
                    </span>
                  </td>
                  <td className="py-1 pr-2 text-muted">{group}</td>
                  <td
                    className={`py-1 pr-2 whitespace-nowrap ${r?.mine ? "text-ok" : "text-muted"}`}
                  >
                    {r ? `${compact(r.price)} · ${r.mine ? "you" : r.winner || "–"}` : "–"}
                  </td>
                  <td className="py-1 pr-2">
                    <Cell
                      label={`${loot} max bid`}
                      value={e.maxBid}
                      min={10000}
                      max={2000000000}
                      width={cellNumber}
                      onCommit={(maxBid) => setLot(loot, group, { maxBid })}
                    />
                  </td>
                  <td className="py-1">
                    <BareCheckbox
                      label={`Bid on ${loot}`}
                      checked={e.bid}
                      onChange={(bid) => setLot(loot, group, { bid })}
                    />
                  </td>
                </tr>
              );
            })}
          </tbody>
        </Table>
      )}
    </div>
  );
}
