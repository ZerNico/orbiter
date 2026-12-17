// The NPC Killer page: the default ammo, the RSB-75 and SAB-50 groups (collapsed while off), the
// NPC table (a row's overrides in a dialog) and the orbit settings.

import {
  Dialog,
  DialogBackdrop,
  DialogClose,
  DialogContent,
  DialogTrigger,
} from "@ui-sdk/react/dialog";
import { PencilIcon } from "lucide-react";
import { useState } from "react";
import type { DragSpot } from "../generated/DragSpot";
import type { Formation } from "../generated/Formation";
import type { NpcFlag } from "../generated/NpcFlag";
import type { NpcKillerSettings } from "../generated/NpcKillerSettings";
import type { NpcRow } from "../generated/NpcRow";
import type { Profile } from "../generated/Profile";
import { BareCheckbox } from "../ui/checkbox";
import { Button, buttonClass } from "../ui/button";
import { DialogHeader, dialogBody, dialogFooter } from "../ui/dialog";
import { backdrop, dialog } from "../ui/styles";
import { ConditionField } from "./condition";
import {
  apply,
  Cell,
  type Change,
  Checkbox,
  Choice,
  keys,
  NumberField,
  type Save,
  Section,
  section,
  sub,
  Table,
} from "./fields";
import { FORMATIONS, FormationIcon, formationName } from "./formation-icons";
import { mapName } from "./maps";
import { SearchField } from "../ui/search-field";
import { itemName } from "../ui/names";
import { toggle } from "../ui/list";
import { Pill } from "../ui/pill";

const ids = (kind: string, names: string[]) => names.map((n) => `ammunition_${kind}_${n}`);

export const LASERS = ids("laser", [
  "lcb-10",
  "mcb-25",
  "mcb-50",
  "ucb-100",
  "sab-50",
  "rsb-75",
  "rcb-140",
  "cbo-100",
  "job-100",
  "pib-100",
  "idb-125",
  "rb-214",
]);
export const ROCKETS = ids("rocket", [
  "r-310",
  "plt-2026",
  "plt-2021",
  "plt-3030",
  "agt-500",
  "bdr-1211",
]);
export const LAUNCHERS = ids("rocketlauncher", [
  "eco-10",
  "hstrm-01",
  "ubr-100",
  "sar-01",
  "sar-02",
  "pir-100",
  "obr-100",
  "cbr",
  "bdr1212",
]);
export const PARTICLES = ["ths", "cos", "els", "aus"].flatMap((kind) =>
  ids(
    "slug",
    ["d01", "c02", "b03", "a04"].map((grade) => `${kind}-${grade}`),
  ),
);
/** The lasers with a cooldown, RSB's choices. */
const RSB_AMMO = ids("laser", ["rsb-75", "rcb-140"]);

const FLAGS: Record<NpcFlag, string> = {
  aggressiveFollow: "Aggro",
  attackSecond: "Attack 2nd",
  ignoreAttacked: "Ignore attacked",
  ignoreBoxes: "Ignore boxes",
  ignoreOwnership: "Ignore ownership",
  leechOnly: "Leech",
  noCircle: "No circle",
  noSab: "No SAB",
  passive: "Passive",
  petLocator: "Pet locator",
  useRcb: "RCB",
  useRsb: "RSB",
  oppositeConfig: "Opposite config",
  useOrcus: "Orcus",
  formationChanger: "Formation changer",
  ignoreAggressiveFollow: "No aggressive follow",
  dodgeAfterAbility: "Dodge after ability",
  berserkerMode: "Berserker",
  carefulTarget: "Careful",
  dragToSpot: "Drag to spot",
};

const FLAG_HINTS: Record<NpcFlag, string> = {
  aggressiveFollow: "Orbit tighter once it's below a quarter of its hull",
  attackSecond: "Only once another player attacks it",
  ignoreAttacked: "Even when another player attacks it",
  ignoreBoxes: "While fighting it, only boxes near it",
  ignoreOwnership: "Even when another player holds it",
  leechOnly: "Only while Energy Leech is on",
  noCircle: "Keep at range rather than circle",
  noSab: "Never SAB-50 on it",
  passive: "Only once it went for us",
  petLocator: "Find it with the P.E.T. locator",
  useRcb: "RCB-140 on it",
  useRsb: "RSB-75 on it",
  oppositeConfig: "The other ship config on it",
  useOrcus: "Orcus Assimilate on it (Eternal Blacklight)",
  formationChanger: "The collect config as it dies (Eternal Blacklight (Hagel))",
  ignoreAggressiveFollow: "Never followed aggressively (Eternal Blacklight (Hagel))",
  dodgeAfterAbility: "Kept off after Orcus (Eternal Blacklight (Hagel))",
  berserkerMode: "Berserker orbit on it (Eternal Blacklight (Hagel))",
  carefulTarget: "Kept at the safe radius while it moves (Eternal Blacklight (Hagel))",
  dragToSpot: "Led to the drag spot before it's fought",
};

