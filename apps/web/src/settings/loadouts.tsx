// The Loadouts page: the fleet's templates, shared by every account, a profile's Auto Loadout
// picking one. A config's rows are filled in order, each getting what the rows before it left: the
// rows naming items first, then the best, the drones' before the ship's before the P.E.T.'s, the
// extras last; else top to bottom. Items rank for the template's context (else the running
// module's): which rolls count, a laser's damage.

import {
  Autocomplete,
  AutocompleteContent,
  AutocompleteInput,
  AutocompleteItem,
  AutocompleteList,
} from "@ui-sdk/react/autocomplete";
import { Button as BaseButton } from "@ui-sdk/react/button";
import { Input } from "@ui-sdk/react/input";
import { Radio, RadioGroup, RadioIndicator } from "@ui-sdk/react/radio";
import { SegmentedControl, SegmentedControlItem } from "@ui-sdk/react/segmented-control";
import { ChevronDownIcon, ChevronUpIcon, PlusIcon, XIcon } from "lucide-react";
import { useState, type ReactNode } from "react";
import { confirmDelete } from "../accounts/actions";
import { call, useClient, useAccounts, useCatalogue } from "../client";
import type { LoadoutContext } from "../generated/LoadoutContext";
import type { LoadoutCount } from "../generated/LoadoutCount";
import type { LoadoutItem } from "../generated/LoadoutItem";
import type { LoadoutPlace } from "../generated/LoadoutPlace";
import type { LoadoutPreview } from "../generated/LoadoutPreview";
import type { LoadoutRow } from "../generated/LoadoutRow";
import type { LoadoutStat } from "../generated/LoadoutStat";
import type { LoadoutTemplate } from "../generated/LoadoutTemplate";
import { Button } from "../ui/button";
import { GameIcon, itemIcon } from "../ui/game-icon";
import { inputBase, popup, popupItem, sectionLabel } from "../ui/styles";
import { useLatestSave } from "../ui/latest-save";
import { Cell, Choice, keys, Table } from "./fields";
import { attempt } from "../ui/attempt";
import { itemName, shipName } from "../ui/names";
import { useCall } from "../ui/call";
import { freeName } from "./library-bar";

const PLACES: Record<LoadoutPlace, string> = { ship: "Ship", drones: "Drones", pet: "P.E.T." };

/** Each place's slot rows (their `slotSet` tokens), in the order the game fills them. */
const ROWS: Record<LoadoutPlace, Record<string, string>> = {
  ship: {
    lasers: "Lasers",
    generators: "Generators",
    ship_upgrades: "Upgrades",
    heavy_guns: "Heavy guns",
    cannons: "Cannons",
    cannon_shields: "Cannon shields",
    extras: "Extras",
    drives: "Drives",
    lenses: "Lenses",
    QuantumFluidCore: "QFC",
  },
  drones: { default: "Slots", design: "Design" },
  pet: {
    lasers: "Lasers",
    generators: "Generators",
    gears: "Gears",
    protocols: "Protocols",
    heat: "Heat",
  },
};

const STATS: Record<LoadoutStat, string> = {
  damage: "damage",
  shield: "shield",
  speed: "speed",
  launcher: "launcher",
};

/** What a template ranks for. */
export const CONTEXTS: Record<LoadoutContext, string> = {
  npcOpen: "Open maps",
  npcBlacklight: "Blacklight",
  gate: "Gates",
  boss: "Boss",
  pvp: "PvP",
  mimesis: "Mimesis",
};

/** A new modules row: the families, one per colour. */
const MODULES_ASK: LoadoutRow["asks"] = {
  type: "Modules",
  families: ["DMG", "HP", "SHD", "SPC(pen)"],
  secondary: null,
};

/** A module family's colour (`DMG(npc)`: DMG); `ANY(…)` takes every colour. */
const colour = (family: string) => family.split("(")[0] ?? family;

/** The QFC row: planned and shown, never sent (its slot is unseen on the wire). */
const isQfc = (place: LoadoutPlace, token: string) =>
  place === "ship" && token === "QuantumFluidCore";

/** The ship's modules row, the only one asking for modules. */
const isModules = (place: LoadoutPlace, token: string) =>
  place === "ship" && token === "ship_upgrades";

