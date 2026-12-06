// Small form parts the settings pages share. A setting is a row: its label on the left, its
// control in a fixed column on the right (label over control where the pane is narrow). A
// section is a heading over a surface holding its rows.

import { Field, FieldLabel } from "@ui-sdk/react/field";
import { Input } from "@ui-sdk/react/input";
import { NumberInput, NumberInputControl, NumberInputGroup } from "@ui-sdk/react/number-input";
import { SegmentedControl, SegmentedControlItem } from "@ui-sdk/react/segmented-control";
import { Tooltip, TooltipContent, TooltipTrigger } from "@ui-sdk/react/tooltip";
import { InfoIcon } from "lucide-react";
import type { ReactNode } from "react";
import type { Formation } from "../generated/Formation";
import type { Profile } from "../generated/Profile";
import type { ShipMode } from "../generated/ShipMode";
import { GameIcon, itemIcon } from "../ui/game-icon";
import { inputBase, sectionLabel } from "../ui/styles";
import { FORMATIONS, FormationIcon, formationName } from "./formation-icons";
import { INFO, type InfoKey } from "./info";
import { BareCheckbox } from "../ui/checkbox";
import { Picker } from "../ui/select";
import { Pill } from "../ui/pill";
import { itemName } from "../ui/names";

/** The shared input's look at a row's height. */
const input = `${inputBase} h-7 w-full`;
const selectTrigger = `${inputBase} h-7`;

/** Saves a change to the profile, worked out from the newest one. */
export type Save = (change: (profile: Profile) => Profile) => void;

/** The profile's parts that hold settings of their own (`pet`, `safety`…). */
type Part = {
  [K in keyof Profile]: Profile[K] extends readonly unknown[]
    ? never
    : Profile[K] extends object
      ? K
      : never;
}[keyof Profile];

/** A change to settings: the new values, or worked out from the newest ones. */
export type Change<T> = Partial<T> | ((now: T) => Partial<T>);

/** Sets some of a part's settings. Each change builds on the newest profile, not a render's
 * copy, so quick edits keep each other. */
export type Setter<T> = (change: Change<T>) => void;

/** `now` with `change` made. */
export const apply = <T,>(now: T, change: Change<T>): T => ({
  ...now,
  ...(typeof change === "function" ? change(now) : change),
});

/** The setter of one part of the profile: `section(save, "pet")({ enabled: true })`. */
export const section =
  <K extends Part>(save: Save, key: K): Setter<Profile[K]> =>
  (change) =>
    save((p) => ({ ...p, [key]: apply(p[key], change) }));

/** What a setter sets. */
type Of<S> = S extends Setter<infer T> ? T : never;

/** The setter of a part within a part: `sub(section(save, "blacklight"), "map")`. Typed by
 * the setter, not its part, so a `section(..)` call inside infers. */
export function sub<S extends (change: never) => void, K extends keyof Of<S>>(
  set: S,
  key: K,
): Setter<Of<S>[K]>;
export function sub<T, K extends keyof T>(set: Setter<T>, key: K): Setter<T[K]> {
  return (change) => set((now) => ({ [key]: apply(now[key], change) }) as unknown as Partial<T>);
}

/** A row's grid: label, then the control column; one column in a narrow container. */
const rowGrid =
  "grid min-h-[38px] items-center gap-x-4 gap-y-1.5 @lg:grid-cols-[minmax(0,1fr)_15.5rem]";
const rowLabel = "min-w-0 text-fg/85";
const controls = "flex min-w-0 items-center gap-1.5";
/** Every number in a row is this wide. */
const numberWidth = "w-18";
/** And every select, but where its names need more. */
const selectWidth = "w-40";

/** A setting's text: a muted "i" after its label, the text in a tooltip on
 * hover, focus or a tap. `data-info` carries it for the settings search. */
export function Info({ k }: { k: InfoKey }) {
  return (
    <span data-info={INFO[k]} className="inline-flex shrink-0 align-middle">
      <Tooltip toggleable>
        <TooltipTrigger
          render={<button type="button" />}
          aria-label="Info"
          className="grid size-4 place-items-center rounded-full text-muted/70 outline-none hover:text-fg focus-visible:text-accent"
        >
          <InfoIcon aria-hidden="true" className="size-3.5" />
        </TooltipTrigger>
        <TooltipContent
          collisionPadding={8}
          className="max-h-(--available-height) max-w-[min(20rem,calc(100vw-1rem))] overflow-y-auto rounded-lg border border-line bg-surface px-2.5 py-2 text-xs leading-relaxed font-normal tracking-normal text-fg normal-case shadow-xl"
        >
          {INFO[k]}
        </TooltipContent>
      </Tooltip>
    </span>
  );
}

