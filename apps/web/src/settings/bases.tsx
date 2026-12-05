// The clan battle station modules' settings (Base Builder, Base Defend and Base Destroyer), with
// their shared station blocks (repair, restock, opening, build, orbiting).

import type { BaseBuilderSettings } from "../generated/BaseBuilderSettings";
import type { BaseDefendSettings } from "../generated/BaseDefendSettings";
import type { BaseDestroyerSettings } from "../generated/BaseDestroyerSettings";
import type { OrbitMode } from "../generated/OrbitMode";
import type { PvpSettings } from "../generated/PvpSettings";
import type { StationBuildSettings } from "../generated/StationBuildSettings";
import type { StationCareSettings } from "../generated/StationCareSettings";
import type { StationOpeningSettings } from "../generated/StationOpeningSettings";
import type { StationOrbitSettings } from "../generated/StationOrbitSettings";
import type { StationRepairSettings } from "../generated/StationRepairSettings";
import type { StationRestockSettings } from "../generated/StationRestockSettings";
import {
  Checkbox,
  Choice,
  NumberField,
  Section,
  type Setter,
  sub,
  TextRow,
  Toggles,
} from "./fields";
import type { InfoKey } from "./info";
import { mapName } from "./maps";
import { PvpShared } from "./pvp";
import { withItem } from "../ui/list";

/** The maps with clan battle stations. */
const BASE_MAPS = [
  3, 4, 7, 8, 11, 12, 13, 14, 15, 16, 29, 17, 18, 19, 21, 22, 23, 25, 26, 27, 306, 307, 308,
];

const ORBIT_MODES: Record<OrbitMode, string> = {
  circle: "Circle the module",
  kite: "Kite (hold a spot and wiggle)",
  standStill: "Stand still",
};

export function BaseBuilder({
  b,
  set,
}: {
  b: BaseBuilderSettings;
  set: Setter<BaseBuilderSettings>;
}) {
  return (
    <>
      <Section title="Base Builder">
        <NumberField
          label="Build time (minutes)"
          info="baseBuilder.buildMin"
          value={b.buildMin}
          min={5}
          max={240}
          step={5}
          onCommit={(buildMin) => set({ buildMin })}
        />
        <Levels
          centre={b.policy.minCentreLevel}
          support={b.policy.minSupportLevel}
          laser={b.policy.minLaserLevel}
          info={[
            "baseBuilder.minCentreLevel",
            "baseBuilder.minSupportLevel",
            "baseBuilder.minLaserLevel",
          ]}
          set={sub(set, "policy")}
        />
        <Checkbox
          checked={b.policy.allowDegradedModules}
          info="baseBuilder.allowDegradedModules"
          onChange={(allowDegradedModules) => sub(set, "policy")({ allowDegradedModules })}
        >
          Finish with whatever is left
        </Checkbox>
        <Checkbox
          checked={b.startBuild}
          info="baseBuilder.startBuild"
          onChange={(startBuild) => set({ startBuild })}
        >
          Start the build
        </Checkbox>
        <Checkbox
          checked={b.repairDestroyedModules}
          info="baseBuilder.repairDestroyedModules"
          onChange={(repairDestroyedModules) => set({ repairDestroyedModules })}
        >
          Repair destroyed modules
        </Checkbox>
        <Checkbox
          checked={b.travelToRepair}
          info="baseBuilder.travelToRepair"
          onChange={(travelToRepair) => set({ travelToRepair })}
        >
          Travel to repair, then come back
        </Checkbox>
        <Checkbox
          checked={b.surveyHangarOnStart}
          info="baseBuilder.surveyHangarOnStart"
          onChange={(surveyHangarOnStart) => set({ surveyHangarOnStart })}
        >
          Check the hangar before building
        </Checkbox>
        <NumberField
          label="Batch repairs into trips of"
          info="baseBuilder.minModulesPerRepairTrip"
          value={b.minModulesPerRepairTrip}
          min={1}
          max={20}
          onCommit={(minModulesPerRepairTrip) => set({ minModulesPerRepairTrip })}
        />
        <NumberField
          label="Maximum credits per repair"
          info="baseBuilder.maxCreditsPerRepair"
          value={b.maxCreditsPerRepair}
          min={0}
          max={100000000}
          step={100000}
          onCommit={(maxCreditsPerRepair) => set({ maxCreditsPerRepair })}
        />
        <Checkbox
          checked={b.buildWhenAvailable}
          info="baseBuilder.buildWhenAvailable"
          onChange={(buildWhenAvailable) => set({ buildWhenAvailable })}
        >
          Build as soon as it is allowed
        </Checkbox>
        <Checkbox
          checked={b.huntNextAsteroid}
          info="baseBuilder.huntNextAsteroid"
          onChange={(huntNextAsteroid) => set({ huntNextAsteroid })}
        >
          Hunt the next asteroid
        </Checkbox>
        <NumberField
          label="Approach to within"
          info="baseBuilder.approachDistance"
          value={b.approachDistance}
          min={100}
          max={3000}
          step={50}
          onCommit={(approachDistance) => set({ approachDistance })}
        />
        <Toggles
          label="Ignored maps"
          info="baseBuilder.ignoredMaps"
          options={BASE_MAPS}
          name={mapName}
          value={b.ignoredMaps}
          onToggle={(m, on) => set((now) => ({ ignoredMaps: withItem(now.ignoredMaps, m, on) }))}
        />
      </Section>
      <Opening
        info="baseBuilder.stationOpening"
        o={b.stationOpening}
        set={sub(set, "stationOpening")}
      />
    </>
  );
}

