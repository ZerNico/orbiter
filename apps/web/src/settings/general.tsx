// The General page: map and module, configs per activity, safety, running, roaming, travel and the
// daily server restart.

import type { ReviveLocation } from "../generated/ReviveLocation";
import type { Profile } from "../generated/Profile";
import {
  Cell,
  Checkbox,
  CheckNumber,
  Choice,
  NumberField,
  Row,
  type Save,
  Section,
  section,
  ShipModeField,
} from "./fields";
import { MODULES } from "./scheduler";
import { MAPS, mapName } from "./maps";

const REVIVE_LOCATIONS: Record<ReviveLocation, string> = {
  base: "Base",
  portal: "Portal",
  local: "Local",
};

export function GeneralPage({ profile, save }: { profile: Profile; save: Save }) {
  const safety = profile.safety;
  const running = profile.running;
  const setSafety = section(save, "safety");
  const setRunning = section(save, "running");
  const travel = profile.travel;
  const setTravel = section(save, "travel");
  return (
    <>
      <Section title="Map & module">
        <Choice
          label="Working map"
          value={profile.workingMap}
          options={MAPS}
          none="Any"
          name={mapName}
          onChange={(workingMap) => save((p) => ({ ...p, workingMap }))}
        />
        <Choice
          label="Module"
          value={profile.module}
          names={MODULES}
          onChange={(module) => module && save((p) => ({ ...p, module }))}
        />
      </Section>
      <Section title="Ship config per activity">
        <ShipModeField
          label="Offensive config"
          value={profile.configs.offensive}
          onChange={(offensive) => section(save, "configs")({ offensive })}
        />
        <ShipModeField
          label="Roam config"
          value={profile.configs.roam}
          onChange={(roam) => section(save, "configs")({ roam })}
        />
        <ShipModeField
          label="Run config"
          value={profile.configs.run}
          onChange={(run) => section(save, "configs")({ run })}
        />
      </Section>
      <Section title="Safety">
        <Row label="Repair when HP below → until" info="safety.repairHpBelowPercent">
          <Cell
            label="Repair when HP below"
            value={safety.repairHpBelowPercent}
            min={0}
            max={100}
            onCommit={(repairHpBelowPercent) => setSafety({ repairHpBelowPercent })}
            width="w-18"
          />
          <span className="text-muted">–</span>
          <Cell
            label="Repair until"
            value={safety.repairHpUntilPercent}
            min={0}
            max={100}
            onCommit={(repairHpUntilPercent) => setSafety({ repairHpUntilPercent })}
            width="w-18"
          />
          <span className="text-muted">%</span>
        </Row>
        <NumberField
          label="Repair when HP below (no NPC near)"
          value={safety.repairHpNoNpcPercent}
          min={0}
          max={100}
          unit="%"
          onCommit={(repairHpNoNpcPercent) => setSafety({ repairHpNoNpcPercent })}
        />
        <NumberField
          label="Also refill shield to"
          info="safety.refillShieldToPercent"
          value={safety.refillShieldToPercent}
          min={0}
          max={100}
          unit="%"
          onCommit={(refillShieldToPercent) => setSafety({ refillShieldToPercent })}
        />
        <Checkbox
          checked={safety.repairBothConfigs}
          info="safety.repairBothConfigs"
          onChange={(repairBothConfigs) => setSafety({ repairBothConfigs })}
        >
          Repair both ship configs
        </Checkbox>
        <ShipModeField
          label="Repair config"
          value={safety.repairConfig}
          onChange={(repairConfig) => setSafety({ repairConfig })}
        />
        <Choice
          label="Revive location"
          value={safety.reviveLocation}
          names={REVIVE_LOCATIONS}
          onChange={(location) => location && setSafety({ reviveLocation: location })}
        />
        <NumberField
          label="Wait after revive (s)"
          value={safety.waitAfterReviveS}
          min={3}
          max={900}
          onCommit={(waitAfterReviveS) => setSafety({ waitAfterReviveS })}
        />
        <CheckNumber
          label="Instant repair after revive (min. repairs left)"
          info="safety.instantRepair"
          checked={safety.instantRepair}
          onCheck={(instantRepair) => setSafety({ instantRepair })}
          value={safety.instantRepairMin}
          min={1}
          max={100000}
          onCommit={(instantRepairMin) => setSafety({ instantRepairMin })}
        />
        <CheckNumber
          label="Revive at base after N deaths in a row"
          info="safety.reviveAtBase"
          checked={safety.reviveAtBase}
          onCheck={(reviveAtBase) => setSafety({ reviveAtBase })}
          value={safety.reviveAtBaseDeaths}
          min={1}
          max={100}
          onCommit={(reviveAtBaseDeaths) => setSafety({ reviveAtBaseDeaths })}
        />
      </Section>
      <Section title="Running">
        <Checkbox
          checked={running.runFromEnemies}
          onChange={(runFromEnemies) => setRunning({ runFromEnemies })}
        >
          Run from enemies
        </Checkbox>
        <Choice
          label="Enemy tag"
          value={running.enemyTag}
          options={profile.playerTags.map((tag) => tag.name)}
          none="(none)"
          name={(tag) => tag}
          onChange={(enemyTag) => setRunning({ enemyTag })}
        />
        <NumberField
          label="Remember enemies for (s)"
          value={running.rememberEnemiesS}
          min={0}
          max={3600}
          step={10}
          onCommit={(rememberEnemiesS) => setRunning({ rememberEnemiesS })}
        />
        <Checkbox
          checked={running.runByLineOfSight}
          onChange={(runByLineOfSight) => setRunning({ runByLineOfSight })}
        >
          Run by line of sight
        </Checkbox>
        <Checkbox
          checked={running.stopRunningOutOfSight}
          onChange={(stopRunningOutOfSight) => setRunning({ stopRunningOutOfSight })}
        >
          Stop running out of sight
        </Checkbox>
        <NumberField
          label="Max sight distance"
          value={running.maxSightDistance}
          min={0}
          max={20000}
          step={100}
          onCommit={(maxSightDistance) => setRunning({ maxSightDistance })}
        />
        <NumberField
          label="Run to furthest portal"
          value={running.runToFurthestPortal}
          min={0}
          max={20000}
          step={100}
          onCommit={(runToFurthestPortal) => setRunning({ runToFurthestPortal })}
        />
        <Checkbox
          checked={running.smartFleeing}
          onChange={(smartFleeing) => setRunning({ smartFleeing })}
        >
          Smart fleeing
        </Checkbox>
        <NumberField
          label="Ship ability min distance"
          value={running.shipAbilityMinDistance}
          min={0}
          max={20000}
          step={100}
          onCommit={(shipAbilityMinDistance) => setRunning({ shipAbilityMinDistance })}
        />
      </Section>
      <Section title="Roaming">
        <Checkbox
          checked={profile.roaming.sequential}
          onChange={(sequential) => section(save, "roaming")({ sequential })}
        >
          Sequential
        </Checkbox>
        <Checkbox
          checked={profile.roaming.onlyKillPreferred}
          onChange={(onlyKillPreferred) => section(save, "roaming")({ onlyKillPreferred })}
        >
          Only kill preferred
        </Checkbox>
      </Section>
      <Section title="Travel">
        <Checkbox checked={travel.avoidCbs} onChange={(avoidCbs) => setTravel({ avoidCbs })}>
          Avoid CBs
        </Checkbox>
        <Checkbox
          checked={travel.respectMapLevels}
          onChange={(respectMapLevels) => setTravel({ respectMapLevels })}
          info="travel.respectMapLevels"
        >
          Respect map level limits
        </Checkbox>
        <Checkbox
          checked={travel.avoidMines}
          onChange={(avoidMines) => setTravel({ avoidMines })}
          info="travel.avoidMines"
        >
          Avoid mines
        </Checkbox>
        <Checkbox
          checked={travel.useJumpCpu}
          onChange={(useJumpCpu) => setTravel({ useJumpCpu })}
          info="travel.useJumpCpu"
        >
          Use jump CPU for travel
        </Checkbox>
        <Row
          label="Minimum portals before jumping"
          info="travel.jumpCpuMinPortals"
          dim={!travel.useJumpCpu}
        >
          <Cell
            label="Minimum portals before jumping"
            value={travel.jumpCpuMinPortals}
            min={1}
            max={20}
            disabled={!travel.useJumpCpu}
            onCommit={(jumpCpuMinPortals) => setTravel({ jumpCpuMinPortals })}
            width="w-18"
          />
        </Row>
      </Section>
      <Section title="Daily server restart">
        <NumberField
          label="Server restart hour (server time)"
          info="serverRestart.hour"
          value={profile.serverRestart.hour}
          min={0}
          max={23}
          onCommit={(hour) => section(save, "serverRestart")({ hour })}
        />
        <NumberField
          label="Server restart minute"
          info="serverRestart.minute"
          value={profile.serverRestart.minute}
          min={0}
          max={59}
          onCommit={(minute) => section(save, "serverRestart")({ minute })}
        />
      </Section>
    </>
  );
}
