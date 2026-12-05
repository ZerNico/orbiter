// Auto Assembly: recipes built when their conditions hold, collected when finished.

import type { AssemblyPlace } from "../generated/AssemblyPlace";
import type { AssemblyRule } from "../generated/AssemblyRule";
import type { AssemblySettings } from "../generated/AssemblySettings";
import { Checkbox as Tick } from "../ui/checkbox";
import { Checkbox, Choice, NumberField, type Setter } from "./fields";
import { RuleList } from "./rule-list";
import { withItem } from "../ui/list";
import { pad } from "../ui/format";

const DAYS = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const HOURS = Array.from({ length: 24 }, (_, h) => h);
/** The booster types (event boosters: RM-B00 is EVENT_AMOUNT, RC-B00 EVENT_CHANCE). */
const BOOSTER_TYPES = [
  "ABILITY_COOLDOWN_TIME",
  "AMOUNT",
  "CHANCE",
  "COLLECT_RESOURCES",
  "DAMAGE",
  "DAMAGE_FACTIONS",
  "DAMAGE_NPC",
  "EVENT_AMOUNT",
  "EVENT_CHANCE",
  "EXPERIENCE_POINTS",
  "HITPOINTS",
  "HONOUR_POINTS",
  "PET_EXP_BOOSTER",
  "REPAIR",
  "ROCKET_HIT_CHANCE",
  "SHIELD",
  "SHIELD_REGENERATION",
  "SPECIAL_AMOUNT",
];
const PLACES: [AssemblyPlace, string][] = [
  ["anyGate", "Any gate"],
  ["escort", "Escort"],
  ["hades", "Hades"],
  ["blacklight", "Blacklight"],
];

/** A recipe as the table names it: without its `recipe_` prefixes. */
const recipeName = (id: string) => id.replace(/^recipe_(blueprint-)?/, "") || "(none)";