/** A base module's own PvP settings, with its Wait settings. */
function BasePvp({ p, tags, set }: { p: PvpSettings; tags: string[]; set: Setter<PvpSettings> }) {
  return (
    <PvpShared
      p={p}
      tags={tags}
      roam={false}
      set={set}
      wait={
        <Section title="Wait settings">
          <Checkbox
            checked={p.cycleMapsAutomatically}
            info="pvp.cycleMapsAutomatically"
            onChange={(cycleMapsAutomatically) => set({ cycleMapsAutomatically })}
          >
            Cycle maps automatically
          </Checkbox>
          <Checkbox
            checked={p.waitOnAsteroid}
            info="pvp.waitOnAsteroid"
            onChange={(waitOnAsteroid) => set({ waitOnAsteroid })}
          >
            Wait on asteroid
          </Checkbox>
          <Toggles
            label="Ignored maps for cycling"
            info="pvp.ignoredMapsForCycling"
            options={BASE_MAPS}
            name={mapName}
            value={p.ignoredMapsForCycling}
            onToggle={(m, on) =>
              set((now) => ({ ignoredMapsForCycling: withItem(now.ignoredMapsForCycling, m, on) }))
            }
          />
        </Section>
      }
    />
  );
}

export function BaseDefend({
  d,
  tags,
  set,
}: {
  d: BaseDefendSettings;
  tags: string[];
  set: Setter<BaseDefendSettings>;
}) {
  const p = d.patrol;
  const patrol = sub(set, "patrol");
  return (
    <>
      <BasePvp p={d.pvp} tags={tags} set={sub(set, "pvp")} />
      <Section title="Patrol settings">
        <Checkbox
          checked={p.roamRing}
          info="baseDefend.patrol.roamRing"
          onChange={(roamRing) => patrol({ roamRing })}
        >
          Patrol the module ring
        </Checkbox>
        <Checkbox
          checked={p.parkOnModule}
          info="baseDefend.patrol.parkOnModule"
          onChange={(parkOnModule) => patrol({ parkOnModule })}
        >
          Park on a module
        </Checkbox>
        <Checkbox
          checked={p.driftInsideRing}
          info="baseDefend.patrol.driftInsideRing"
          onChange={(driftInsideRing) => patrol({ driftInsideRing })}
        >
          Drift inside the ring
        </Checkbox>
        <Checkbox
          checked={p.protectModulesFirst}
          info="baseDefend.patrol.protectModulesFirst"
          onChange={(protectModulesFirst) => patrol({ protectModulesFirst })}
        >
          Prioritise players hitting the base
        </Checkbox>
      </Section>
      <Station s={d.station} set={sub(set, "station")} />
      <Build title="Build a station first" b={d.stationBuild} set={sub(set, "stationBuild")} />
    </>
  );
}

