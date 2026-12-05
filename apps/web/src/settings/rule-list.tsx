// A module's list of rules (ammo rules, custom events, upgrades, recipes): a card per rule, its
// box, header and Remove on top, its fields under them, and Add after the list.

import { Popover, PopoverContent, PopoverTrigger } from "@ui-sdk/react/popover";
import { useState, type ReactNode } from "react";
import { Button } from "../ui/button";
import { BareCheckbox, Checkbox as Tick } from "../ui/checkbox";
import { inputBase, popup } from "../ui/styles";
import { apply, type Setter, SubLabel } from "./fields";
import type { InfoKey } from "./info";

export function RuleList<T extends { enabled: boolean }>({
  label,
  info,
  rules,
  set,
  blank,
  add = "Add rule",
  renderHead,
  children,
}: {
  label: string;
  info?: InfoKey;
  rules: T[];
  /** Sets the list, worked out from the newest one. */
  set: (change: (rules: T[]) => T[]) => void;
  /** A new rule. */
  blank: () => T;
  add?: string;
  /** A rule's header, after its box. */
  renderHead: (rule: T, setRule: Setter<T>) => ReactNode;
  /** A rule's fields, under its header. */
  children?: (rule: T, setRule: Setter<T>) => ReactNode;
}) {
  // A key per rule that a Remove doesn't shift, so the next rule keeps its own state. A removed
  // rule keeps its key until the list without it comes back; rules added get new ones.
  const [keys, setKeys] = useState(() => ({
    ids: rules.map((_, i) => i),
    next: rules.length,
    removing: null as number | null,
  }));
  let ids = keys.ids;
  if (ids.length !== rules.length) {
    ids = [...ids];
    let next = keys.next;
    if (keys.removing !== null && ids.length === rules.length + 1) ids.splice(keys.removing, 1);
    while (ids.length < rules.length) ids.push(next++);
    ids.length = rules.length;
    setKeys({ ids, next, removing: null });
  }
  const setRule =
    (i: number): Setter<T> =>
    (change) =>
      set((now) => now.map((r, j) => (j === i ? apply(r, change) : r)));
  const remove = (i: number) => {
    setKeys((k) => ({ ...k, removing: i }));
    set((now) => now.filter((_, j) => j !== i));
  };
  return (
    <div className="flex flex-col gap-2">
      <SubLabel info={info}>{label}</SubLabel>
      {rules.map((rule, i) => (
        <div key={ids[i]} className="flex flex-col gap-2 rounded-md border border-line p-2">
          <div className="flex items-center gap-2">
            <BareCheckbox
              label={`Rule ${i + 1} on`}
              checked={rule.enabled}
              onChange={(enabled) => setRule(i)({ enabled } as Partial<T>)}
            />
            {renderHead(rule, setRule(i))}
            <Button variant="ghost" className="ml-auto" onClick={() => remove(i)}>
              Remove
            </Button>
          </div>
          {children?.(rule, setRule(i))}
        </div>
      ))}
      <Button className="w-fit" onClick={() => set((now) => [...now, blank()])}>
        {add}
      </Button>
    </div>
  );
}

/** Some of a few groups' options, ticked in a popover: a rule's ammo or actions. */
export function PickMany({
  groups,
  chosen,
  name,
  onToggle,
  summary,
  placeholder,
  width,
}: {
  groups: readonly (readonly [string, readonly string[]])[];
  chosen: string[];
  name: (id: string) => ReactNode;
  onToggle: (id: string, on: boolean) => void;
  /** The trigger's text for what's chosen. */
  summary: string;
  placeholder: string;
  /** The trigger's width class. */
  width: string;
}) {
  return (
    <Popover>
      <PopoverTrigger className={`${inputBase} flex h-7 ${width} items-center truncate text-left`}>
        {chosen.length > 0 ? summary : placeholder}
      </PopoverTrigger>
      <PopoverContent
        className={`${popup} grid max-h-96 grid-cols-3 gap-x-5 gap-y-1 overflow-y-auto p-3`}
      >
        {groups.map(([group, ids]) => (
          <div key={group} className="flex flex-col gap-1">
            <span className="text-xs font-medium text-muted">{group}</span>
            {ids.length === 0 && <span className="text-xs text-muted">None yet</span>}
            {ids.map((id) => (
              <Tick key={id} checked={chosen.includes(id)} onChange={(on) => onToggle(id, on)}>
                {name(id)}
              </Tick>
            ))}
          </div>
        ))}
      </PopoverContent>
    </Popover>
  );
}
