// The Galaxy Trek Dailies module's settings.

import type { GalaxyTrekDailiesSettings } from "../generated/GalaxyTrekDailiesSettings";
import type { TrekQuest } from "../generated/TrekQuest";
import type { TrekQuestSetting } from "../generated/TrekQuestSetting";
import type { TrekMine } from "../generated/TrekMine";
import type { GgeuGate } from "../generated/GgeuGate";
import type { AbgGate } from "../generated/AbgGate";
import type { DzkGate } from "../generated/DzkGate";
import type { PermitRetriever } from "../generated/PermitRetriever";
import type { PermitPlusRetriever } from "../generated/PermitPlusRetriever";
import { Checkbox as Tick } from "../ui/checkbox";
import {
  Cell,
  Checkbox,
  Choice,
  NumberField,
  Section,
  type Setter,
  sub,
  SubLabel,
  TableHead,
} from "./fields";
import { capitalize } from "../ui/names";
import { GateCombatFields, NoAttemptsFields } from "./gates";

/** The daily missions, by their table's label. */
const TREK_QUESTS: [TrekQuest, string][] = [
  ["login", "Login"],
  ["travelDistance", "Travel Distance"],
  ["endurance", "Endurance"],
  ["npcDamage", "Npc Damage"],
  ["rockets", "Rockets"],
  ["cargoBoxes", "Cargo Boxes"],
  ["laserAmmo", "Laser Ammo"],
  ["mines", "Mines"],
  ["assembly", "Assembly"],
  ["permitPlus", "Permit Plus"],
  ["permits", "Permits"],
  ["ggeu", "Ggeu"],
  ["dseDamage", "Dse Damage"],
  ["vogDamage", "Vog Damage"],
  ["abgGates", "Abg Gates"],
  ["dzkGates", "Dzk Gates"],
];

/** A mission's row by default, by its category. */
function trekDefault(q: TrekQuest): TrekQuestSetting {
  if (q === "login") return { enabled: true, priority: 6 };
  if (["mines", "assembly", "permitPlus", "permits", "ggeu"].includes(q))
    return { enabled: true, priority: 1 };
  if (q === "dseDamage" || q === "vogDamage") return { enabled: true, priority: 2 };
  if (q === "abgGates" || q === "dzkGates") return { enabled: false, priority: 3 };
  return { enabled: true, priority: 5 };
}

const TREK_MINES: Record<TrekMine, string> = {
  acm01: "ACM-01",
  ddm01: "DDM-01",
  empm01: "EMPM-01",
  sabm01: "SABM-01",
  im01: "IM-01",
  slm01: "SLM-01",
};

const GGEU_GATES: GgeuGate[] = [
  "alpha",
  "beta",
  "gamma",
  "delta",
  "epsilon",
  "zeta",
  "kappa",
  "lambda",
];

const ABG_GATES: AbgGate[] = ["any", "alpha", "beta", "gamma"];

const DZK_GATES: DzkGate[] = ["any", "delta", "zeta", "kappa"];

const PERMIT_RETRIEVERS: PermitRetriever[] = [
  "a03",
  "a04",
  "a05",
  "b03",
  "b04",
  "b05",
  "r03",
  "r04",
  "r05",
  "h03",
  "h04",
  "h05",
];

const PERMIT_PLUS_RETRIEVERS: PermitPlusRetriever[] = ["a06", "b06", "r06"];

/** A recipe as the Assembly page names it: without its `recipe_` prefixes. */
const recipeName = (id: string) => id.replace(/^recipe_(blueprint-)?/, "") || "(none)";