export function BaseDestroyer({
  d,
  tags,
  set,
}: {
  d: BaseDestroyerSettings;
  tags: string[];
  set: Setter<BaseDestroyerSettings>;
}) {
  return (
    <>
      <BasePvp p={d.pvp} tags={tags} set={sub(set, "pvp")} />
      <Section title="Priority settings">
        <Checkbox
          checked={d.modulesFirst}
          info="baseDestroyer.modulesFirst"
          onChange={(modulesFirst) => set({ modulesFirst })}
        >
          Attack modules before hull
        </Checkbox>
        <Checkbox
          checked={d.defendersFirst}
          info="baseDestroyer.defendersFirst"
          onChange={(defendersFirst) => set({ defendersFirst })}
        >
          Attack defenders first
        </Checkbox>
        <Checkbox
          checked={d.defendersLast}
          info="baseDestroyer.defendersLast"
          onChange={(defendersLast) => set({ defendersLast })}
        >
          Attack defenders last
        </Checkbox>
        <NumberField
          label="Approach to within"
          info="baseDestroyer.approachDistance"
          value={d.approachDistance}
          min={200}
          max={3000}
          step={50}
          onCommit={(approachDistance) => set({ approachDistance })}
        />
      </Section>
      <Orbit o={d.orbit} set={sub(set, "orbit")} />
      <Station s={d.station} set={sub(set, "station")} />
      <Build title="Build on what you destroy" b={d.stationBuild} set={sub(set, "stationBuild")} />
      <Section title="Base Destroyer">
        <NumberField
          label="Wait for shield (minutes)"
          info="baseDestroyer.waitForShieldMin"
          value={d.waitForShieldMin}
          min={0}
          max={240}
          step={5}
          onCommit={(waitForShieldMin) => set({ waitForShieldMin })}
        />
        <Checkbox
          checked={d.defendWhenNothingToDestroy}
          info="baseDestroyer.defendWhenNothingToDestroy"
          onChange={(defendWhenNothingToDestroy) => set({ defendWhenNothingToDestroy })}
        >
          Defend when nothing to destroy
        </Checkbox>
        <Checkbox
          checked={d.buildFreeAsteroids}
          info="baseDestroyer.buildFreeAsteroids"
          onChange={(buildFreeAsteroids) => set({ buildFreeAsteroids })}
        >
          Build free asteroids while touring
        </Checkbox>
      </Section>
    </>
  );
}

function Levels({
  centre,
  support,
  laser,
  info,
  set,
}: {
  centre: number;
  support: number;
  laser: number;
  /** The three levels' info: centre, support, laser. */
  info: [InfoKey, InfoKey, InfoKey];
  set: (l: { minCentreLevel?: number; minSupportLevel?: number; minLaserLevel?: number }) => void;
}) {
  return (
    <>
      <NumberField
        label="Minimum centre level"
        info={info[0]}
        value={centre}
        min={1}
        max={20}
        onCommit={(minCentreLevel) => set({ minCentreLevel })}
      />
      <NumberField
        label="Minimum support level"
        info={info[1]}
        value={support}
        min={1}
        max={20}
        onCommit={(minSupportLevel) => set({ minSupportLevel })}
      />
      <NumberField
        label="Minimum laser level"
        info={info[2]}
        value={laser}
        min={1}
        max={20}
        onCommit={(minLaserLevel) => set({ minLaserLevel })}
      />
    </>
  );
}

function Orbit({ o, set }: { o: StationOrbitSettings; set: Setter<StationOrbitSettings> }) {
  return (
    <Section title="Orbiting settings" info="baseDestroyer.orbit">
      <Choice
        label="How to move while shooting"
        info="baseDestroyer.orbit.mode"
        width="w-64"
        value={o.mode}
        names={ORBIT_MODES}
        onChange={(m) => m && set({ mode: m })}
      />
      <NumberField
        label="Orbit range"
        info="baseDestroyer.orbit.range"
        value={o.range}
        min={200}
        max={3000}
        step={50}
        onCommit={(range) => set({ range })}
      />
      <Checkbox
        checked={o.onlyModulesThatShootBack}
        info="baseDestroyer.orbit.onlyModulesThatShootBack"
        onChange={(onlyModulesThatShootBack) => set({ onlyModulesThatShootBack })}
      >
        Only shoot modules that shoot back
      </Checkbox>
      <Checkbox
        checked={o.clearWholeRing}
        info="baseDestroyer.orbit.clearWholeRing"
        onChange={(clearWholeRing) => set({ clearWholeRing })}
      >
        Clear the whole ring first
      </Checkbox>
    </Section>
  );
}