/** A row's label, with its info after it. */
function Label({ info, dim, children }: { info?: InfoKey; dim: boolean; children: ReactNode }) {
  const label = (
    <FieldLabel className={`${rowLabel} ${dim ? "text-muted" : ""}`}>{children}</FieldLabel>
  );
  if (!info) return label;
  return (
    <div className="flex min-w-0 items-center gap-1.5">
      {label}
      <Info k={info} />
    </div>
  );
}

export function Section({
  title,
  info,
  wide = false,
  children,
}: {
  title: string;
  info?: InfoKey;
  /** Past the page's usual width, where the page allows it (a table). */
  wide?: boolean;
  children: ReactNode;
}) {
  return (
    <section className={`flex flex-col gap-2 ${wide ? "wide" : ""}`}>
      <h3 className={`px-0.5 ${sectionLabel}`}>
        {title}
        {info && (
          <>
            {" "}
            <Info k={info} />
          </>
        )}
      </h3>
      <Rows>{children}</Rows>
    </section>
  );
}

/** A label inside a section, over the rows, list or table it names. An `h4`, so the settings
 * search finds it. */
export function SubLabel({
  info,
  group = false,
  children,
}: {
  info?: InfoKey;
  /** It heads a group of rows: space above. */
  group?: boolean;
  children: ReactNode;
}) {
  return (
    <h4 className={`text-xs font-medium text-muted ${group ? "mt-2" : ""}`}>
      {children}
      {info && (
        <>
          {" "}
          <Info k={info} />
        </>
      )}
    </h4>
  );
}

/** Some of a few options, each a pill turned on or off: maps to visit, say. */
export function Toggles<T extends string | number>({
  label,
  info,
  options,
  name,
  value,
  onToggle,
}: {
  label: string;
  info?: InfoKey;
  options: readonly T[];
  name: (option: T) => string;
  value: readonly T[];
  /** Turns `option` on or off: build on the newest list (`withItem(now, option, on)`). */
  onToggle: (option: T, on: boolean) => void;
}) {
  return (
    <div className="flex flex-col gap-1">
      <SubLabel info={info}>{label}</SubLabel>
      <div className="flex flex-wrap gap-1">
        {options.map((o) => (
          <Pill key={o} pressed={value.includes(o)} onPick={() => onToggle(o, !value.includes(o))}>
            {name(o)}
          </Pill>
        ))}
      </div>
    </div>
  );
}

/** A settings table, as wide as its box. Where its columns can't fit (a phone), it scrolls
 * sideways in its own box, not the page. Its cells keep a gap between them; a head's words
 * wrap. */
export function Table({
  fit = false,
  className = "",
  children,
}: {
  /** As wide as its columns, not its box. */
  fit?: boolean;
  className?: string;
  children: ReactNode;
}) {
  return (
    <div className="max-w-full overflow-x-auto">
      <table
        className={`${fit ? "" : "w-full"} text-left [&_td]:pr-2 [&_td:last-child]:pr-0 [&_th]:pr-2 [&_th]:align-bottom [&_th:last-child]:pr-0 ${className}`}
      >
        {children}
      </table>
    </div>
  );
}

/** Hides a table's cell in a narrow box (a phone), where its row shows it another way. */
export const wideOnly = "@max-lg:hidden";
/** Shows something only in a narrow box: a hidden column's value, under the row's name. */
export const narrowOnly = "@lg:hidden";

/** A settings table's head: its columns' names; those in `wide` only where there's room (their
 * cells take `wideOnly`). */
export function TableHead({ columns, wide = [] }: { columns: string[]; wide?: string[] }) {
  return (
    <thead className="text-xs text-muted">
      <tr className="border-b border-line">
        {columns.map((c) => (
          <th key={c} className={`py-1.5 font-medium ${wide.includes(c) ? wideOnly : ""}`}>
            {c}
          </th>
        ))}
      </tr>
    </thead>
  );
}

/** A number's width in a table cell: narrow in a narrow box (a phone), wider where there's
 * room. */