/** On the extras row: the best slot CPU owned. */
const SLOT_CPU_ANY = "equipment_extra_cpu_sle-*";

/** An item's short name; the wildcards as what they mean. */
const itemLabel = (loot: string) =>
  loot === SLOT_CPU_ANY ? "Best slot CPU" : loot === "*" ? "Any" : itemName(loot);

/** An item's conditions, short: "with cannons", "unless RG-SL + AGS-X", its rolls. */
function condition(item: LoadoutItem) {
  const parts = [];
  if (item.needsRow) parts.push(`with ${ROWS.ship[item.needsRow]?.toLowerCase() ?? item.needsRow}`);
  if (item.skipWith.length > 0) parts.push(`unless ${item.skipWith.map(itemName).join(" + ")}`);
  if (item.rolls.length > 0) parts.push(item.rolls.join(" › "));
  return parts.join(", ");
}

const countName = (count: LoadoutCount) => (count.type === "Exactly" ? String(count.n) : "Fill");

async function remove(name: string) {
  const detail = "Profiles on it are left with the server-saved profile. This can't be undone.";
  if (!(await confirmDelete({ name, detail }))) return;
  await attempt(`Couldn't delete ${name}`, () => call({ type: "DeleteLoadout", name }));
}

const heading = `px-2 pb-1 ${sectionLabel}`;
const entry =
  "flex w-full flex-col items-start rounded-md px-2 py-1.5 text-left hover:bg-hover aria-[current=true]:bg-active";
const segments = "flex w-fit rounded-md border border-line bg-bg p-0.5";
const segment =
  "h-6 rounded px-2.5 text-[13px] text-muted data-checked:bg-accent data-checked:text-white";

/** The recommended templates' names start with this. */
const STOCK_PREFIX = "Recommended · ";

export function LoadoutsPage({ accountId }: { accountId: string | undefined }) {
  const loadouts = useClient((s) => s.loadouts);
  const loadoutCatalogue = useCatalogue();
  const stock = loadoutCatalogue.stock;
  const all = [...loadouts, ...stock];
  const [picked, setPicked] = useState<string | null>(null);
  // Whose items the preview uses: the window's account to begin with.
  const [viewer, setViewer] = useState(accountId);
  // The editor starts over (on config 1) when another template is opened, not on a rename.
  const [opened, setOpened] = useState(0);
  const open = all.find((t) => t.name === picked) ?? all[0];
  const readOnly = open !== undefined && stock.includes(open);

  // Keyed by the name picked: after a rename, the new name is picked before the server has it.
  const sent = useLatestSave<LoadoutTemplate>();

  function pick(name: string) {
    setPicked(name);
    setOpened((n) => n + 1);
  }

  function save(change: (template: LoadoutTemplate) => LoadoutTemplate) {
    if (!open) return;
    const base = sent.newest(picked ?? open.name, open);
    const next = change(base);
    setPicked(next.name);
    let saved = false;
    void sent
      .send(next.name, next, () =>
        attempt("Couldn't save the template", async () => {
          await call({ type: "UpdateLoadout", name: base.name, template: next });
          saved = true;
        }),
      )
      .finally(() => {
        if (!saved) setPicked(base.name);
      });
  }

  async function create(template: LoadoutTemplate) {
    await attempt("Couldn't create the template", async () => {
      await call({ type: "CreateLoadout", template });
      pick(template.name);
    });
  }

  return (
    // Narrow (a phone), the list is a select over the editor.
    <div className="grid min-h-[28rem] overflow-hidden rounded-lg border border-line @2xl:grid-cols-[12rem_1fr]">
      <div className="flex flex-col gap-0.5 border-line bg-panel p-2 @max-2xl:border-b @2xl:border-r">
        <div className="@2xl:hidden">
          <Choice
            label="Template"
            compact
            width="w-full"
            value={open?.name ?? null}
            options={all.map((t) => t.name)}
            name={(n) => n.replace(STOCK_PREFIX, "")}
            onChange={(n) => n && pick(n)}
          />
        </div>
        <div className="@max-2xl:hidden @2xl:contents">
          <span className={heading}>Templates</span>
          {loadouts.map((t) => (
            <BaseButton
              key={t.name}
              aria-current={t.name === open?.name}
              onClick={() => pick(t.name)}
              className={entry}
            >
              <span className="w-full truncate">{t.name}</span>
              <span className="text-xs text-muted">{t.hull ? shipName(t.hull) : "Any hull"}</span>
            </BaseButton>
          ))}
          {stock.length > 0 && <span className={`${heading} pt-3`}>Recommended</span>}
          {stock.map((t) => (
            <BaseButton
              key={t.name}
              aria-current={t.name === open?.name}
              onClick={() => pick(t.name)}
              className={entry}
              title={t.name}
            >
              <span className="w-full truncate">{t.name.replace(STOCK_PREFIX, "")}</span>
            </BaseButton>
          ))}
        </div>
        <div className="mt-auto flex gap-1 pt-2 @max-2xl:flex-wrap @2xl:flex-col @2xl:pt-3">
          <Button
            onClick={() =>
              create({
                name: freeName(
                  all.map((t) => t.name),
                  "New template",
                ),
                hull: null,
                context: null,
                configs: [[], []],
              })
            }
          >
            <PlusIcon aria-hidden="true" />
            New
          </Button>
          <Button
            disabled={!accountId}
            onClick={() =>
              accountId &&
              attempt("Couldn't capture the fit", async () => {
                const { name } = await call({ type: "CaptureLoadout", id: accountId });
                pick(name);
              })
            }
          >
            Capture current ship
          </Button>
        </div>
      </div>
      {open ? (
        <Editor
          key={opened}
          template={open}
          viewer={viewer}
          onViewer={setViewer}
          readOnly={readOnly}
          save={save}
          onDuplicate={() =>
            create({
              ...open,
              name: freeName(
                all.map((t) => t.name),
                readOnly ? open.name.replace(STOCK_PREFIX, "") : `${open.name} copy`,
              ),
            })
          }
          onDelete={() => remove(open.name)}
        />
      ) : (
        <p className="p-4 text-muted">No templates.</p>
      )}
    </div>
  );
}