function Repair({ r, set }: { r: StationRepairSettings; set: Setter<StationRepairSettings> }) {
  return (
    <Section title="Station repair">
      <Checkbox
        checked={r.enabled}
        info="baseDefend.stationRepair.enabled"
        onChange={(enabled) => set({ enabled })}
      >
        Repair our station's modules
      </Checkbox>
      <NumberField
        label="Repair below"
        info="baseDefend.stationRepair.repairBelowPercent"
        value={r.repairBelowPercent}
        min={0}
        max={100}
        onCommit={(repairBelowPercent) => set({ repairBelowPercent })}
      />
      <NumberField
        label="Maximum uridium per module"
        info="baseDefend.stationRepair.maxUridiumPerModule"
        value={r.maxUridiumPerModule}
        min={0}
        max={100000}
        step={100}
        onCommit={(maxUridiumPerModule) => set({ maxUridiumPerModule })}
      />
      <NumberField
        label="Session uridium budget"
        info="baseDefend.stationRepair.sessionUridiumBudget"
        value={r.sessionUridiumBudget}
        min={0}
        max={1000000}
        step={1000}
        onCommit={(sessionUridiumBudget) => set({ sessionUridiumBudget })}
      />
    </Section>
  );
}

function Station({ s, set }: { s: StationCareSettings; set: Setter<StationCareSettings> }) {
  return (
    <>
      <Repair r={s.repair} set={sub(set, "repair")} />
      <Restock r={s.restock} set={sub(set, "restock")} />
      <Opening o={s.opening} set={sub(set, "opening")} />
    </>
  );
}

function Restock({ r, set }: { r: StationRestockSettings; set: Setter<StationRestockSettings> }) {
  return (
    <Section title="Station restock">
      <Checkbox
        checked={r.enabled}
        info="baseDefend.stationRestock.enabled"
        onChange={(enabled) => set({ enabled })}
      >
        Refill destroyed slots
      </Checkbox>
      <Levels
        centre={r.policy.minCentreLevel}
        support={r.policy.minSupportLevel}
        laser={r.policy.minLaserLevel}
        info={[
          "baseDefend.stationRestock.minCentreLevel",
          "baseDefend.stationRestock.minSupportLevel",
          "baseDefend.stationRestock.minLaserLevel",
        ]}
        set={sub(set, "policy")}
      />
      <Checkbox
        checked={r.policy.allowDegradedModules}
        info="baseDefend.stationRestock.allowDegradedModules"
        onChange={(allowDegradedModules) => sub(set, "policy")({ allowDegradedModules })}
      >
        Fill with whatever is left
      </Checkbox>
      <Checkbox
        checked={r.upgradeLowerLevelModules}
        info="baseDefend.stationRestock.upgradeLowerLevelModules"
        onChange={(upgradeLowerLevelModules) => set({ upgradeLowerLevelModules })}
      >
        Upgrade lower-level modules
      </Checkbox>
      <Checkbox
        checked={r.keepCentreModules}
        info="baseDefend.stationRestock.keepCentreModules"
        onChange={(keepCentreModules) => set({ keepCentreModules })}
      >
        Never replace hull or deflector
      </Checkbox>
      <NumberField
        label="Maximum modules per session"
        info="baseDefend.stationRestock.maxModulesPerSession"
        value={r.maxModulesPerSession}
        min={0}
        max={50}
        onCommit={(maxModulesPerSession) => set({ maxModulesPerSession })}
      />
    </Section>
  );
}

