// Auto Upgrade: items' levels raised by a rule table.

import type { UpgradeFill } from "../generated/UpgradeFill";
import type { UpgradeRule } from "../generated/UpgradeRule";
import type { UpgradeSettings } from "../generated/UpgradeSettings";
import type { UpgradeableView } from "../generated/UpgradeableView";
import { useClient } from "../client";
import { Checkbox, Choice, NumberField, type Setter } from "./fields";
import { RuleList } from "./rule-list";

const FILLS: Record<UpgradeFill, string> = {
  evenOut: "Even out (lowest first)",
  finishFirst: "Finish one first (highest first)",
};

/** An item's name: its loot id's last part. */
const itemName = (id: string) => id.split("_").pop() || id;

const NEW_RULE: UpgradeRule = {
  enabled: false,
  item: "",
  targetLevel: 16,
  copies: 0,
  fill: "evenOut",
  skipEquipped: false,
  onlyEquipped: false,
  oneLevelAtATime: false,
  onlyDuringBonusHour: false,
  bonusHourGoDeep: true,
  retryMin: 10,
};

export function Upgrade({
  value: u,
  owned,
  set,
}: {
  value: UpgradeSettings;
  owned: UpgradeableView[] | undefined;
  set: Setter<UpgradeSettings>;
}) {
  // Every item the catalogue knows, those owned first.
  const targets = useClient((s) => s.upgradeTargets);
  const mine = (owned ?? []).map((o) => o.item);
  const items = [...mine, ...targets.map((t) => t.item).filter((t) => !mine.includes(t))];
  const cap = (item: string) => targets.find((t) => t.item === item)?.maxLevel;
  return (
    <>
      <Checkbox checked={u.autoCollect} onChange={(autoCollect) => set({ autoCollect })}>
        Collect finished upgrades
      </Checkbox>
      <NumberField
        label="Check every"
        value={u.checkEveryS}
        min={10}
        max={900}
        step={10}
        onCommit={(checkEveryS) => set({ checkEveryS })}
      />
      <NumberField
        label="Uridium to keep"
        value={u.keepUridium}
        min={0}
        max={2000000000}
        step={50000}
        onCommit={(keepUridium) => set({ keepUridium })}
      />
      <NumberField
        label="Upgrades at once"
        value={u.maxConcurrent}
        min={1}
        max={100}
        onCommit={(maxConcurrent) => set({ maxConcurrent })}
      />
      <Checkbox checked={u.uridiumRebate} onChange={(uridiumRebate) => set({ uridiumRebate })}>
        Ship has uridium rebate
      </Checkbox>
      <RuleList
        label="Items"
        add="Add item"
        rules={u.rules}
        set={(change) => set((now) => ({ rules: change(now.rules) }))}
        blank={() => ({
          ...NEW_RULE,
          item: items[0] ?? "",
          targetLevel: owned?.[0]?.maxLevel ?? 16,
        })}
        renderHead={(rule, setRule) => {
          const have = owned?.find((o) => o.item === rule.item);
          return (
            <>
              <Choice
                compact
                label="Item"
                width="w-56"
                value={rule.item || null}
                options={items.includes(rule.item) || !rule.item ? items : [rule.item, ...items]}
                name={(id) => `${itemName(id)} (to LvL${cap(id) ?? "?"})`}
                onChange={(item) => item && setRule({ item })}
              />
              {have && (
                <span className="text-xs text-muted tabular-nums">
                  LvL {have.levels.join(", ")} of {have.maxLevel}
                  {have.upgrading > 0 && ` · ${have.upgrading} upgrading`}
                </span>
              )}
            </>
          );
        }}
      >
        {(rule, setRule) => (
          <>
            <div className="flex flex-wrap items-end gap-3">
              <NumberField
                label="Target level:"
                value={rule.targetLevel}
                min={2}
                max={20}
                onCommit={(targetLevel) => setRule({ targetLevel })}
              />
              <NumberField
                label="Copies:"
                value={rule.copies}
                min={0}
                max={9999}
                onCommit={(copies) => setRule({ copies })}
              />
              <Choice
                label="Pick:"
                width="w-64"
                value={rule.fill}
                names={FILLS}
                onChange={(fill) => fill && setRule({ fill: fill })}
              />
              <NumberField
                label="Retry after (min):"
                value={rule.retryMin}
                min={1}
                max={1440}
                step={5}
                onCommit={(retryMin) => setRule({ retryMin })}
              />
            </div>
            <div className="flex flex-wrap gap-x-4 gap-y-2">
              <Checkbox
                checked={rule.skipEquipped}
                onChange={(skipEquipped) => setRule({ skipEquipped })}
              >
                Leave equipped copies alone
              </Checkbox>
              <Checkbox
                checked={rule.onlyEquipped}
                onChange={(onlyEquipped) => setRule({ onlyEquipped })}
              >
                Only equipped copies
              </Checkbox>
              <Checkbox
                checked={rule.oneLevelAtATime}
                onChange={(oneLevelAtATime) => setRule({ oneLevelAtATime })}
              >
                One level at a time
              </Checkbox>
              <Checkbox
                checked={rule.onlyDuringBonusHour}
                onChange={(onlyDuringBonusHour) => setRule({ onlyDuringBonusHour })}
              >
                Only upgrade during the bonus hour
              </Checkbox>
              {rule.onlyDuringBonusHour && (
                <Checkbox
                  checked={rule.bonusHourGoDeep}
                  onChange={(bonusHourGoDeep) => setRule({ bonusHourGoDeep })}
                >
                  Inside the hour, commit as deep as resources allow
                </Checkbox>
              )}
            </div>
          </>
        )}
      </RuleList>
      {items.length === 0 && (
        <p className="text-xs text-muted">Items show once the account's bot got the inventory.</p>
      )}
    </>
  );
}