const DRAG_SPOTS: Record<DragSpot, string> = { base: "Base", portal: "Portal", safety: "Safety" };

/** A formation's icon in a select. */
const formationIcon = (f: string) => <FormationIcon formation={f as Formation} />;
const formationText = (f: string) => formationName(f as Formation);

export function NpcKillerPage({ profile, save }: { profile: Profile; save: Save }) {
  const npc = profile.npcKiller;
  const set = section(save, "npcKiller");
  const { rsb, sab } = npc;
  const setRsb = sub(set, "rsb");
  const setSab = sub(set, "sab");
  return (
    <>
      <Section title="Ammo">
        <Choice
          label="Default laser"
          value={npc.defaultLaser}
          options={LASERS}
          onChange={(v) => v && set({ defaultLaser: v })}
        />
        <Choice
          label="Default rocket"
          value={npc.defaultRocket}
          options={ROCKETS}
          onChange={(v) => v && set({ defaultRocket: v })}
        />
        <Choice
          label="Default rocket launcher"
          value={npc.defaultLauncher}
          options={LAUNCHERS}
          onChange={(v) => v && set({ defaultLauncher: v })}
        />
        <Choice
          label="Particle ammo"
          value={npc.particle}
          options={PARTICLES}
          none="None"
          onChange={(particle) => set({ particle })}
        />
      </Section>
      <Section title="RSB-75">
        <Checkbox checked={rsb.enabled} onChange={(enabled) => setRsb({ enabled })}>
          Enabled
        </Checkbox>
        {rsb.enabled && (
          <>
            <Choice
              label="RSB ammo"
              value={rsb.ammo}
              options={RSB_AMMO}
              onChange={(ammo) => ammo && setRsb({ ammo })}
            />
            <NumberField
              label="Min RSB count"
              info="npcKiller.rsb.minCount"
              value={rsb.minCount}
              min={0}
              max={1000000}
              step={50}
              onCommit={(minCount) => setRsb({ minCount })}
            />
          </>
        )}
      </Section>
      <Section title="SAB-50">
        <Checkbox
          checked={sab.enabled}
          onChange={(enabled) => setSab({ enabled })}
          info="npcKiller.sab.enabled"
        >
          Enabled
        </Checkbox>
        {sab.enabled && (
          <>
            <NumberField
              label="Hero shield at or below"
              info="npcKiller.sab.heroShieldAtMostPercent"
              value={sab.heroShieldAtMostPercent}
              min={0}
              max={100}
              onCommit={(heroShieldAtMostPercent) => setSab({ heroShieldAtMostPercent })}
            />
            <NumberField
              label="NPC shield above (points)"
              info="npcKiller.sab.npcShieldPoints"
              value={sab.npcShieldPoints}
              min={0}
              max={10000000}
              step={1000}
              onCommit={(npcShieldPoints) => setSab({ npcShieldPoints })}
            />
            <NumberField
              label="NPC shield above (%)"
              info="npcKiller.sab.npcShieldPercent"
              value={sab.npcShieldPercent}
              min={0}
              max={100}
              onCommit={(npcShieldPercent) => setSab({ npcShieldPercent })}
            />
            <ConditionField
              label="Only while"
              info="npcKiller.sab.condition"
              value={sab.condition}
              onChange={(condition) => setSab({ condition })}
            />
          </>
        )}
      </Section>
      <Section title="NPC table" wide>
        <NpcTable
          npcs={npc.npcs}
          onEdit={(name, change) =>
            save((p) => {
              const rows = p.npcKiller.npcs;
              const row = rows[name];
              if (!row) return p;
              return {
                ...p,
                npcKiller: { ...p.npcKiller, npcs: { ...rows, [name]: apply(row, change) } },
              };
            })
          }
        />
      </Section>
      <Section title="Orbit">
        <NumberField
          label="Max orbit iterations"
          value={npc.maxOrbitIterations}
          min={1}
          max={20}
          onCommit={(maxOrbitIterations) => set({ maxOrbitIterations })}
        />
        <NumberField
          label="Aggressive follow: tighten %"
          info="npcKiller.aggressiveFollowTightenPercent"
          value={npc.aggressiveFollowTightenPercent}
          min={0}
          max={50}
          onCommit={(aggressiveFollowTightenPercent) => set({ aggressiveFollowTightenPercent })}
        />
        <NumberField
          label="Ignore NPC distance"
          value={npc.ignoreNpcDistance}
          min={0}
          max={20000}
          step={100}
          onCommit={(ignoreNpcDistance) => set({ ignoreNpcDistance })}
        />
        <Checkbox
          checked={npc.runConfigWhileOrbiting}
          onChange={(runConfigWhileOrbiting) => set({ runConfigWhileOrbiting })}
        >
          Run config while orbiting
        </Checkbox>
        <Choice
          label="Drag spot"
          info="npcKiller.dragSpot"
          value={npc.dragSpot}
          names={DRAG_SPOTS}
          onChange={(v) => v && set({ dragSpot: v })}
        />
        <NumberField
          label="Drag spot: arrive distance"
          info="npcKiller.dragArriveDistance"
          value={npc.dragArriveDistance}
          min={100}
          max={3000}
          step={50}
          onCommit={(dragArriveDistance) => set({ dragArriveDistance })}
        />
      </Section>
    </>
  );
}