/** What `template` would give account `id` now, asked again when either changes; null: its fit
 * isn't known yet, undefined: not asked. */
function usePreview(id: string | undefined, template: LoadoutTemplate) {
  // The template by its content: the library sends every template anew on any change.
  const json = JSON.stringify(template);
  const { data, error } = useCall(
    () =>
      id
        ? call({ type: "PreviewLoadout", id, template: JSON.parse(json) as LoadoutTemplate }).then(
            (reply) => reply.preview,
          )
        : undefined,
    [id, json],
  );
  // Until the new one comes, the last one.
  return id ? (error === undefined ? data : null) : undefined;
}

function Editor({
  template,
  readOnly,
  viewer,
  onViewer,
  save,
  onDuplicate,
  onDelete,
}: {
  template: LoadoutTemplate;
  /** A recommended one: seen, duplicated, not changed. */
  readOnly: boolean;
  viewer: string | undefined;
  onViewer: (id: string) => void;
  save: (change: (template: LoadoutTemplate) => LoadoutTemplate) => void;
  onDuplicate: () => Promise<void>;
  onDelete: () => Promise<void>;
}) {
  const loadoutCatalogue = useCatalogue();
  const accounts = useAccounts();
  const [config, setConfig] = useState(0);
  const playing = accounts.filter((a) => a.game !== undefined);
  const shown = playing.find((a) => a.id === viewer) ?? playing[0];
  const preview = usePreview(shown?.id, template);
  const gets = preview?.rows[config] ?? [];
  /** The row being edited: its index, or the end for a new one. */
  const [editing, setEditing] = useState<number | null>(null);
  const rows = template.configs[config] ?? [];
  const hulls = loadoutCatalogue.hulls.includes(template.hull ?? "")
    ? loadoutCatalogue.hulls
    : [...(template.hull ? [template.hull] : []), ...loadoutCatalogue.hulls];

  const setRows = (change: (rows: LoadoutRow[]) => LoadoutRow[]) =>
    save((t) => {
      const configs: [LoadoutRow[], LoadoutRow[]] = [t.configs[0], t.configs[1]];
      configs[config] = change(configs[config] ?? []);
      return { ...t, configs };
    });

  function move(from: number, to: number) {
    if (to < 0 || to >= rows.length) return;
    setRows((list) => {
      const next = [...list];
      const [row] = next.splice(from, 1);
      if (row) next.splice(to, 0, row);
      return next;
    });
  }

  function rename(value: string) {
    const name = value.trim();
    if (name && name !== template.name) save((t) => ({ ...t, name }));
  }

  return (
    <div className="flex min-w-0 flex-col gap-3 p-3">
      <div className="flex flex-wrap items-center gap-2">
        {readOnly ? (
          <span className="font-medium">
            {template.name}{" "}
            <span className="ml-1 text-xs text-muted">
              Any hull · {template.context ? CONTEXTS[template.context] : "Module's"}
            </span>
          </span>
        ) : (
          <>
            <div className="w-52">
              <Input
                aria-label="Template name"
                defaultValue={template.name}
                onBlur={(e) => rename(e.currentTarget.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") rename(e.currentTarget.value);
                }}
                className={`${inputBase} h-7 w-full`}
              />
            </div>
            <Choice
              compact
              label="Hull"
              width="w-36"
              value={template.hull}
              options={hulls}
              none="Any hull"
              name={shipName}
              onChange={(hull) => save((t) => ({ ...t, hull }))}
            />
            <Choice
              compact
              label="Context"
              width="w-32"
              value={template.context}
              options={keys(CONTEXTS)}
              none="Module's"
              name={(c) => CONTEXTS[c]}
              onChange={(context) => save((t) => ({ ...t, context: context }))}
            />
          </>
        )}
        <SegmentedControl
          aria-label="Config"
          value={String(config)}
          onValueChange={(next) => {
            setConfig(Number(next));
            setEditing(null);
          }}
          className={`${segments} ml-auto`}
        >
          {[0, 1].map((c) => (
            <SegmentedControlItem key={c} value={String(c)} className={segment}>
              Config {c + 1}
            </SegmentedControlItem>
          ))}
        </SegmentedControl>
        <Button variant="ghost" onClick={onDuplicate}>
          Duplicate
        </Button>
        {!readOnly && (
          <Button variant="ghost" onClick={onDelete}>
            Delete
          </Button>
        )}
      </div>

      {shown && (
        <div className="flex items-center gap-2 text-xs text-muted">
          <span className="min-w-0 flex-1 truncate">
            {preview === null
              ? `${shown.name}'s fit isn't known yet: it shows once docked.`
              : preview && template.hull && template.hull !== preview.ship
                ? `For a ${shipName(template.hull)}: ${shown.name} flies a ${shipName(preview.ship)}, it's left as it is.`
                : ""}
          </span>
          Preview with
          <Choice
            compact
            label="Preview with"
            width="w-36"
            value={shown.id}
            options={playing.map((a) => a.id)}
            name={(id) => playing.find((a) => a.id === id)?.name ?? id}
            onChange={(id) => id && onViewer(id)}
          />
        </div>
      )}

      <Table>
        <thead className="text-xs text-muted">
          <tr className="border-b border-line">
            {!readOnly && <th className="w-14 py-1.5 font-medium" />}
            <th className="w-6 py-1.5 font-medium">#</th>
            <th className="py-1.5 font-medium">Where</th>
            <th className="py-1.5 font-medium">Row</th>
            <th className="py-1.5 font-medium">Asks for</th>
            <th className="py-1.5 font-medium">Count</th>
            {shown && <th className="py-1.5 font-medium">Gets now</th>}
            {!readOnly && <th className="w-8 py-1.5 font-medium" />}
          </tr>
        </thead>
        <tbody>
          {rows.map((row, i) => (
            <tr
              key={i}
              onClick={() => !readOnly && setEditing(i)}
              aria-selected={editing === i}
              className={`cursor-default border-b border-line/60 aria-selected:bg-active ${readOnly ? "" : "hover:bg-hover"}`}
            >
              {!readOnly && (
                <td className="py-1" onClick={(e) => e.stopPropagation()}>
                  <div className="flex">
                    <IconButton label="Up" disabled={i === 0} onClick={() => move(i, i - 1)}>
                      <ChevronUpIcon aria-hidden="true" />
                    </IconButton>
                    <IconButton
                      label="Down"
                      disabled={i === rows.length - 1}
                      onClick={() => move(i, i + 1)}
                    >
                      <ChevronDownIcon aria-hidden="true" />
                    </IconButton>
                  </div>
                </td>
              )}
              <td className="py-1 text-muted tabular-nums">{i + 1}</td>
              <td className="py-1">{PLACES[row.place]}</td>
              <td className="py-1">
                {ROWS[row.place][row.row] ?? row.row}
                {isQfc(row.place, row.row) && (
                  <span className="ml-1.5 text-xs text-muted">not sent</span>
                )}
              </td>
              <td className="py-1">
                <Asks row={row} />
              </td>
              <td className="py-1">{countName(row.count)}</td>
              {shown && (
                <td className="py-1">
                  <Gets pick={preview ? gets[i] : undefined} />
                </td>
              )}
              {!readOnly && (
                <td className="py-1" onClick={(e) => e.stopPropagation()}>
                  <IconButton
                    label="Remove"
                    onClick={() => {
                      setEditing(null);
                      setRows((list) => list.filter((_, j) => j !== i));
                    }}
                  >
                    <XIcon aria-hidden="true" />
                  </IconButton>
                </td>
              )}
            </tr>
          ))}
        </tbody>
      </Table>

      {readOnly ? null : editing === null ? (
        <Button className="w-fit" onClick={() => setEditing(rows.length)}>
          <PlusIcon aria-hidden="true" />
          Add row
        </Button>
      ) : (
        <RowEditor
          key={`${config}-${editing}`}
          row={
            rows[editing] ?? {
              place: "ship",
              row: "lasers",
              asks: { type: "Best", stat: "damage" },
              count: { type: "Fill" },
            }
          }
          onCancel={() => setEditing(null)}
          onSave={(row) => {
            setRows((list) => {
              const next = [...list];
              next[Math.min(editing, next.length)] = row;
              return next;
            });
            setEditing(null);
          }}
        />
      )}
    </div>
  );
}