export const cellNumber = "w-18 @lg:w-32";
/** And a small number's (a priority, a count). */
export const cellSmall = "w-14 @lg:w-18";

/** A surface of rows: each child a row, whatever it is. A page's wrapper around rows (a
 * setting with its sub-settings, say) gives way, so its rows are the surface's too. Each row
 * draws its line above; the surface's edge hides the first one's. */
export function Rows({ children }: { children: ReactNode }) {
  return (
    <div className="@container overflow-hidden rounded-lg border border-line bg-panel">
      <div className="-mt-px flex flex-col [&_:has(>[data-row])]:contents [:is(&>*,&_:has(>[data-row])>*):not(:has(>[data-row]))]:border-t [:is(&>*,&_:has(>[data-row])>*):not(:has(>[data-row]))]:border-line/60 [:is(&>*,&_:has(>[data-row])>*):not(:has(>[data-row]))]:px-3 [:is(&>*,&_:has(>[data-row])>*):not(:has(>[data-row]))]:py-[5px]">
        {children}
      </div>
    </div>
  );
}

/** A setting's row, for a control of the page's own. */
export function Row({
  label,
  info,
  children,
  dim = false,
}: {
  label: ReactNode;
  info?: InfoKey;
  children: ReactNode;
  /** Off: the label greyed. */
  dim?: boolean;
}) {
  return (
    <Field data-row className={rowGrid}>
      <Label info={info} dim={dim}>
        {label}
      </Label>
      <div className={controls}>{children}</div>
    </Field>
  );
}

/** A number, saved when typing is done or a step key is let go. Keyed by the saved value, so
 * a change saved elsewhere shows here too. */
function Num({
  label,
  value,
  min,
  max,
  step = 1,
  disabled = false,
  className = numberWidth,
  onCommit,
}: {
  label: string;
  value: number;
  min: number;
  max: number;
  step?: number;
  disabled?: boolean;
  className?: string;
  onCommit: (value: number) => void;
}) {
  return (
    <NumberInput
      key={value}
      defaultValue={value}
      min={min}
      max={max}
      step={step}
      disabled={disabled}
      onValueCommit={(next) => {
        if (next !== null && next !== value) onCommit(next);
      }}
    >
      <NumberInputGroup className={className}>
        <NumberInputControl
          aria-label={label}
          className={`${input} tabular-nums disabled:opacity-40`}
        />
      </NumberInputGroup>
    </NumberInput>
  );
}

/** A number in a table cell, or a row of the page's own; as wide as its box. */
export function Cell({
  width = "w-full",
  ...props
}: {
  label: string;
  value: number;
  min: number;
  max: number;
  step?: number;
  disabled?: boolean;
  /** Its width class, where it isn't the cell's. */
  width?: string;
  onCommit: (value: number) => void;
}) {
  return <Num {...props} className={width} />;
}

/** A text setting, saved when left (trimmed, when `trim`). Keyed by the saved value, so a
 * change saved elsewhere shows here too. */
export function TextRow({
  label,
  info,
  value,
  trim = false,
  onCommit,
}: {
  label: string;
  info?: InfoKey;
  value: string;
  trim?: boolean;
  onCommit: (value: string) => void;
}) {
  return (
    <Row label={label} info={info}>
      <Input
        key={value}
        defaultValue={value}
        onBlur={(e) => {
          const next = trim ? e.target.value.trim() : e.target.value;
          if (next !== value) onCommit(next);
        }}
        className={input}
      />
    </Row>
  );
}

/** A number setting. */
export function NumberField({
  label,
  info,
  value,
  min,
  max,
  step = 1,
  unit,
  onCommit,
}: {
  label: string;
  value: number;
  min: number;
  max: number;
  step?: number;
  /** Shown after the number: `%`. */
  unit?: string;
  info?: InfoKey;
  onCommit: (value: number) => void;
}) {
  return (
    <Row label={label} info={info}>
      <Num label={label} value={value} min={min} max={max} step={step} onCommit={onCommit} />
      {unit && <span className="text-muted">{unit}</span>}
    </Row>
  );
}

/** A yes/no setting: its box in the control column. */
export function Checkbox({
  checked,
  info,
  onChange,
  children,
}: {
  checked: boolean;
  info?: InfoKey;
  onChange: (checked: boolean) => void;
  children: ReactNode;
}) {
  return (
    <Field data-row className={`${rowGrid} grid-cols-[minmax(0,1fr)_auto]`}>
      <Label info={info} dim={false}>
        {children}
      </Label>
      <div className={controls}>
        <BareCheckbox checked={checked} onChange={onChange} />
      </div>
    </Field>
  );
}