/** The ammo overrides: a row's key, its label and choices. */
const AMMO = [
  ["laser", "Laser", LASERS],
  ["rocket", "Rocket", ROCKETS],
  ["launcher", "Launcher", LAUNCHERS],
  ["particle", "Particle", PARTICLES],
] as const;

/** What a row has instead of the defaults, as chips. */
function Overrides({ row }: { row: NpcRow }) {
  const ammo = AMMO.flatMap(([key]) => row[key] ?? []);
  if (ammo.length === 0 && !row.formation && row.flags.length === 0) {
    return <span className="text-muted">–</span>;
  }
  return (
    <span className="flex flex-wrap gap-1">
      {ammo.map((id) => (
        <span key={id} className={`${chip} bg-accent/20 text-fg`}>
          {itemName(id)}
        </span>
      ))}
      {row.formation && (
        <span className={`${chip} bg-accent/20 text-fg [&_svg]:size-3`}>
          <FormationIcon formation={row.formation} />
          {formationName(row.formation)}
        </span>
      )}
      {row.flags.map((flag) => (
        <span key={flag} className={`${chip} bg-active`}>
          {FLAGS[flag]}
        </span>
      ))}
    </span>
  );
}

const chip = "inline-flex h-5 items-center gap-1 rounded px-1.5 text-[11px]";

/** A map's family in the table's map filter: 1-3, 2-3 and 3-3 are
 * "x-3" (the BL maps "x-BL"), 4-1 to 4-5 "4-x", 5-1 to 5-4 "5-x". */
function familyOf(map: number) {
  const name = mapName(map);
  const faction = /^[123]-([1-8]|BL)$/.exec(name);
  if (faction) return `x-${faction[1]}`;
  if (/^4-[1-5]$/.test(name)) return "4-x";
  if (/^5-[1-4]$/.test(name)) return "5-x";
  return name;
}

/** The table's order: the NPCs ticked to kill first, those by priority (lowest first), then by
 * name. */
export function npcOrder([a, x]: [string, NpcRow], [b, y]: [string, NpcRow]) {
  const priority = x.kill && y.kill ? x.priority - y.priority : 0;
  return Number(y.kill) - Number(x.kill) || priority || a.localeCompare(b);
}