/** What a row gets: "8× LF-4 · 6× LF-3", green when it's all there, else what's empty. */
function Gets({ pick }: { pick: LoadoutPreview["rows"][0][0] | undefined }) {
  if (!pick || (pick.items.length === 0 && pick.short === 0))
    return <span className="text-muted">–</span>;
  const items = pick.items
    .map((p) => `${p.n}× ${itemLabel(p.loot)}${p.rolls ? ` (${p.rolls})` : ""}`)
    .join(" · ");
  if (pick.short === 0) return <span className="text-ok">{items}</span>;
  return (
    <span>
      {items}
      <span className="text-warn">
        {items && " · "}
        {pick.short} empty
      </span>
    </span>
  );
}

/** A row's ask, as chips: "Best damage", or its items. */
function Asks({ row }: { row: LoadoutRow }) {
  const chip = "mr-1 inline-block rounded bg-hover px-1.5 text-xs";
  if (row.asks.type === "Best") return <span className={chip}>Best {STATS[row.asks.stat]}</span>;
  if (row.asks.type === "Modules")
    return (
      <span className={chip}>
        Modules: {row.asks.families.join(" › ")}
        {row.asks.secondary && ` · ${row.asks.secondary}`}
      </span>
    );
  const items = row.asks.items;
  return (
    <>
      {items.slice(0, 3).map((item, i) => (
        <span key={i} className={chip} title={item.loot}>
          {item.count === null ? "" : `${item.count}× `}
          {itemLabel(item.loot)}
        </span>
      ))}
      {items.length > 3 && <span className={chip}>+{items.length - 3}</span>}
    </>
  );
}

