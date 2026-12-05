// Custom Events: rules of actions (items, P.E.T. gears, formations, ship configs, profiles, shop
// buys) fired in order while a condition holds, then resting for the cooldown. A rule's condition
// is built in the dialog or written as text, which the server reads back as it goes.

import { Field, FieldLabel } from "@ui-sdk/react/field";
import { Radio, RadioGroup, RadioIndicator } from "@ui-sdk/react/radio";
import { Textarea } from "@ui-sdk/react/textarea";
import { useState } from "react";
import { call, useClient } from "../client";
import type { Condition } from "../generated/Condition";
import type { CustomEventRule } from "../generated/CustomEventRule";
import type { CustomEventsSettings } from "../generated/CustomEventsSettings";
import type { ParsedCondition } from "../generated/ParsedCondition";
import { inputBase } from "../ui/styles";
import { ALWAYS, ConditionField } from "./condition";
import { Checkbox, Info, NumberField, type Setter } from "./fields";
import { FORMATIONS, formationName } from "./formation-icons";
import { PickMany, RuleList } from "./rule-list";
import { itemName } from "../ui/names";
import { withItem } from "../ui/list";
import { useCall } from "../ui/call";

/** The item bar's items an action can use (not ammo, not formations). */
const USABLE = [
  "ability_",
  "tech_",
  "equipment_extra_cpu_",
  "ammunition_mine_",
  "ammunition_specialammo_",
];

/** The P.E.T. gears by action name. */
const PET_GEARS: [string, string][] = [
  ["passive", "Passive mode"],
  ["guard", "Guard mode"],
  ["looter", "Auto-looter"],
  ["resource", "Auto-resource collector"],
  ["enemy_locator", "Enemy locator"],
  ["resource_locator", "Resource locator"],
  ["trader", "Cargo trader"],
  ["repair", "P.E.T. repairer"],
  ["kamikaze", "Kamikaze Detonator"],
  ["combo_repair", "Combo Ship Repair"],
  ["combo_guard", "Combo Guard Mode"],
  ["sacrificial", "Sacrificial Flame"],
  ["pet_target", "Retargeting"],
  ["hp_link", "HP Link"],
  ["mega_mine", "Mega-Mine"],
  ["beacon_combat", "Beacon-Combat"],
  ["beacon_hp", "Beacon-HP"],
  ["heat_release", "Heat Release"],
];

/** The shop's items an action buys, by action name. */
const SHOP_ITEMS: [string, string][] = [["cl04k-xs", "CL04K-XS cloak"]];

const NEW_RULE: CustomEventRule = {
  enabled: false,
  actions: [],
  condition: ALWAYS,
  expression: "",
  cooldownS: 10,
  delayS: 0,
  holdS: 5,
  maxPurchases: 3,
};

const snake = (camel: string) => camel.replace(/[A-Z]/g, (c) => `_${c.toLowerCase()}`);

/** An action as the list shows it. */
function actionName(id: string) {
  const at = id.indexOf(":");
  const [kind, rest] = at < 0 ? ["", id] : [id.slice(0, at), id.slice(at + 1)];
  if (kind === "pet-gear") return `P.E.T. · ${PET_GEARS.find(([g]) => g === rest)?.[1] ?? rest}`;
  if (kind === "formation") return `Formation · ${rest.replace(/_/g, " ").toUpperCase()}`;
  if (kind === "ship-config")
    return rest === "toggle" ? "Config · switch 1 ↔ 2" : `Config · ${rest}`;
  if (kind === "config-profile") return `Profile · ${rest}`;
  if (kind === "shop") return `Buy · ${SHOP_ITEMS.find(([i]) => i === rest)?.[1] ?? rest}`;
  return itemName(rest);
}

export function CustomEvents({
  value: c,
  items,
  set,
}: {
  value: CustomEventsSettings;
  items: string[] | undefined;
  set: Setter<CustomEventsSettings>;
}) {
  const profiles = useClient((s) => s.profiles).map((p) => p.name);
  const groups: [string, string[]][] = [
    ["Items", (items ?? []).filter((id) => USABLE.some((p) => id.startsWith(p))).toSorted()],
    ["P.E.T. gear", PET_GEARS.map(([g]) => `pet-gear:${g}`)],
    ["Formation", FORMATIONS.map((f) => `formation:${snake(f)}`)],
    ["Ship config", ["ship-config:toggle", "ship-config:1", "ship-config:2"]],
    ["Profile", profiles.map((p) => `config-profile:${p}`)],
    ["Shop", SHOP_ITEMS.map(([i]) => `shop:${i}`)],
  ];
  return (
    <div className="flex flex-col gap-2">
      <Checkbox
        checked={c.runWhilePaused}
        onChange={(runWhilePaused) => set({ runWhilePaused })}
        info="behaviours.customEvents.runWhilePaused"
      >
        Keep firing while paused
      </Checkbox>
      <RuleList
        label="Rules"
        info="behaviours.customEvents.rules"
        rules={c.rules}
        set={(change) => set((now) => ({ rules: change(now.rules) }))}
        blank={() => NEW_RULE}
        renderHead={(rule, setRule) => (
          <PickMany
            groups={groups}
            chosen={rule.actions}
            name={(id) =>
              id.startsWith("formation:")
                ? formationName(
                    FORMATIONS.find((f) => `formation:${snake(f)}` === id) ?? "standard",
                  )
                : actionName(id).replace(/^.* · /, "")
            }
            summary={rule.actions.map(actionName).join(" → ")}
            placeholder="Pick actions…"
            width="w-96"
            onToggle={(id, on) =>
              setRule((r) => ({
                actions: withItem(r.actions, id, on),
              }))
            }
          />
        )}
      >
        {(rule, setRule) => (
          <>
            <RuleCondition
              condition={rule.condition}
              expression={rule.expression}
              onCondition={(condition) => setRule({ condition })}
              onExpression={(expression) => setRule({ expression })}
            />
            <div className="flex flex-wrap items-end gap-3">
              <NumberField
                label="Cooldown (s):"
                value={rule.cooldownS}
                min={0}
                max={3600}
                onCommit={(cooldownS) => setRule({ cooldownS })}
              />
              <NumberField
                label="Delay (s):"
                value={rule.delayS}
                min={0}
                max={120}
                onCommit={(delayS) => setRule({ delayS })}
              />
              <NumberField
                label="Hold (s):"
                value={rule.holdS}
                min={1}
                max={600}
                onCommit={(holdS) => setRule({ holdS })}
              />
              <NumberField
                label="Max purchases:"
                value={rule.maxPurchases}
                min={1}
                max={100}
                onCommit={(maxPurchases) => setRule({ maxPurchases })}
              />
            </div>
          </>
        )}
      </RuleList>
    </div>
  );
}

