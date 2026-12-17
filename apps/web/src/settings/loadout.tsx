// The Auto Loadout page: the profile's template (one of the Loadouts page's), per module another,
// put on the ship, docked; backed up first, saved as its server profile after.

import { useClient, useCatalogue } from "../client";
import type { AutoLoadoutSettings } from "../generated/AutoLoadoutSettings";
import type { LoadoutContext } from "../generated/LoadoutContext";
import type { ModuleKind } from "../generated/ModuleKind";
import type { Profile } from "../generated/Profile";
import { Button } from "../ui/button";
import {
  Checkbox,
  Choice,
  keys,
  NumberField,
  type Save,
  section,
  type Setter,
  sub,
  SubLabel,
} from "./fields";
import { CONTEXTS } from "./loadouts";
import { MODULES } from "./scheduler";

const SERVER = "Server-saved profile";
const moduleKinds = keys(MODULES);
const contexts = keys(CONTEXTS);

export function AutoLoadoutPage({ profile, save }: { profile: Profile; save: Save }) {
  const set = sub(section(save, "behaviours"), "autoLoadout");
  const l = profile.behaviours.autoLoadout;
  return (
    <>
      <Checkbox checked={l.enabled} onChange={(enabled) => set({ enabled })}>
        Enabled
      </Checkbox>
      <AutoLoadout value={l} set={set} />
    </>
  );
}

function AutoLoadout({
  value: l,
  set,
}: {
  value: AutoLoadoutSettings;
  set: Setter<AutoLoadoutSettings>;
}) {
  const loadouts = useClient((s) => s.loadouts);
  const loadoutCatalogue = useCatalogue();
  const names = [...loadouts, ...loadoutCatalogue.stock].map((t) => t.name);
  // A template gone from the library still shows as picked.
  for (const picked of [l.template, ...l.modules.map((m) => m.template)]) {
    if (picked !== null && !names.includes(picked)) names.push(picked);
  }
  const unbound = moduleKinds.filter((k) => !l.modules.some((m) => m.module === k));
  const contextOf = (k: ModuleKind) =>
    l.moduleContexts.find((c) => c.module === k)?.context ?? "npcOpen";
  return (
    <>
      <Choice
        label="Template"
        value={l.template}
        options={names}
        none={SERVER}
        name={(n) => n}
        width="w-56"
        onChange={(template) => set({ template })}
      />
      <Checkbox checked={l.swap} onChange={(swap) => set({ swap })}>
        Swap configs
      </Checkbox>
      <Choice
        label="Context"
        value={l.context}
        options={contexts}
        none="By module"
        name={(c) => CONTEXTS[c]}
        width="w-36"
        onChange={(context) => set({ context: context })}
      />
      {l.modules.map((m, i) => (
        <div key={m.module} className="flex items-center gap-2">
          <span className="w-36 truncate text-xs text-muted">{MODULES[m.module]}</span>
          <Choice
            label={`${MODULES[m.module]} template`}
            compact
            value={m.template}
            options={names}
            none={SERVER}
            name={(n) => n}
            width="w-56"
            onChange={(template) =>
              set((now) => ({
                modules: now.modules.map((x, j) => (j === i ? { ...x, template } : x)),
              }))
            }
          />
          <Checkbox
            checked={m.swap}
            onChange={(swap) =>
              set((now) => ({
                modules: now.modules.map((x, j) => (j === i ? { ...x, swap } : x)),
              }))
            }
          >
            Swap
          </Checkbox>
          <Button
            variant="ghost"
            onClick={() => set((now) => ({ modules: now.modules.filter((_, j) => j !== i) }))}
          >
            Remove
          </Button>
        </div>
      ))}
      <Choice
        label="Per module"
        value={null}
        options={unbound}
        none="Add module…"
        name={(k) => MODULES[k]}
        width="w-56"
        onChange={(module) =>
          module &&
          set((now) => ({
            modules: [...now.modules, { module: module, template: now.template, swap: now.swap }],
          }))
        }
      />
      <NumberField
        label="Wait after a profile change (s)"
        value={l.settleS}
        min={0}
        max={600}
        step={5}
        onCommit={(settleS) => set({ settleS })}
      />
      <Checkbox
        checked={l.promoteOnArrival}
        onChange={(promoteOnArrival) => set({ promoteOnArrival })}
      >
        Re-apply when better gear appears
      </Checkbox>
      <Checkbox
        checked={l.saveServerProfile}
        onChange={(saveServerProfile) => set({ saveServerProfile })}
        info="behaviours.autoLoadout.saveServerProfile"
      >
        Save the template to the server profile
      </Checkbox>
      <NumberField
        label="Skip that save below this share of the backup"
        value={l.saveMinPercent}
        min={0}
        max={100}
        step={5}
        onCommit={(saveMinPercent) => set({ saveMinPercent })}
      />
      <Checkbox
        checked={l.backupFromServerLoad}
        onChange={(backupFromServerLoad) => set({ backupFromServerLoad })}
      >
        Back up the full server profile, not just fitted gear
      </Checkbox>
      <Checkbox checked={l.flyToDock} onChange={(flyToDock) => set({ flyToDock })}>
        Fly to a hangar to apply
      </Checkbox>
      <Checkbox
        checked={l.takeFromOtherShips}
        onChange={(takeFromOtherShips) => set({ takeFromOtherShips })}
        info="behaviours.autoLoadout.takeFromOtherShips"
      >
        Take items from other ships
      </Checkbox>
      <Checkbox checked={l.leaveGateEarly} onChange={(leaveGateEarly) => set({ leaveGateEarly })}>
        Leave a galaxy gate early to re-gear
      </Checkbox>
      <NumberField
        label="Backups kept per ship"
        value={l.backupsPerHull}
        min={1}
        max={20}
        onCommit={(backupsPerHull) => set({ backupsPerHull })}
      />
      <NumberField
        label="Retry a failed apply after (minutes)"
        value={l.retryMin}
        min={1}
        max={1440}
        step={5}
        onCommit={(retryMin) => set({ retryMin })}
      />
      <NumberField
        label="Clear presets first when replacing more than (items)"
        value={l.clearOver}
        min={0}
        max={1000}
        onCommit={(clearOver) => set({ clearOver })}
      />
      <NumberField
        label="Pause between item moves (ms)"
        value={l.movePaceMs}
        min={400}
        max={10000}
        step={100}
        onCommit={(movePaceMs) => set({ movePaceMs })}
      />
      <SubLabel group>Module contexts</SubLabel>
      {moduleKinds.map((k) => (
        <Choice
          key={k}
          label={MODULES[k]}
          value={contextOf(k)}
          options={contexts}
          name={(c) => CONTEXTS[c]}
          width="w-36"
          onChange={(c) =>
            c &&
            set((now) => ({
              moduleContexts: [
                ...now.moduleContexts.filter((x) => x.module !== k),
                ...(c === "npcOpen" ? [] : [{ module: k, context: c as LoadoutContext }]),
              ],
            }))
          }
        />
      ))}
    </>
  );
}