export function Assembly({
  value: a,
  recipes,
  items,
  set,
}: {
  value: AssemblySettings;
  recipes: string[] | undefined;
  items: string[] | undefined;
  set: Setter<AssemblySettings>;
}) {
  const known = recipes ?? [];
  const boosters = [...BOOSTER_TYPES, ...(items ?? []).filter((id) => id.startsWith("booster_"))];
  return (
    <>
      <Checkbox checked={a.autoCollect} onChange={(autoCollect) => set({ autoCollect })}>
        Collect finished items
      </Checkbox>
      <NumberField
        label="Check every"
        value={a.checkEveryS}
        min={5}
        max={300}
        step={5}
        onCommit={(checkEveryS) => set({ checkEveryS })}
      />
      <RuleList
        label="Recipes"
        add="Add recipe"
        rules={a.rules}
        set={(change) => set((now) => ({ rules: change(now.rules) }))}
        blank={() => ({
          enabled: false,
          recipe: known[0] ?? "",
          booster: null,
          boosterBelowPercent: null,
          boosterBelowMin: null,
          item: null,
          itemBelow: null,
          sepromBelow: null,
          hour: null,
          days: [true, true, true, true, true, true, true] as AssemblyRule["days"],
          onlyOn: [],
          amount: 1,
          asManyAsAffordable: false,
          stockTarget: 0,
          buildAhead: false,
          cooldownMin: null,
          retryMin: 10,
        })}
        renderHead={(rule, setRule) => (
          <>
            <Choice
              compact
              label="Recipe:"
              width="w-72"
              value={rule.recipe || null}
              options={
                known.includes(rule.recipe) || !rule.recipe ? known : [rule.recipe, ...known]
              }
              name={recipeName}
              onChange={(recipe) => recipe && setRule({ recipe })}
            />
          </>
        )}
      >
        {(rule, setRule) => (
          <>
            <div className="flex flex-wrap items-end gap-3">
              <Choice
                label="Booster"
                width="w-64"
                value={rule.booster}
                options={
                  !rule.booster || boosters.includes(rule.booster)
                    ? boosters
                    : [rule.booster, ...boosters]
                }
                name={(id) => id}
                none="---"
                onChange={(booster) => setRule({ booster })}
              />
              {rule.booster !== null && (
                <>
                  <Optional
                    label="Below %:"
                    value={rule.boosterBelowPercent}
                    initial={10}
                    max={300}
                    step={5}
                    onChange={(boosterBelowPercent) => setRule({ boosterBelowPercent })}
                  />
                  <Optional
                    label="Below min:"
                    value={rule.boosterBelowMin}
                    initial={30}
                    max={1440}
                    step={5}
                    onChange={(boosterBelowMin) => setRule({ boosterBelowMin })}
                  />
                </>
              )}
            </div>
            <div className="flex flex-wrap items-end gap-3">
              <Choice
                label="Item:"
                width="w-64"
                value={rule.item}
                options={items ?? []}
                name={(id) => id}
                none="---"
                onChange={(item) => setRule({ item })}
              />
              {rule.item !== null && (
                <Optional
                  label="Below amount:"
                  value={rule.itemBelow}
                  max={1000000}
                  step={100}
                  onChange={(itemBelow) => setRule({ itemBelow })}
                />
              )}
              <Optional
                label="Seprom below"
                value={rule.sepromBelow}
                max={10000000}
                step={100}
                onChange={(sepromBelow) => setRule({ sepromBelow })}
              />
              <Choice
                label="Build at hour:"
                value={rule.hour}
                options={HOURS}
                name={(h) => `${pad(h)}:00`}
                none="Any hour"
                onChange={(hour) => setRule({ hour })}
              />
            </div>
            <div className="flex flex-wrap gap-3">
              {DAYS.map((day, d) => (
                <Checkbox
                  key={day}
                  checked={rule.days[d] ?? true}
                  onChange={(on) =>
                    setRule((r) => ({
                      days: r.days.map((x, k) => (k === d ? on : x)) as AssemblyRule["days"],
                    }))
                  }
                >
                  {day}
                </Checkbox>
              ))}
            </div>
            <div className="flex flex-wrap gap-3">
              <span className="text-xs text-muted">Only on</span>
              {PLACES.map(([place, label]) => (
                <Checkbox
                  key={place}
                  checked={rule.onlyOn.includes(place)}
                  onChange={(on) =>
                    setRule((r) => ({
                      onlyOn: withItem(r.onlyOn, place, on),
                    }))
                  }
                >
                  {label}
                </Checkbox>
              ))}
            </div>
            <div className="flex flex-wrap items-end gap-3">
              <NumberField
                label="Build amount:"
                value={rule.amount}
                min={1}
                max={9999}
                onCommit={(amount) => setRule({ amount })}
              />
              <NumberField
                label="Stop building at:"
                value={rule.stockTarget}
                min={0}
                max={10000000}
                step={100}
                onCommit={(stockTarget) => setRule({ stockTarget })}
              />
            </div>
            <Checkbox
              checked={rule.asManyAsAffordable}
              onChange={(asManyAsAffordable) => setRule({ asManyAsAffordable })}
            >
              As many as resources allow (amount is the cap)
            </Checkbox>
            <Checkbox checked={rule.buildAhead} onChange={(buildAhead) => setRule({ buildAhead })}>
              Build ahead, collect when the conditions are met
            </Checkbox>
            <div className="flex flex-wrap items-end gap-3">
              <Optional
                label="Cooldown after success (min):"
                value={rule.cooldownMin}
                max={1440}
                step={5}
                onChange={(cooldownMin) => setRule({ cooldownMin })}
              />
              <NumberField
                label="Retry interval (min):"
                value={rule.retryMin}
                min={1}
                max={1440}
                onCommit={(retryMin) => setRule({ retryMin })}
              />
            </div>
          </>
        )}
      </RuleList>
      {known.length === 0 && (
        <p className="text-xs text-muted">Recipes show once the account's bot got the list.</p>
      )}
    </>
  );
}

/** A number that can be left out: a checkbox, and the number when it's on. */
function Optional({
  label,
  value,
  max,
  step,
  initial = 0,
  onChange,
}: {
  label: string;
  value: number | null;
  max: number;
  step: number;
  /** The number when it's ticked on. */
  initial?: number;
  onChange: (value: number | null) => void;
}) {
  return (
    <div className="flex items-end gap-2">
      <Tick checked={value !== null} onChange={(on) => onChange(on ? initial : null)}>
        <span className="sr-only">{label} on</span>
      </Tick>
      {value === null ? (
        <span className="pb-1.5 text-xs text-muted">{label}: off</span>
      ) : (
        <NumberField
          label={label}
          value={value}
          min={0}
          max={max}
          step={step}
          onCommit={onChange}
        />
      )}
    </div>
  );
}