export function GalaxyTrekDailies({
  g,
  recipes,
  set,
}: {
  g: GalaxyTrekDailiesSettings;
  recipes: string[] | undefined;
  set: Setter<GalaxyTrekDailiesSettings>;
}) {
  const row = (q: TrekQuest) => g.quests[q] ?? trekDefault(q);
  const setRow = (q: TrekQuest, change: Partial<TrekQuestSetting>) =>
    set((now) => ({
      quests: { ...now.quests, [q]: { ...(now.quests[q] ?? trekDefault(q)), ...change } },
    }));
  const known = recipes ?? [];
  return (
    <Section title="Galaxy Trek Dailies">
      <SubLabel info="galaxyTrekDailies.quests">Quests</SubLabel>
      <table className="w-full text-left">
        <TableHead columns={["Quest", "Enabled", "Priority"]} />
        <tbody>
          {TREK_QUESTS.map(([q, name]) => {
            const r = row(q);
            return (
              <tr key={q} className="border-b border-line/60">
                <td className="py-1 pr-2">{name}</td>
                <td className="py-1 pr-2">
                  <Tick checked={r.enabled} onChange={(enabled) => setRow(q, { enabled })}>
                    <span className="sr-only">Attempt {name}</span>
                  </Tick>
                </td>
                <td className="py-1 pr-2">
                  <Cell
                    label={`${name} priority`}
                    value={r.priority}
                    min={0}
                    max={99}
                    width="w-18"
                    onCommit={(priority) => setRow(q, { priority })}
                  />
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
      <Choice
        label="Mine type"
        info="galaxyTrekDailies.mineType"
        width="w-44"
        value={g.mineType}
        names={TREK_MINES}
        onChange={(o) => o && set({ mineType: o })}
      />
      <Choice
        label="Assembly recipe"
        info="galaxyTrekDailies.assemblyRecipe"
        width="w-44"
        value={g.assemblyRecipe || null}
        options={
          known.includes(g.assemblyRecipe) || !g.assemblyRecipe
            ? known
            : [g.assemblyRecipe, ...known]
        }
        name={recipeName}
        onChange={(assemblyRecipe) => assemblyRecipe && set({ assemblyRecipe })}
      />
      <Choice
        label="GGEU gate"
        info="galaxyTrekDailies.ggeuGate"
        width="w-44"
        value={g.ggeuGate}
        options={GGEU_GATES}
        name={capitalize}
        onChange={(o) => o && set({ ggeuGate: o })}
      />
      <Choice
        label="Alpha/Beta/Gamma gate"
        info="galaxyTrekDailies.abgGate"
        width="w-44"
        value={g.abgGate}
        options={ABG_GATES}
        name={capitalize}
        onChange={(o) => o && set({ abgGate: o })}
      />
      <Choice
        label="Delta/Zeta/Kappa gate"
        info="galaxyTrekDailies.dzkGate"
        width="w-44"
        value={g.dzkGate}
        options={DZK_GATES}
        name={capitalize}
        onChange={(o) => o && set({ dzkGate: o })}
      />
      <Choice
        label="Permit retriever"
        info="galaxyTrekDailies.permitRetriever"
        width="w-44"
        value={g.permitRetriever}
        options={PERMIT_RETRIEVERS}
        name={(o) => o.toUpperCase()}
        onChange={(o) => o && set({ permitRetriever: o })}
      />
      <Choice
        label="Permit Plus retriever"
        info="galaxyTrekDailies.permitPlusRetriever"
        width="w-44"
        value={g.permitPlusRetriever}
        options={PERMIT_PLUS_RETRIEVERS}
        name={(o) => o.toUpperCase()}
        onChange={(o) => o && set({ permitPlusRetriever: o })}
      />
      <Checkbox
        checked={g.backgroundDailies}
        info="galaxyTrekDailies.backgroundDailies"
        onChange={(backgroundDailies) => set({ backgroundDailies })}
      >
        Run chores in the background
      </Checkbox>
      <Checkbox
        checked={g.spinGates}
        info="galaxyTrekDailies.spinGates"
        onChange={(spinGates) => set({ spinGates })}
      >
        Spin gates
      </Checkbox>
      <Checkbox
        checked={g.buildGgeuAssembly}
        info="galaxyTrekDailies.buildGgeuAssembly"
        onChange={(buildGgeuAssembly) => set({ buildGgeuAssembly })}
      >
        Build GGEU in assembly
      </Checkbox>
      <Checkbox
        checked={g.spinFreeEnergyOnly}
        info="galaxyTrekDailies.spinFreeEnergyOnly"
        onChange={(spinFreeEnergyOnly) => set({ spinFreeEnergyOnly })}
      >
        Spin with free energy only
      </Checkbox>
      <NumberField
        label="Spin uridium reserve"
        info="galaxyTrekDailies.spinUridiumReserve"
        value={g.spinUridiumReserve}
        min={0}
        max={100000000}
        step={10000}
        onCommit={(spinUridiumReserve) => set({ spinUridiumReserve })}
      />
      <GateCombatFields v={g} set={set} info="galaxyTrekDailies.cornerRule" />
      <NoAttemptsFields
        title="Action when nothing left to do"
        info={{
          title: "galaxyTrekDailies.noAttempts",
          action: "galaxyTrekDailies.noAttempts.action",
          pauseS: "galaxyTrekDailies.noAttempts.pauseS",
          profile: "galaxyTrekDailies.noAttempts.profile",
          module: "galaxyTrekDailies.noAttempts.module",
          recheckS: "galaxyTrekDailies.noAttempts.recheckS",
        }}
        n={g.noAttempts}
        set={sub(set, "noAttempts")}
      />
    </Section>
  );
}
