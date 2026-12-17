// Ammo Rules' settings: rules of ammo and a condition; per kind, the first rule on whose condition
// holds and that has some ready wins.

import type { AmmoRule } from "../generated/AmmoRule";
import type { AmmoRulesSettings } from "../generated/AmmoRulesSettings";
import { ALWAYS, ConditionField } from "./condition";
import { PickMany, RuleList } from "./rule-list";
import { NumberField, type Setter } from "./fields";
import { LASERS, LAUNCHERS, PARTICLES, ROCKETS } from "./npc-killer";
import { itemName } from "../ui/names";
import { withItem } from "../ui/list";

const KINDS = [
  ["Lasers", LASERS],
  ["Rockets", ROCKETS],
  ["Launcher", LAUNCHERS],
  ["Particle", PARTICLES],
] as const;

const NEW_RULE: AmmoRule = {
  enabled: true,
  items: [],
  condition: ALWAYS,
};

export function AmmoRulesSettings({
  value: a,
  set,
}: {
  value: AmmoRulesSettings;
  set: Setter<AmmoRulesSettings>;
}) {
  return (
    <>
      <NumberField
        label="Minimum laser ammo"
        info="behaviours.ammoRules.minLaserAmmo"
        value={a.minLaserAmmo}
        min={0}
        max={100000}
        step={100}
        onCommit={(minLaserAmmo) => set({ minLaserAmmo })}
      />
      <NumberField
        label="Max target distance"
        info="behaviours.ammoRules.maxTargetDistance"
        value={a.maxTargetDistance}
        min={0}
        max={10000}
        step={100}
        onCommit={(maxTargetDistance) => set({ maxTargetDistance })}
      />
      <RuleList
        label="Rules"
        info="behaviours.ammoRules.rules"
        rules={a.rules}
        set={(change) => set((now) => ({ rules: change(now.rules) }))}
        blank={() => NEW_RULE}
        renderHead={(rule, setRule) => (
          <PickMany
            groups={KINDS}
            chosen={rule.items}
            name={itemName}
            summary={rule.items.map(itemName).join(", ")}
            placeholder="Pick ammo…"
            width="w-72"
            onToggle={(id, on) => setRule((r) => ({ items: withItem(r.items, id, on) }))}
          />
        )}
      >
        {(rule, setRule) => (
          <ConditionField
            label="While"
            value={rule.condition}
            onChange={(condition) => setRule({ condition })}
          />
        )}
      </RuleList>
    </>
  );
}
