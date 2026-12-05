// The Behemoth, Invoke and Strokelight modules' settings.

import type { BlSettings } from "../generated/BlSettings";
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
import { mapName } from "./maps";
import { Targeting } from "./pvp";
import { withItem } from "../ui/list";

const BL_MAPS = [306, 307, 308];

/** The Blacklight settings, shared by the Behemoth, Invoke and Strokelight modules. */
export function Blacklight({
  b,
  tags,
  set,
}: {
  b: BlSettings;
  tags: string[];
  set: Setter<BlSettings>;
}) {
  const { map, clear, wait, collect, pet, invoke, behemoth, pvpHelper, cloak, ammo } = b;
  const formation = b.pvpFormation;
  const setFormation = sub(set, "pvpFormation");
  const setPet = sub(set, "pet");
  const setHelper = sub(set, "pvpHelper");
  const setCloak = sub(set, "cloak");
  const setAmmo = sub(set, "ammo");
  const setMap = sub(set, "map");
  const setClear = sub(set, "clear");
  const setWait = sub(set, "wait");
  const setCollect = sub(set, "collect");
  const setInvoke = sub(set, "invoke");
  const setBehemoth = sub(set, "behemoth");
  return (
    <>
      <Section title="Map settings">
        <Checkbox checked={map.rotation} onChange={(rotation) => setMap({ rotation })}>
          Rotate maps 3-2-1 (off: 3-1-2)
        </Checkbox>
        <Toggles
          label="Maps to visit"
          options={BL_MAPS}
          name={mapName}
          value={map.mapsToVisit}
          onToggle={(m, on) => setMap((now) => ({ mapsToVisit: withItem(now.mapsToVisit, m, on) }))}
        />
        <NumberField
          label="NPC clear radius"
          value={map.npcRadius}
          min={0}
          max={5000}
          step={5}
          onCommit={(npcRadius) => setMap({ npcRadius })}
        />
        <Checkbox
          checked={map.enableDeathCount}
          onChange={(enableDeathCount) => setMap({ enableDeathCount })}
          info="blacklight.map.enableDeathCount"
        >
          Enable death counter
        </Checkbox>
        <NumberField
          label="Switch map after this many deaths"
          info="blacklight.map.deathCount"
          value={map.deathCount}
          min={1}
          max={25}
          onCommit={(deathCount) => setMap({ deathCount })}
        />
        <Checkbox
          checked={map.safety}
          onChange={(safety) => setMap({ safety })}
          info="blacklight.map.safety"
        >
          Safety
        </Checkbox>
        <Checkbox
          checked={map.skipUnownedBoss}
          onChange={(skipUnownedBoss) => setMap({ skipUnownedBoss })}
          info="blacklight.map.skipUnownedBoss"
        >
          Skip Strokelights we don&apos;t own
        </Checkbox>
        <Checkbox
          checked={map.huntWithLocator}
          onChange={(huntWithLocator) => setMap({ huntWithLocator })}
          info="blacklight.map.huntWithLocator"
        >
          Find the boss with the P.E.T. locator
        </Checkbox>
      </Section>
      <Section title="Clear settings">
        <Toggles
          label="Maps to clear on"
          options={BL_MAPS}
          name={mapName}
          value={clear.mapsToClean}
          onToggle={(m, on) =>
            setClear((now) => ({ mapsToClean: withItem(now.mapsToClean, m, on) }))
          }
        />
        <Checkbox
          checked={clear.cleanImpulse}
          onChange={(cleanImpulse) => setClear({ cleanImpulse })}
          info="blacklight.clear.cleanImpulse"
        >
          Clean Impulse
        </Checkbox>
        <Checkbox
          checked={clear.cleanAggressiveNpc}
          onChange={(cleanAggressiveNpc) => setClear({ cleanAggressiveNpc })}
          info="blacklight.clear.cleanAggressiveNpc"
        >
          Clear aggressive NPC
        </Checkbox>
      </Section>
      <Section title="Wait settings">
        <NumberField
          label="Start waiting before spawn (s)"
          info="blacklight.wait.timeToSpawnS"
          value={wait.timeToSpawnS}
          min={0}
          max={900}
          step={15}
          onCommit={(timeToSpawnS) => setWait({ timeToSpawnS })}
        />
        <Checkbox
          checked={wait.waitOnPortal}
          onChange={(waitOnPortal) => setWait({ waitOnPortal })}
        >
          Wait on portal
        </Checkbox>
        <Checkbox
          checked={wait.waitOnPreferredZone}
          onChange={(waitOnPreferredZone) => setWait({ waitOnPreferredZone })}
        >
          Wait on preferred zone
        </Checkbox>
        <Checkbox checked={wait.roamOnSpot} onChange={(roamOnSpot) => setWait({ roamOnSpot })}>
          Roam on spot
        </Checkbox>
        <Checkbox
          checked={wait.waitForGroup}
          onChange={(waitForGroup) => setWait({ waitForGroup })}
          info="blacklight.wait.waitForGroup"
        >
          Wait for group on portal
        </Checkbox>
        <NumberField
          label="Wait after a jump (s)"
          info="blacklight.wait.waitAfterJumpS"
          value={wait.waitAfterJumpS}
          min={0}
          max={900}
          step={5}
          onCommit={(waitAfterJumpS) => setWait({ waitAfterJumpS })}
        />
        <NumberField
          label="Longest wait for group (s)"
          info="blacklight.wait.waitForGroupMaxS"
          value={wait.waitForGroupMaxS}
          min={0}
          max={900}
          step={15}
          onCommit={(waitForGroupMaxS) => setWait({ waitForGroupMaxS })}
        />
      </Section>
      <Section title="Collect settings">
        <Checkbox
          checked={collect.collect}
          onChange={(on) => setCollect({ collect: on })}
          info="blacklight.collect.collect"
        >
          Collect boxes
        </Checkbox>
        <NumberField
          label="Minimum EXP booster (%)"
          info="blacklight.collect.minExpBoost"
          value={collect.minExpBoost}
          min={0}
          max={300}
          onCommit={(minExpBoost) => setCollect({ minExpBoost })}
        />
        <NumberField
          label="Keep collect config for (s)"
          info="blacklight.collect.collectHoldS"
          value={collect.collectHoldS}
          min={1}
          max={100000}
          onCommit={(collectHoldS) => setCollect({ collectHoldS })}
        />
        <NumberField
          label="Use collect config below NPC HP"
          info="blacklight.collect.collectNpcPercent"
          value={collect.collectNpcPercent}
          min={0}
          max={100}
          onCommit={(collectNpcPercent) => setCollect({ collectNpcPercent })}
        />
        <NumberField
          label="Delay before changing map (s)"
          info="blacklight.collect.delayBeforeMapChangeS"
          value={collect.delayBeforeMapChangeS}
          min={0}
          max={120}
          step={0.5}
          onCommit={(delayBeforeMapChangeS) => setCollect({ delayBeforeMapChangeS })}
        />
        <NumberField
          label="Collect while fighting within (units)"
          info="blacklight.collect.collectDetourRadius"
          value={collect.collectDetourRadius}
          min={0}
          max={1500}
          step={50}
          onCommit={(collectDetourRadius) => setCollect({ collectDetourRadius })}
        />
      </Section>
      <Section title="PET settings">
        <Toggles
          label="Maps to use the damage beacon on"
          info="blacklight.pet.mapsToUseDmgBeacon"
          options={BL_MAPS}
          name={mapName}
          value={pet.mapsToUseDmgBeacon}
          onToggle={(m, on) =>
            setPet((now) => ({ mapsToUseDmgBeacon: withItem(now.mapsToUseDmgBeacon, m, on) }))
          }
        />
        <NumberField
          label="Place damage beacon before main NPC (s)"
          info="blacklight.pet.spawnBeaconS"
          value={pet.spawnBeaconS}
          min={0}
          max={120}
          onCommit={(spawnBeaconS) => setPet({ spawnBeaconS })}
        />
      </Section>
      <Section title="Invoke settings">
        <Checkbox
          checked={invoke.waitInRoamConfig}
          onChange={(waitInRoamConfig) => setInvoke({ waitInRoamConfig })}
          info="blacklight.invoke.waitInRoamConfig"
        >
          Wait in roam config
        </Checkbox>
        {(
          [
            ["respawnS", "Invoke respawn time", 30, 900, 10, "blacklight.invoke.respawnS"],
            [
              "maxImpulseInField",
              "Clear field above this many Impulse",
              1,
              50,
              1,
              "blacklight.invoke.maxImpulseInField",
            ],
            [
              "impulseClearTarget",
              "Clear down to this many Impulse",
              0,
              16,
              1,
              "blacklight.invoke.impulseClearTarget",
            ],
            [
              "impulseDropBuffer",
              "Keep shooting an Impulse past its range (units)",
              0,
              1000,
              10,
              "blacklight.invoke.impulseDropBuffer",
            ],
            [
              "impulseRepickS",
              "Re-pick the nearest Impulse every",
              0,
              30,
              1,
              "blacklight.invoke.impulseRepickS",
            ],
            [
              "gatherCircleRadius",
              "Gather circle radius",
              0,
              5000,
              100,
              "blacklight.invoke.gatherCircleRadius",
            ],
            ["gatherS", "Gather before clearing", 0, 120, 1, "blacklight.invoke.gatherS"],
          ] as const
        ).map(([key, label, min, max, step, info]) => (
          <NumberField
            key={key}
            label={label}
            info={info}
            value={invoke[key]}
            min={min}
            max={max}
            step={step}
            onCommit={(v) => setInvoke({ [key]: v })}
          />
        ))}
        <Checkbox
          checked={invoke.kiteWholeStint}
          onChange={(kiteWholeStint) => setInvoke({ kiteWholeStint })}
          info="blacklight.invoke.kiteWholeStint"
        >
          Kite for the whole stint
        </Checkbox>
        <Checkbox
          checked={invoke.kiteImpulse}
          onChange={(kiteImpulse) => setInvoke({ kiteImpulse })}
          info="blacklight.invoke.kiteImpulse"
        >
          Circle whenever shooting Impulse
        </Checkbox>
        {(
          [
            [
              "kiteImpulseCrowd",
              "Impulse needed for the circle",
              1,
              30,
              1,
              "blacklight.invoke.kiteImpulseCrowd",
            ],
            [
              "playersToShareClearing",
              "Players nearby that count as help",
              0,
              10,
              1,
              "blacklight.invoke.playersToShareClearing",
            ],
            [
              "playersToLeaveBehind",
              "Players that must stay to leave map",
              0,
              10,
              1,
              "blacklight.invoke.playersToLeaveBehind",
            ],
            [
              "arrivalMarginS",
              "Arrive before spawn",
              0,
              120,
              5,
              "blacklight.invoke.arrivalMarginS",
            ],
            [
              "fallbackTravelS",
              "Assumed travel time",
              5,
              300,
              5,
              "blacklight.invoke.fallbackTravelS",
            ],
          ] as const
        ).map(([key, label, min, max, step, info]) => (
          <NumberField
            key={key}
            label={label}
            info={info}
            value={invoke[key]}
            min={min}
            max={max}
            step={step}
            onCommit={(v) => setInvoke({ [key]: v })}
          />
        ))}
        <Checkbox
          checked={invoke.useHomeMap}
          onChange={(useHomeMap) => setInvoke({ useHomeMap })}
          info="blacklight.invoke.useHomeMap"
        >
          Anchor rotation on a home map
        </Checkbox>
        <Checkbox
          checked={invoke.homeMapFromCompany}
          onChange={(homeMapFromCompany) => setInvoke({ homeMapFromCompany })}
          info="blacklight.invoke.homeMapFromCompany"
        >
          Use my company&apos;s BL as home
        </Checkbox>
        <Choice
          label="Home map"
          info="blacklight.invoke.homeMap"
          width="w-40"
          value={invoke.homeMap}
          options={BL_MAPS}
          name={mapName}
          onChange={(homeMap) => homeMap !== null && setInvoke({ homeMap })}
        />
        {(
          [
            [
              "engageBudgetS",
              "Time budget to kill an away boss",
              15,
              600,
              15,
              "blacklight.invoke.engageBudgetS",
            ],
            [
              "killsBeforeMapChange",
              "Kills before changing map",
              1,
              10,
              1,
              "blacklight.invoke.killsBeforeMapChange",
            ],
            [
              "minToNextSpawnS",
              "Only leave if next spawn is over",
              0,
              600,
              10,
              "blacklight.invoke.minToNextSpawnS",
            ],
            [
              "huntRoamRadius",
              "Roam radius (one map)",
              500,
              10000,
              250,
              "blacklight.invoke.huntRoamRadius",
            ],
          ] as const
        ).map(([key, label, min, max, step, info]) => (
          <NumberField
            key={key}
            label={label}
            info={info}
            value={invoke[key]}
            min={min}
            max={max}
            step={step}
            onCommit={(v) => setInvoke({ [key]: v })}
          />
        ))}
      </Section>
      <Section title="Behemoth settings">
        <Checkbox
          checked={behemoth.waitInRoamConfig}
          onChange={(waitInRoamConfig) => setBehemoth({ waitInRoamConfig })}
          info="blacklight.behemoth.waitInRoamConfig"
        >
          Wait in roam config
        </Checkbox>
        {(
          [
            [
              "maxAttendInField",
              "Clear Attend above",
              1,
              50,
              1,
              "blacklight.behemoth.maxAttendInField",
            ],
            [
              "attendClearTarget",
              "Clear Attend down to",
              0,
              16,
              1,
              "blacklight.behemoth.attendClearTarget",
            ],
            [
              "maxClearingS",
              "Give up clearing after",
              0,
              900,
              15,
              "blacklight.behemoth.maxClearingS",
            ],
            [
              "playersToShareClearing",
              "Players to share clearing",
              0,
              10,
              1,
              "blacklight.behemoth.playersToShareClearing",
            ],
            [
              "behemothDangerRadius",
              "Behemoth danger radius",
              0,
              5000,
              50,
              "blacklight.behemoth.behemothDangerRadius",
            ],
            ["dragDistance", "Drag distance", 0, 8000, 50, "blacklight.behemoth.dragDistance"],
            [
              "attendFollowRadius",
              "Attend follow radius",
              100,
              3000,
              50,
              "blacklight.behemoth.attendFollowRadius",
            ],
            ["pullStandoff", "Pull standoff", 300, 1500, 50, "blacklight.behemoth.pullStandoff"],
            ["crowdSize", "Crowd size", 2, 20, 1, "blacklight.behemoth.crowdSize"],
            ["kiteRadius", "Kite radius", 0, 3000, 50, "blacklight.behemoth.kiteRadius"],
            [
              "maxImpulseInField",
              "Max Impulse in field",
              1,
              50,
              1,
              "blacklight.behemoth.maxImpulseInField",
            ],
            [
              "impulseClearTarget",
              "Impulse clear target",
              0,
              20,
              1,
              "blacklight.behemoth.impulseClearTarget",
            ],
          ] as const
        ).map(([key, label, min, max, step, info]) => (
          <NumberField
            key={key}
            label={label}
            info={info}
            value={behemoth[key]}
            min={min}
            max={max}
            step={step}
            onCommit={(v) => setBehemoth({ [key]: v })}
          />
        ))}
        <Checkbox
          checked={behemoth.finishImpulseBeforeAttend}
          onChange={(finishImpulseBeforeAttend) => setBehemoth({ finishImpulseBeforeAttend })}
          info="blacklight.behemoth.finishImpulseBeforeAttend"
        >
          Finish Impulse before Attend
        </Checkbox>
      </Section>
      <Targeting t={b.pvp} tags={tags} set={sub(set, "pvp")} />
      <Section title="PvP helper">
        {(
          [
            ["focusEnemyFirst", "Focus enemy before killing big BL map NPCs", undefined],
            ["focusEnemyLast", "Focus enemy after killing all BL map NPCs", undefined],
            ["focusEnemyAfterBigNpcs", "Focus enemy after killing big BL map NPCs", undefined],
            [
              "aggressiveChasePriorityTargets",
              "Aggressive chase priority targets",
              "blacklight.pvpHelper.aggressiveChasePriorityTargets",
            ],
          ] as const
        ).map(([key, label, info]) => (
          <Checkbox
            key={key}
            checked={pvpHelper[key]}
            onChange={(on) => setHelper({ [key]: on })}
            info={info}
          >
            {label}
          </Checkbox>
        ))}
        <TextRow
          label="ClanTag or ClanID whitelist"
          info="blacklight.pvpHelper.clanWhitelist"
          value={pvpHelper.clanWhitelist}
          onCommit={(clanWhitelist) => setHelper({ clanWhitelist })}
        />
        <NumberField
          label="Enemy Radius"
          info="blacklight.pvpHelper.enemyRadius"
          value={pvpHelper.enemyRadius}
          min={0}
          max={1000}
          step={10}
          onCommit={(enemyRadius) => setHelper({ enemyRadius })}
        />
        <NumberField
          label="Attack Radius"
          info="blacklight.pvpHelper.attackRadius"
          value={pvpHelper.attackRadius}
          min={0}
          max={2500}
          step={10}
          onCommit={(attackRadius) => setHelper({ attackRadius })}
        />
      </Section>
      <Section title="Cloak settings">
        {(
          [
            [
              "buyOnMainNpcDeath",
              "Buy cloak on main NPC death",
              "blacklight.cloak.buyOnMainNpcDeath",
            ],
            ["buyOnNpcsCleared", "Buy cloak on NPCs cleared", "blacklight.cloak.buyOnNpcsCleared"],
            ["rebuy", "Buy cloak after being uncloaked", "blacklight.cloak.rebuy"],
          ] as const
        ).map(([key, label, info]) => (
          <Checkbox
            key={key}
            checked={cloak[key]}
            onChange={(on) => setCloak({ [key]: on })}
            info={info}
          >
            {label}
          </Checkbox>
        ))}
      </Section>
      <Section title="Ammo settings">
        <Checkbox
          checked={ammo.ablFirst}
          onChange={(ablFirst) => setAmmo({ ablFirst })}
          info="blacklight.ammo.ablFirst"
        >
          A-BL first
        </Checkbox>
        <Checkbox
          checked={ammo.directAttack}
          onChange={(directAttack) => setAmmo({ directAttack })}
        >
          Direct attack
        </Checkbox>
        <Checkbox
          checked={ammo.doubleLockOnSpawn}
          onChange={(doubleLockOnSpawn) => setAmmo({ doubleLockOnSpawn })}
          info="blacklight.ammo.doubleLockOnSpawn"
        >
          Double lock on spawn (Strokelight only)
        </Checkbox>
        <Checkbox
          checked={ammo.sab}
          onChange={(sab) => setAmmo({ sab })}
          info="blacklight.ammo.sab"
        >
          Use SAB-50
        </Checkbox>
      </Section>
      <Section title="PvP smart formation" info="blacklight.pvpFormation">
        <Checkbox
          checked={formation.smartFormation}
          onChange={(smartFormation) => setFormation({ smartFormation })}
          info="blacklight.pvpFormation.smartFormation"
        >
          Smart formation
        </Checkbox>
        {(
          [
            ["ringToHeartPercent", "Ring to heart %", "blacklight.pvpFormation.ringToHeartPercent"],
            ["heartToStarPercent", "Heart to star %", "blacklight.pvpFormation.heartToStarPercent"],
            ["starToDrillPercent", "Star to drill %", "blacklight.pvpFormation.starToDrillPercent"],
          ] as const
        ).map(([key, label, info]) => (
          <NumberField
            key={key}
            label={label}
            info={info}
            value={formation[key]}
            min={0}
            max={100}
            step={5}
            onCommit={(v) => setFormation({ [key]: v })}
          />
        ))}
        <Checkbox
          checked={formation.smartConfigChange}
          onChange={(smartConfigChange) => setFormation({ smartConfigChange })}
          info="blacklight.pvpFormation.smartConfigChange"
        >
          Smart config change
        </Checkbox>
        {(
          [
            [
              "configChangePercent",
              "Config change %",
              "blacklight.pvpFormation.configChangePercent",
            ],
            [
              "configChangeHpPercent",
              "Config change HP % (no-shield config)",
              "blacklight.pvpFormation.configChangeHpPercent",
            ],
          ] as const
        ).map(([key, label, info]) => (
          <NumberField
            key={key}
            label={label}
            info={info}
            value={formation[key]}
            min={0}
            max={100}
            step={5}
            onCommit={(v) => setFormation({ [key]: v })}
          />
        ))}
      </Section>
    </>
  );
}