function NpcTable({
  npcs,
  onEdit,
}: {
  npcs: NpcKillerSettings["npcs"];
  onEdit: (name: string, change: Change<NpcRow>) => void;
}) {
  const [filter, setFilter] = useState("");
  const [family, setFamily] = useState<string | null>(null);
  const all = Object.entries(npcs).filter(
    (entry): entry is [string, NpcRow] => entry[1] !== undefined,
  );
  // The map families the NPCs were seen on, by name.
  const families = [...new Set(all.flatMap(([, row]) => row.maps))]
    .toSorted((a, b) => mapName(a).localeCompare(mapName(b)))
    .map(familyOf)
    .filter((f, i, list) => list.indexOf(f) === i);
  const rows = all
    .filter(([name]) => name.toLowerCase().includes(filter.toLowerCase()))
    .filter(([, row]) => family === null || row.maps.some((m) => familyOf(m) === family))
    .toSorted(npcOrder);
  return (
    <div className="flex flex-col gap-2">
      <div className="flex items-center gap-4">
        <SearchField
          small
          label="Filter NPCs"
          value={filter}
          onValueChange={setFilter}
          className="w-48"
        />
        <Choice
          compact
          label="Map"
          value={family}
          options={families}
          name={(f) => f}
          none="All Maps"
          onChange={setFamily}
        />
        <span className="text-xs text-muted">Lower priority first</span>
      </div>
      <Table className="table-fixed">
        <thead className="text-xs text-muted">
          <tr className="border-b border-line">
            {/* Narrow (a phone), the name takes what's left and the overrides show their
                button alone. */}
            <th className="py-1.5 font-medium @lg:w-64">Name</th>
            <th className="w-12 py-1.5 font-medium">Kill</th>
            <th className="w-16 py-1.5 font-medium @lg:w-24">Priority</th>
            <th className="w-16 py-1.5 font-medium @lg:w-24">Radius</th>
            <th className="w-9 py-1.5 font-medium @lg:w-auto @lg:pl-2">
              <span className="@max-lg:sr-only">Overrides</span>
            </th>
          </tr>
        </thead>
        <tbody>
          {rows.map(([name, row]) => (
            <tr key={name} className="border-b border-line/60">
              <td className="py-1 pr-2 break-words">{name}</td>
              <td className="py-1">
                <BareCheckbox
                  label={`Kill ${name}`}
                  checked={row.kill}
                  onChange={(kill) => onEdit(name, { kill })}
                />
              </td>
              <td className="py-1 pr-2">
                <Cell
                  label={`${name} priority`}
                  value={row.priority}
                  min={-100}
                  max={100}
                  onCommit={(priority) => onEdit(name, { priority })}
                />
              </td>
              <td className="py-1 pr-2">
                <Cell
                  label={`${name} radius`}
                  value={row.radius}
                  min={0}
                  max={3000}
                  step={10}
                  onCommit={(radius) => onEdit(name, { radius })}
                />
              </td>
              <td className="py-1 @lg:pl-2">
                <div className="flex items-center gap-2">
                  <div className="min-w-0 flex-1 @max-lg:hidden">
                    <Overrides row={row} />
                  </div>
                  <Dialog>
                    <DialogTrigger
                      aria-label={`Edit ${name} overrides`}
                      className={buttonClass("ghost", "icon-sm")}
                    >
                      <PencilIcon aria-hidden="true" />
                    </DialogTrigger>
                    <DialogBackdrop className={backdrop} />
                    <DialogContent className={`${dialog} w-[min(40rem,calc(100vw-2rem))]`}>
                      <DialogHeader>{name}</DialogHeader>
                      <div className={dialogBody}>
                        <OverrideEditor name={name} row={row} onEdit={(c) => onEdit(name, c)} />
                      </div>
                      <div className={`${dialogFooter} justify-between!`}>
                        <Button
                          variant="ghost"
                          onClick={() =>
                            onEdit(name, {
                              laser: null,
                              rocket: null,
                              launcher: null,
                              particle: null,
                              formation: null,
                              flags: [],
                            })
                          }
                        >
                          Reset
                        </Button>
                        <DialogClose className={buttonClass("primary")}>Done</DialogClose>
                      </div>
                    </DialogContent>
                  </Dialog>
                </div>
              </td>
            </tr>
          ))}
        </tbody>
      </Table>
    </div>
  );
}

function OverrideEditor({
  name,
  row,
  onEdit,
}: {
  name: string;
  row: NpcRow;
  onEdit: (change: Change<NpcRow>) => void;
}) {
  return (
    <div className="flex flex-col gap-3">
      <div className="grid grid-cols-3 gap-3">
        {AMMO.map(([key, label, options]) => (
          <Choice
            key={key}
            label={label}
            value={row[key]}
            options={options}
            none="Default"
            onChange={(value) => onEdit({ [key]: value })}
          />
        ))}
        <Choice
          label="Formation"
          value={row.formation}
          options={FORMATIONS}
          name={formationText}
          renderIcon={formationIcon}
          none="Default"
          onChange={(formation) => onEdit({ formation: formation })}
        />
      </div>
      <div className="flex flex-wrap gap-1.5" role="group" aria-label={`${name} flags`}>
        {keys(FLAGS).map((flag) => (
          <Pill
            key={flag}
            pressed={row.flags.includes(flag)}
            title={FLAG_HINTS[flag]}
            onPick={() => onEdit((r) => ({ flags: toggle(r.flags, flag) }))}
          >
            {FLAGS[flag]}
          </Pill>
        ))}
      </div>
    </div>
  );
}