function Opening({
  o,
  info,
  set,
}: {
  o: StationOpeningSettings;
  info?: InfoKey;
  set: Setter<StationOpeningSettings>;
}) {
  const n = (
    label: string,
    key: keyof StationOpeningSettings,
    min: number,
    max: number,
    step: number,
    fieldInfo: InfoKey,
  ) => (
    <NumberField
      label={label}
      info={fieldInfo}
      value={o[key] as number}
      min={min}
      max={max}
      step={step}
      onCommit={(v) => set({ [key]: v })}
    />
  );
  return (
    <Section title="Station opening" info={info}>
      <Checkbox
        checked={o.enabled}
        info="baseDefend.stationOpening.enabled"
        onChange={(enabled) => set({ enabled })}
      >
        Open our station in prime time
      </Checkbox>
      {n(
        "Window starts (hour)",
        "windowStartHour",
        0,
        23,
        1,
        "baseDefend.stationOpening.windowStartHour",
      )}
      {n(
        "Window starts (minute)",
        "windowStartMinute",
        0,
        59,
        1,
        "baseDefend.stationOpening.windowStartMinute",
      )}
      {n(
        "Window ends (hour)",
        "windowEndHour",
        0,
        23,
        1,
        "baseDefend.stationOpening.windowEndHour",
      )}
      {n(
        "Window ends (minute)",
        "windowEndMinute",
        0,
        59,
        1,
        "baseDefend.stationOpening.windowEndMinute",
      )}
      {n(
        "Only open below (hours stacked)",
        "stackBelowH",
        0,
        48,
        1,
        "baseDefend.stationOpening.stackBelowH",
      )}
      {n("Open for (minutes)", "openForMin", 30, 480, 5, "baseDefend.stationOpening.openForMin")}
      {n(
        "Open when shield time is below (minutes)",
        "openBelowShieldMin",
        0,
        600,
        5,
        "baseDefend.stationOpening.openBelowShieldMin",
      )}
      {n(
        "Open for (minutes), when the shield runs low",
        "lowShieldOpenForMin",
        30,
        480,
        5,
        "baseDefend.stationOpening.lowShieldOpenForMin",
      )}
      <Checkbox
        checked={o.openAndMoveOn}
        info="baseDefend.stationOpening.openAndMoveOn"
        onChange={(openAndMoveOn) => set({ openAndMoveOn })}
      >
        Open and move on (dedicated opener)
      </Checkbox>
      {n(
        "Do not open above (enemies nearby)",
        "maxEnemiesNearby",
        0,
        20,
        1,
        "baseDefend.stationOpening.maxEnemiesNearby",
      )}
      {n(
        "Enemies count within (units)",
        "enemyRadius",
        500,
        20000,
        500,
        "baseDefend.stationOpening.enemyRadius",
      )}
      <Checkbox
        checked={o.ignorePveModePlayers}
        info="baseDefend.stationOpening.ignorePveModePlayers"
        onChange={(ignorePveModePlayers) => set({ ignorePveModePlayers })}
      >
        Ignore players in PvE mode
      </Checkbox>
      <TextRow
        label="Only these clans block opening"
        info="baseDefend.stationOpening.blockingClanTags"
        value={o.blockingClanTags}
        onCommit={(blockingClanTags) => set({ blockingClanTags })}
      />
      {n(
        "Do not open below (module health %)",
        "minModuleHealthPercent",
        0,
        100,
        1,
        "baseDefend.stationOpening.minModuleHealthPercent",
      )}
      <Checkbox
        checked={o.repairToOpen}
        info="baseDefend.stationOpening.repairToOpen"
        onChange={(repairToOpen) => set({ repairToOpen })}
      >
        Repair up to that health first
      </Checkbox>
    </Section>
  );
}

export function Build({
  title,
  b,
  set,
}: {
  title: string;
  b: StationBuildSettings;
  set: Setter<StationBuildSettings>;
}) {
  return (
    <Section title={title}>
      <Checkbox
        checked={b.enabled}
        info="trainwreck.stationBuild.enabled"
        onChange={(enabled) => set({ enabled })}
      >
        Build a free asteroid
      </Checkbox>
      <NumberField
        label="Give up after (minutes)"
        info="trainwreck.stationBuild.maxMin"
        value={b.maxMin}
        min={5}
        max={240}
        step={5}
        onCommit={(maxMin) => set({ maxMin })}
      />
      <NumberField
        label="Abandon above (enemies attacking)"
        info="trainwreck.stationBuild.maxAttackers"
        value={b.maxAttackers}
        min={0}
        max={20}
        onCommit={(maxAttackers) => set({ maxAttackers })}
      />
      <NumberField
        label="Allies count within (units)"
        info="trainwreck.stationBuild.allyRadius"
        value={b.allyRadius}
        min={500}
        max={20000}
        step={500}
        onCommit={(allyRadius) => set({ allyRadius })}
      />
      <NumberField
        label="Wait after destroying (seconds)"
        info="trainwreck.stationBuild.afterDestroyingS"
        value={b.afterDestroyingS}
        min={0}
        max={300}
        step={5}
        onCommit={(afterDestroyingS) => set({ afterDestroyingS })}
      />
    </Section>
  );
}
