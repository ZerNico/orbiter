// The Collect page: safety, collecting, and the box table.

import { useState } from "react";
import type { BoxSettings } from "../generated/BoxSettings";
import type { CollectSettings } from "../generated/CollectSettings";
import type { Profile } from "../generated/Profile";
import { Checkbox as Tick } from "../ui/checkbox";
import { Cell, Checkbox, Choice, NumberField, type Save, Section, section, Table } from "./fields";
import { SearchField } from "../ui/search-field";
import { sentence } from "../ui/names";

export function CollectPage({ profile, save }: { profile: Profile; save: Save }) {
  const c = profile.collect;
  const set = section(save, "collect");
  const editBox = (kind: string, change: Partial<BoxSettings>) =>
    save((p) => {
      const row = p.collect.boxes[kind];
      if (!row) return p;
      return {
        ...p,
        collect: { ...p.collect, boxes: { ...p.collect.boxes, [kind]: { ...row, ...change } } },
      };
    });
  return (
    <>
      <Section title="Safety">
        <Checkbox
          checked={c.stayAwayFromEnemies}
          onChange={(stayAwayFromEnemies) => set({ stayAwayFromEnemies })}
        >
          Stay away from enemies
        </Checkbox>
        <Checkbox checked={c.autoCloak} onChange={(autoCloak) => set({ autoCloak })}>
          Auto cloak
        </Checkbox>
      </Section>
      <Section title="Collecting">
        <NumberField
          label="Box search radius"
          info="collect.searchRadius"
          value={c.searchRadius}
          min={0}
          max={20000}
          step={100}
          onCommit={(searchRadius) => set({ searchRadius })}
        />
        <Checkbox
          checked={c.ignoreContested}
          onChange={(ignoreContested) => set({ ignoreContested })}
        >
          Ignore contested boxes
        </Checkbox>
        <NumberField
          label="Max collect retries"
          value={c.maxRetries}
          min={1}
          max={10}
          onCommit={(maxRetries) => set({ maxRetries })}
        />
        <Checkbox
          checked={c.prioritizeBoxes}
          onChange={(prioritizeBoxes) => set({ prioritizeBoxes })}
          info="collect.prioritizeBoxes"
        >
          Prioritize boxes over NPCs
        </Checkbox>
        <Checkbox
          checked={c.rememberOutOfView}
          onChange={(rememberOutOfView) => set({ rememberOutOfView })}
          info="collect.rememberOutOfView"
        >
          Remember boxes out of view
        </Checkbox>
        <Choice
          label="Box order"
          info="collect.order"
          value={c.order}
          names={{ nearest: "Nearest first", smart: "Smart", route: "Planned route" }}
          onChange={(order) => order && set({ order })}
        />
      </Section>
      <Section title="Box table">
        <BoxTable boxes={c.boxes} onEdit={editBox} />
      </Section>
    </>
  );
}

/** The box table: every box type met so far, whether to collect it, its priority (lower
 * first) and how long to wait at it. */
function BoxTable({
  boxes,
  onEdit,
}: {
  boxes: CollectSettings["boxes"];
  onEdit: (kind: string, change: Partial<BoxSettings>) => void;
}) {
  const [filter, setFilter] = useState("");
  const rows = Object.entries(boxes).filter(
    (entry): entry is [string, BoxSettings] =>
      entry[1] !== undefined && sentence(entry[0]).toLowerCase().includes(filter.toLowerCase()),
  );
  return (
    <div className="flex flex-col gap-2">
      <SearchField
        small
        label="Filter boxes"
        value={filter}
        onValueChange={setFilter}
        className="w-48"
      />
      <Table>
        <thead className="text-xs text-muted">
          <tr className="border-b border-line">
            <th className="py-1.5 font-medium">Name</th>
            <th className="w-16 py-1.5 font-medium">Collect</th>
            <th className="w-24 py-1.5 font-medium">Priority</th>
            <th className="w-28 py-1.5 font-medium">Wait (ms)</th>
          </tr>
        </thead>
        <tbody>
          {rows.map(([kind, row]) => (
            <tr key={kind} className="border-b border-line/60">
              <td className="py-1" title={kind}>
                {sentence(kind)}
              </td>
              <td className="py-1">
                <Tick checked={row.collect} onChange={(collect) => onEdit(kind, { collect })}>
                  <span className="sr-only">Collect {sentence(kind)}</span>
                </Tick>
              </td>
              <td className="py-1 pr-2">
                <Cell
                  label={`${sentence(kind)} priority`}
                  value={row.priority}
                  min={-100}
                  max={100}
                  onCommit={(priority) => onEdit(kind, { priority })}
                />
              </td>
              <td className="py-1">
                <Cell
                  label={`${sentence(kind)} wait`}
                  value={row.waitMs}
                  min={0}
                  max={60000}
                  step={100}
                  onCommit={(waitMs) => onEdit(kind, { waitMs })}
                />
              </td>
            </tr>
          ))}
        </tbody>
      </Table>
    </div>
  );
}