/** A yes/no setting with its number: the number greyed while the box is off. */
export function CheckNumber({
  label,
  info,
  checked,
  onCheck,
  value,
  min,
  max,
  step = 1,
  unit,
  onCommit,
}: {
  label: string;
  checked: boolean;
  onCheck: (checked: boolean) => void;
  value: number;
  min: number;
  max: number;
  step?: number;
  unit?: string;
  info?: InfoKey;
  onCommit: (value: number) => void;
}) {
  return (
    <Field data-row className={rowGrid}>
      <Label info={info} dim={!checked}>
        {label}
      </Label>
      <div className={controls}>
        <BareCheckbox checked={checked} onChange={onCheck} />
        <span className="w-1" />
        <Num
          label={`${label}: number`}
          value={value}
          min={min}
          max={max}
          step={step}
          disabled={!checked}
          onCommit={onCommit}
        />
        {unit && <span className="text-muted">{unit}</span>}
      </div>
    </Field>
  );
}

/** An item's icon, as the game shows it. */
const itemOptionIcon = (id: string) => <GameIcon icon={itemIcon(id)} px={18} />;

/** A choice of one option: from `options`, named by `name`, or from a record of `names` in
 * its order. */
export function Choice<T extends string | number>({
  label,
  info,
  value,
  options,
  none,
  names,
  name,
  renderIcon,
  compact = false,
  width,
  onChange,
}: {
  label: string;
  value: T | null;
  /** Without them, the keys of `names`. */
  options?: readonly T[];
  /** The label of "none", if it's allowed. */
  none?: string;
  /** The options' names, in their order. */
  names?: Record<T, string>;
  /** Without it or `names`, the options are loot ids: their short names, with the game's icons. */
  name?: (option: T) => string;
  /** An icon before each option's name, and the chosen one's in the select. */
  renderIcon?: (option: T) => ReactNode;
  /** The select alone, for a table cell. */
  compact?: boolean;
  /** The trigger's width class, for names longer than a number's field. */
  width?: string;
  info?: InfoKey;
  onChange: (value: T | null) => void;
}) {
  const named = name ?? (names && ((o: T) => names[o]));
  const select = (
    <Picker
      label={label}
      value={value}
      options={options ?? (names ? (Object.keys(names) as T[]) : [])}
      name={named ?? ((o) => itemName(String(o)))}
      renderIcon={renderIcon ?? (named ? undefined : (o) => itemOptionIcon(String(o)))}
      none={none}
      className={`${selectTrigger} max-w-full min-w-0 ${width ?? (compact ? "w-28" : selectWidth)}`}
      onChange={onChange}
    />
  );
  if (compact) return select;
  return (
    <Row label={label} info={info}>
      {select}
    </Row>
  );
}

/** A record's keys, typed as its keys. */
export const keys = <T extends string>(record: Record<T, unknown>) => Object.keys(record) as T[];

const formationIcon = (formation: Formation) => <FormationIcon formation={formation} />;

/** A ship config, 1 or 2, and a drone formation. */
export function ShipModeField({
  label,
  info,
  value,
  onChange,
}: {
  label: string;
  info?: InfoKey;
  value: ShipMode;
  onChange: (value: ShipMode) => void;
}) {
  return (
    <Row label={label} info={info}>
      <SegmentedControl
        aria-label={`${label}: ship config`}
        value={String(value.config)}
        onValueChange={(config) => onChange({ ...value, config: Number(config) })}
        className="flex h-7 shrink-0 items-center rounded-md border border-line bg-bg p-0.5"
      >
        {["1", "2"].map((config) => (
          <SegmentedControlItem
            key={config}
            value={config}
            className="h-full w-6 rounded text-[13px] text-muted data-checked:bg-accent data-checked:text-white"
          >
            {config}
          </SegmentedControlItem>
        ))}
      </SegmentedControl>
      <Picker
        label={`${label}: formation`}
        value={value.formation}
        options={FORMATIONS}
        name={formationName}
        renderIcon={formationIcon}
        none="None"
        className={`${selectTrigger} max-w-48 flex-1`}
        onChange={(formation) => onChange({ ...value, formation })}
      />
    </Row>
  );
}