function IconButton({
  label,
  disabled = false,
  onClick,
  children,
}: {
  label: string;
  disabled?: boolean;
  onClick: () => void;
  children: ReactNode;
}) {
  return (
    <BaseButton
      aria-label={label}
      disabled={disabled}
      onClick={onClick}
      className="grid size-6 place-items-center rounded text-muted hover:bg-hover hover:text-fg disabled:opacity-30 [&_svg]:size-3.5"
    >
      {children}
    </BaseButton>
  );
}

function Line({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="flex items-start gap-3">
      <span className="w-16 shrink-0 pt-1 text-xs text-muted">{label}</span>
      {children}
    </div>
  );
}

function RowEditor({
  row,
  onSave,
  onCancel,
}: {
  row: LoadoutRow;
  onSave: (row: LoadoutRow) => void;
  onCancel: () => void;
}) {
  const loadouts = useClient((s) => s.loadouts);
  const loadoutCatalogue = useCatalogue();
  const [draft, setDraft] = useState(row);
  const [adding, setAdding] = useState("");
  const set = (change: Partial<LoadoutRow>) => setDraft((d) => ({ ...d, ...change }));
  const items = draft.asks.type === "Items" ? draft.asks.items : [];
  const setItems = (next: LoadoutItem[]) => set({ asks: { type: "Items", items: next } });
  /** What "the best" can be for a row. */
  const bestFor = (place: LoadoutPlace, token: string) =>
    loadoutCatalogue.best.find((b) => b.place === place && b.row === token)?.stats ?? [];
  const stats = bestFor(draft.place, draft.row);
  const modules = isModules(draft.place, draft.row);
  const families = draft.asks.type === "Modules" ? draft.asks.families : [];
  const secondary = draft.asks.type === "Modules" ? draft.asks.secondary : null;
  const setFamilies = (next: string[]) =>
    set({ asks: { type: "Modules", families: next, secondary } });
  // A family to add: of a colour not listed yet (`ANY(…)` only first).
  const addable = loadoutCatalogue.families.filter(
    (f) =>
      !families.some((g) => colour(g) === colour(f)) &&
      (colour(f) !== "ANY" || families.length === 0),
  );
  /** Another row: its ask kept if it can be there, else modules or the first best it has, else
   * items. */
  function setRow(place: LoadoutPlace, token: string) {
    const can = bestFor(place, token);
    const keep =
      draft.asks.type === "Items" ||
      (draft.asks.type === "Best" && can.includes(draft.asks.stat)) ||
      (draft.asks.type === "Modules" && isModules(place, token));
    const asks: LoadoutRow["asks"] = keep
      ? draft.asks
      : isModules(place, token)
        ? MODULES_ASK
        : can[0]
          ? { type: "Best", stat: can[0] }
          : { type: "Items", items: [] };
    set({ place, row: token, asks });
  }

  function moveFamily(from: number, to: number) {
    if (to < 0 || to >= families.length) return;
    const next = [...families];
    const [family] = next.splice(from, 1);
    if (family) next.splice(to, 0, family);
    setFamilies(next);
  }
  // Suggestions: the catalogue's items, the CPUs, and any a template names.
  const known = [
    ...new Set([
      ...loadoutCatalogue.items,
      ...loadoutCatalogue.cpus.map((i) => i.loot).filter((l) => l !== SLOT_CPU_ANY),
      ...[...loadouts, ...loadoutCatalogue.stock]
        .flatMap((t) =>
          t.configs.flat().flatMap((r) => (r.asks.type === "Items" ? r.asks.items : [])),
        )
        .map((i) => i.loot),
    ]),
  ].toSorted();

  function add() {
    const typed = adding.trim();
    if (!typed) return;
    // A short name typed (`lf-4`): the item it's short for.
    const loot =
      known.find((l) => l === typed) ??
      known.find((l) => itemName(l) === typed.toUpperCase()) ??
      typed;
    setItems([...items, { loot, count: null, needsRow: null, skipWith: [], rolls: [] }]);
    setAdding("");
  }

  function moveItem(from: number, to: number) {
    if (to < 0 || to >= items.length) return;
    const next = [...items];
    const [item] = next.splice(from, 1);
    if (item) next.splice(to, 0, item);
    setItems(next);
  }

  return (
    <div className="flex max-w-xl flex-col gap-2.5 rounded-lg border border-line bg-panel p-3">
      <Line label="Where">
        <SegmentedControl
          aria-label="Where"
          value={draft.place}
          onValueChange={(next) => {
            const place = next as LoadoutPlace;
            const rows = ROWS[place];
            setRow(place, draft.row in rows ? draft.row : (Object.keys(rows)[0] ?? ""));
          }}
          className={segments}
        >
          {Object.entries(PLACES).map(([place, label]) => (
            <SegmentedControlItem key={place} value={place} className={segment}>
              {label}
            </SegmentedControlItem>
          ))}
        </SegmentedControl>
      </Line>
      <Line label="Row">
        <Choice
          compact
          label="Row"
          width="w-36"
          value={draft.row}
          options={Object.keys(ROWS[draft.place])}
          name={(r) => ROWS[draft.place][r] ?? r}
          onChange={(r) => r && setRow(draft.place, r)}
        />
      </Line>
      <Line label="Asks for">
        <RadioGroup
          aria-label="Asks for"
          value={draft.asks.type}
          onValueChange={(next) =>
            set({
              asks:
                next === "Best" && stats[0]
                  ? { type: "Best", stat: stats[0] }
                  : next === "Modules"
                    ? MODULES_ASK
                    : { type: "Items", items: [] },
            })
          }
          className="flex flex-col gap-1.5"
        >
          {modules && (
            <label className="flex items-center gap-2">
              <Radio value="Modules" className={radio}>
                <RadioIndicator className="size-1.5 rounded-full bg-white" />
              </Radio>
              One per colour, by these families
            </label>
          )}
          {stats.length > 0 && (
            <label className="flex items-center gap-2">
              <Radio value="Best" className={radio}>
                <RadioIndicator className="size-1.5 rounded-full bg-white" />
              </Radio>
              The best
              {draft.asks.type === "Best" && (
                <Choice
                  compact
                  label="The best at"
                  width="w-28"
                  value={draft.asks.stat}
                  options={stats}
                  name={(s) => STATS[s]}
                  onChange={(stat) => stat && set({ asks: { type: "Best", stat: stat } })}
                />
              )}
            </label>
          )}
          <label className="flex items-center gap-2">
            <Radio value="Items" className={radio}>
              <RadioIndicator className="size-1.5 rounded-full bg-white" />
            </Radio>
            These items, in this order
          </label>
        </RadioGroup>
      </Line>
      {draft.asks.type === "Modules" && (
        <Line label="">
          <div className="flex w-72 flex-col gap-1">
            {families.map((family, i) => (
              <div
                key={family}
                className="flex items-center gap-1 rounded-md border border-line px-1.5 py-0.5"
              >
                <span className="flex-1">{family}</span>
                <IconButton label="Up" disabled={i === 0} onClick={() => moveFamily(i, i - 1)}>
                  <ChevronUpIcon aria-hidden="true" />
                </IconButton>
                <IconButton
                  label="Down"
                  disabled={i === families.length - 1}
                  onClick={() => moveFamily(i, i + 1)}
                >
                  <ChevronDownIcon aria-hidden="true" />
                </IconButton>
                <IconButton
                  label="Remove"
                  onClick={() => setFamilies(families.filter((_, j) => j !== i))}
                >
                  <XIcon aria-hidden="true" />
                </IconButton>
              </div>
            ))}
            {addable.length > 0 && (
              <Choice
                compact
                label="Add family"
                width="w-44"
                value={null}
                options={addable}
                none="Add family…"
                name={(f) => f}
                onChange={(f) => f && setFamilies([...families, f])}
              />
            )}
            <div className="flex items-center gap-2 pt-1 text-xs text-muted">
              Values
              <Choice
                compact
                label="Values"
                width="w-32"
                value={secondary}
                options={loadoutCatalogue.secondaries}
                none="Own rolls"
                name={(v) => v}
                onChange={(v) => set({ asks: { type: "Modules", families, secondary: v } })}
              />
            </div>
          </div>
        </Line>
      )}
      {draft.asks.type === "Items" && (
        <Line label="">
          <div className="flex w-72 flex-col gap-1">
            {items.map((item, i) => (
              <div
                key={`${i}-${item.loot}`}
                className="flex items-center gap-1 rounded-md border border-line px-1.5 py-0.5"
              >
                {!item.loot.includes("*") && <GameIcon icon={itemIcon(item.loot)} px={18} />}
                <span className="flex-1 truncate" title={item.loot}>
                  {itemLabel(item.loot)}
                  {condition(item) && (
                    <span className="ml-1.5 text-xs text-muted">{condition(item)}</span>
                  )}
                </span>
                {isQfc(draft.place, draft.row) && (
                  <Input
                    aria-label={`${itemLabel(item.loot)} rolls`}
                    placeholder="Rolls"
                    title="Rolls wanted, best first: DAMAGE|DMG_NPC, HITPOINTS"
                    defaultValue={item.rolls.join(", ")}
                    className={`${inputBase} h-6 w-36`}
                    onBlur={(e) => {
                      const rolls = e.currentTarget.value
                        .split(",")
                        .map((r) => r.trim().toUpperCase())
                        .filter(Boolean);
                      setItems(items.map((it, j) => (j === i ? { ...it, rolls } : it)));
                    }}
                  />
                )}
                <Input
                  type="number"
                  aria-label={`${itemName(item.loot)} count`}
                  min={1}
                  max={100}
                  placeholder="Fill"
                  defaultValue={String(item.count ?? "")}
                  className={`${inputBase} h-6 w-16`}
                  onBlur={(e) => {
                    const typed = e.currentTarget.value.trim();
                    const n = Math.min(100, Math.max(1, Math.trunc(Number(typed))));
                    const count = typed === "" || !Number.isFinite(n) ? null : n;
                    setItems(items.map((it, j) => (j === i ? { ...it, count } : it)));
                  }}
                />
                <IconButton label="Up" disabled={i === 0} onClick={() => moveItem(i, i - 1)}>
                  <ChevronUpIcon aria-hidden="true" />
                </IconButton>
                <IconButton
                  label="Down"
                  disabled={i === items.length - 1}
                  onClick={() => moveItem(i, i + 1)}
                >
                  <ChevronDownIcon aria-hidden="true" />
                </IconButton>
                <IconButton
                  label="Remove"
                  onClick={() => setItems(items.filter((_, j) => j !== i))}
                >
                  <XIcon aria-hidden="true" />
                </IconButton>
              </div>
            ))}
            <div className="flex gap-1">
              <Autocomplete value={adding} onValueChange={setAdding} onSubmit={add}>
                <AutocompleteInput
                  aria-label="Add item"
                  placeholder="Add item…"
                  className={`${inputBase} h-7 w-full`}
                />
                <AutocompleteContent
                  className={`${popup} max-h-[min(16rem,var(--available-height))] w-max min-w-(--anchor-width) max-w-[min(28rem,var(--available-width))] overflow-y-auto`}
                >
                  <AutocompleteList>
                    {known.map((loot) => (
                      <AutocompleteItem
                        key={loot}
                        value={loot}
                        keywords={[itemName(loot)]}
                        className={popupItem}
                      >
                        <span className="shrink-0 whitespace-nowrap">{itemName(loot)}</span>
                        <span className="min-w-0 truncate text-xs text-muted">{loot}</span>
                      </AutocompleteItem>
                    ))}
                  </AutocompleteList>
                </AutocompleteContent>
              </Autocomplete>
              <Button disabled={!adding.trim()} onClick={add}>
                Add
              </Button>
            </div>
            {draft.place === "ship" && draft.row === "extras" && (
              <Button
                className="w-fit"
                onClick={() =>
                  setItems([
                    ...items,
                    ...loadoutCatalogue.cpus.filter((c) => !items.some((i) => i.loot === c.loot)),
                  ])
                }
              >
                Useful CPUs
              </Button>
            )}
          </div>
        </Line>
      )}
      <Line label="Count">
        <div className="flex items-center gap-2">
          <SegmentedControl
            aria-label="Count"
            value={draft.count.type}
            onValueChange={(next) =>
              set({
                count: next === "Exactly" ? { type: "Exactly", n: 1 } : { type: "Fill" },
              })
            }
            className={segments}
          >
            <SegmentedControlItem value="Fill" className={segment}>
              Fill
            </SegmentedControlItem>
            <SegmentedControlItem value="Exactly" className={segment}>
              Exactly
            </SegmentedControlItem>
          </SegmentedControl>
          {draft.count.type === "Exactly" && (
            <div className="w-20">
              <Cell
                label="Exactly"
                value={draft.count.n}
                min={1}
                max={100}
                onCommit={(n) => set({ count: { type: "Exactly", n } })}
              />
            </div>
          )}
        </div>
      </Line>
      <div className="flex justify-end gap-2">
        <Button variant="ghost" onClick={onCancel}>
          Cancel
        </Button>
        <Button variant="primary" onClick={() => onSave(draft)}>
          Save row
        </Button>
      </div>
    </div>
  );
}

const radio =
  "grid size-3.5 place-items-center rounded-full border border-line bg-bg data-checked:border-accent data-checked:bg-accent";
