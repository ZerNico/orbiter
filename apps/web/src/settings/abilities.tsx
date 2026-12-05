// The Ability Controller's settings and what the Auto Range Detector learnt.

import { Menu, MenuContent, MenuItem, MenuTrigger } from "@ui-sdk/react/menu";
import { RulerIcon } from "lucide-react";
import type { AbilitySettings } from "../generated/AbilitySettings";
import type { LearnedRangeView } from "../generated/LearnedRangeView";
import { popup, popupItem } from "../ui/styles";
import { Checkbox, NumberField, type Setter } from "./fields";

type Flag = "emp" | "pld8" | "orcus" | "ish" | "energyLeech" | "solace" | "solaceGroup";
type Percent =
  | "empThresholdPercent"
  | "empHeroHpBelowPercent"
  | "pld8MinHpPercent"
  | "orcusHpPercent"
  | "ishHpPercent"
  | "energyLeechHpPercent"
  | "solaceHpPercent"
  | "solaceGroupHpPercent";

const ROWS: [Flag, string, [Percent, string][]][] = [
  [
    "emp",
    "EMP enabled",
    [
      ["empThresholdPercent", "EMP target shield threshold"],
      ["empHeroHpBelowPercent", "EMP when my HP below"],
    ],
  ],
  ["pld8", "PLD-8 enabled", [["pld8MinHpPercent", "PLD-8 min HP"]]],
  ["orcus", "Orcus enabled", [["orcusHpPercent", "Orcus HP threshold"]]],
  ["ish", "ISH on HP enabled", [["ishHpPercent", "ISH HP threshold"]]],
  ["energyLeech", "Energy Leech enabled", [["energyLeechHpPercent", "Energy Leech HP threshold"]]],
  ["solace", "Solace enabled", [["solaceHpPercent", "Solace HP threshold"]]],
  ["solaceGroup", "Solace Group Heal", [["solaceGroupHpPercent", "Solace group HP threshold"]]],
];

export function Abilities({
  value: a,
  set,
}: {
  value: AbilitySettings;
  set: Setter<AbilitySettings>;
}) {
  return (
    <>
      {ROWS.map(([flag, label, percents]) => (
        <div key={flag} className="flex flex-col gap-1.5">
          <Checkbox
            checked={a[flag]}
            onChange={(on) => set({ [flag]: on })}
            info={flag === "solaceGroup" ? "behaviours.abilities.solaceGroup" : undefined}
          >
            {label}
          </Checkbox>
          {a[flag] &&
            percents.map(([key, name]) => (
              <NumberField
                key={key}
                label={name}
                value={a[key]}
                min={0}
                max={100}
                step={5}
                onCommit={(v) => set({ [key]: v })}
              />
            ))}
        </div>
      ))}
    </>
  );
}

/** The learned ranges table (shown only: nothing flies by it), with a way to copy a
 * learnt distance into the NPC's radius in the NPC table, when it has a row. */
export function LearnedRanges({
  overall,
  rows,
  radius,
  setRadius,
}: {
  overall: number | null | undefined;
  rows: LearnedRangeView[] | undefined;
  /** The NPC's radius in the profile's NPC table; none: no row. */
  radius: (npc: string) => number | undefined;
  setRadius: (npc: string, radius: number) => void;
}) {
  if (!rows?.length) {
    return <p className="text-xs text-muted">Nothing learnt yet.</p>;
  }
  const head = "py-1.5 pr-2 text-right font-medium";
  const cell = "py-1 pr-2 text-right tabular-nums";
  return (
    <>
      <span className="text-xs text-muted">Learned range: {overall ?? "–"}</span>
      <table className="w-full text-left text-xs">
        <thead className="text-muted">
          <tr className="border-b border-line">
            <th className="py-1.5 pr-2 font-medium">NPC</th>
            <th className={head}>Our Range</th>
            <th className={head}>Our Max</th>
            <th className={head}>NPC Range</th>
            <th className={head}>NPC Max</th>
            <th className={head}>Samples</th>
            <th aria-label="Radius" />
          </tr>
        </thead>
        <tbody>
          {rows.map((r) => {
            const learnt = learntValues(r);
            const current = radius(r.npc);
            return (
              <tr key={r.npc} className="border-b border-line/60">
                <td className="py-1 pr-2">{r.npc}</td>
                {learnt.map(([label, v]) => (
                  <td key={label} className={cell}>
                    {v ?? "–"}
                  </td>
                ))}
                <td className={cell}>{r.hits + r.npcHits}</td>
                <td className="py-1 text-right">
                  {current !== undefined && learnt.some(([, v]) => v !== undefined) && (
                    <Menu>
                      <MenuTrigger
                        aria-label={`Set ${r.npc}'s radius`}
                        title={`Radius ${current}`}
                        className="rounded px-1 text-muted hover:bg-hover hover:text-fg"
                      >
                        <RulerIcon aria-hidden="true" className="size-3.5" />
                      </MenuTrigger>
                      <MenuContent align="end" className={popup}>
                        {learnt.map(
                          ([label, v]) =>
                            v !== undefined && (
                              <MenuItem
                                key={label}
                                className={popupItem}
                                onSelect={() => setRadius(r.npc, v)}
                              >
                                Radius {v} ({label})
                              </MenuItem>
                            ),
                        )}
                      </MenuContent>
                    </Menu>
                  )}
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </>
  );
}

/** A row's distances by column; none where no hit was learnt that way. */
function learntValues(r: LearnedRangeView): [string, number | undefined][] {
  const ours = r.hits > 0;
  const theirs = r.npcHits > 0;
  return [
    ["Our Range", ours ? r.reach : undefined],
    ["Our Max", ours ? r.max : undefined],
    ["NPC Range", theirs ? r.npcReach : undefined],
    ["NPC Max", theirs ? r.npcMax : undefined],
  ];
}