const EXAMPLE =
  "all(if(hp-type(hp-percent, health(hero())) < percent(50)), has-effect(ish, target()))";

const radio =
  "grid size-3.5 place-items-center rounded-full border border-line bg-bg data-checked:border-accent data-checked:bg-accent";

/** A rule's condition: built in the dialog, or written as text
 * (which then alone applies; switching back to the dialog clears it). */
function RuleCondition({
  condition,
  expression,
  onCondition,
  onExpression,
}: {
  condition: Condition;
  expression: string;
  onCondition: (condition: Condition) => void;
  onExpression: (expression: string) => void;
}) {
  const [asText, setAsText] = useState(expression.trim() !== "");
  const [draft, setDraft] = useState(expression);
  // Saved from elsewhere (another window): that text.
  const [saved, setSaved] = useState(expression);
  if (saved !== expression) {
    setSaved(expression);
    setDraft(expression);
    if (expression.trim() !== "") setAsText(true);
  }
  const parsed = useParsed(asText ? draft : "");
  return (
    <div className="flex flex-col gap-1.5">
      <RadioGroup
        aria-label="Condition"
        value={asText ? "text" : "dialog"}
        onValueChange={(next) => {
          setAsText(next === "text");
          if (next === "dialog" && expression !== "") onExpression("");
        }}
        className="flex flex-wrap gap-x-4 gap-y-1 text-[13px]"
      >
        <label className="flex items-center gap-2">
          <Radio value="dialog" className={radio}>
            <RadioIndicator className="size-1.5 rounded-full bg-white" />
          </Radio>
          Built in the dialog
        </label>
        <label className="flex items-center gap-2">
          <Radio value="text" className={radio}>
            <RadioIndicator className="size-1.5 rounded-full bg-white" />
          </Radio>
          Written as text
        </label>
      </RadioGroup>
      {asText ? (
        <Field className="flex flex-col gap-1.5">
          <div className="flex items-center gap-1.5">
            <FieldLabel className="text-xs font-medium text-muted">Condition as text</FieldLabel>
            <Info k="behaviours.customEvents.rules.expression" />
          </div>
          <Textarea
            autoResize
            spellCheck={false}
            value={draft}
            placeholder={EXAMPLE}
            onValueChange={setDraft}
            onBlur={() => draft !== expression && onExpression(draft)}
            className={`${inputBase} min-h-8 w-full max-h-40 py-1.5 font-mono text-xs`}
          />
          <ParseFeedback text={draft} parsed={parsed} />
        </Field>
      ) : (
        <ConditionField label="When" value={condition} onChange={onCondition} />
      )}
    </div>
  );
}

/** What the server makes of `text`: undefined while it's asked, or for no text. */
function useParsed(text: string) {
  const { data } = useCall(
    () =>
      text.trim() === ""
        ? undefined
        : call({ type: "ParseCondition", text }).then((reply) => ({ text, parsed: reply.parsed })),
    [text],
  );
  return data?.text === text ? data.parsed : undefined;
}

/** The editor's line under the text: what it parses as, or where and why not. */
function ParseFeedback({ text, parsed }: { text: string; parsed: ParsedCondition | undefined }) {
  if (text.trim() === "")
    return <span className="text-xs text-muted">Empty: the dialog's condition will apply.</span>;
  if (!parsed) return null;
  if (parsed.type === "Parsed")
    return <span className="font-mono text-xs break-all text-muted">Parses as: {parsed.text}</span>;
  const shown = parsed.expected.slice(0, 8);
  return (
    <div className="flex flex-col gap-0.5 text-xs">
      <span className="text-danger">
        ⚠ Does not parse, never fires: Character {parsed.position + 1}: {parsed.message}
      </span>
      {shown.length > 0 && (
        <span className="text-muted">
          Expected: {shown.join(", ")}
          {parsed.expected.length > shown.length && ", …"}
        </span>
      )}
    </div>
  );
}
