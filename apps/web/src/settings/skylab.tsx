// Skylab Builder: the check interval, collector robots, Promerium and Seprom sent to the ship,
// and the modules to upgrade as a table with each module's level, status, robots and time left
// as last seen.

import type { SkylabModule } from "../generated/SkylabModule";
import type { SkylabModuleView } from "../generated/SkylabModuleView";
import type { SkylabSettings } from "../generated/SkylabSettings";
import { Checkbox, NumberField, type Setter, TableHead, Table } from "./fields";
import { hms } from "../ui/format";

/** The modules in table order. */
const MODULES: [SkylabModule, string][] = [
  ["prometiumCollector", "Prometium collector"],
  ["enduriumCollector", "Endurium collector"],
  ["terbiumCollector", "Terbium collector"],
  ["storageModule", "Storage module"],
  ["solarModule", "Solar module"],
  ["baseModule", "Base module"],
  ["prometidRefinery", "Prometid refinery"],
  ["duraniumRefinery", "Duranium refinery"],
  ["promeriumRefinery", "Promerium refinery"],
  ["xenoModule", "Xenomit module"],
  ["sepromRefinery", "Seprom refinery"],
];

export function Skylab({
  value: s,
  seen,
  set,
}: {
  value: SkylabSettings;
  seen: SkylabModuleView[] | undefined;
  set: Setter<SkylabSettings>;
}) {
  const toggle = (module: SkylabModule, on: boolean) =>
    set((now) => ({
      upgrade: on
        ? [...now.upgrade.filter((m) => m !== module), module]
        : now.upgrade.filter((m) => m !== module),
    }));
  return (
    <>
      <NumberField
        label="Check every (min)"
        value={s.checkIntervalMin}
        min={1}
        max={1440}
        onCommit={(checkIntervalMin) => set({ checkIntervalMin })}
      />
      <Checkbox
        checked={s.buyCollectorRobots}
        onChange={(buyCollectorRobots) => set({ buyCollectorRobots })}
      >
        Buy collector robots
      </Checkbox>
      <Checkbox
        checked={s.transportPromerium}
        onChange={(transportPromerium) => set({ transportPromerium })}
      >
        Send Promerium
      </Checkbox>
      <Checkbox
        checked={s.transportSeprom}
        onChange={(transportSeprom) => set({ transportSeprom })}
      >
        Send Seprom
      </Checkbox>
      <NumberField
        label="Keep in cargo"
        value={s.keepInCargo}
        min={0}
        max={1000000}
        onCommit={(keepInCargo) => set({ keepInCargo })}
      />
      <NumberField
        label="Per send"
        value={s.perSend}
        min={1}
        max={1000000}
        onCommit={(perSend) => set({ perSend })}
      />
      <NumberField
        label="Min send"
        value={s.minSend}
        min={1}
        max={1000000}
        onCommit={(minSend) => set({ minSend })}
      />
      <Table>
        <TableHead columns={["Module", "Upgrade", "Level", "Status", "Robots", "Time left"]} />
        <tbody>
          {MODULES.map(([module, name]) => {
            const v = seen?.find((m) => m.module === module);
            return (
              <tr key={module} className="border-b border-line/60">
                <td className="py-1 pr-2">{name}</td>
                <td className="py-1 pr-2">
                  <Checkbox
                    checked={s.upgrade.includes(module)}
                    onChange={(on) => toggle(module, on)}
                  >
                    <span className="sr-only">Upgrade {name}</span>
                  </Checkbox>
                </td>
                <td className="py-1 pr-2 text-muted tabular-nums">
                  {v ? `${v.level}/${v.maxLevel}` : ""}
                </td>
                <td className="py-1 pr-2 text-muted">{v?.status}</td>
                <td className="py-1 pr-2 text-muted tabular-nums">
                  {v?.robots ? `${v.robots[0]}/${v.robots[1]}` : ""}
                </td>
                <td className="py-1 text-muted tabular-nums">
                  {v?.upgradeLeftS != null ? hms(v.upgradeLeftS) : ""}
                </td>
              </tr>
            );
          })}
        </tbody>
      </Table>
    </>
  );
}
