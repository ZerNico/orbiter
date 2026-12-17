// The PvP Module's and Trainwreck's settings, the shared PvP settings both read, and PvP Defense's.

import type { ReactNode } from "react";
import type { ConfigGuard } from "../generated/ConfigGuard";
import type { DecisionMode } from "../generated/DecisionMode";
import type { AttackerGroup } from "../generated/AttackerGroup";
import type { DefenseStyle } from "../generated/DefenseStyle";
import type { EscapeMethod } from "../generated/EscapeMethod";
import type { FleeMine } from "../generated/FleeMine";
import type { FormationMode } from "../generated/FormationMode";
import type { PvpDefenseSettings } from "../generated/PvpDefenseSettings";
import type { PvpHelperSettings } from "../generated/PvpHelperSettings";
import type { PvpSettings } from "../generated/PvpSettings";
import type { PvpTargetingSettings } from "../generated/PvpTargetingSettings";
import type { PvpTech } from "../generated/PvpTech";
import type { TargetChoice } from "../generated/TargetChoice";
import type { TrainwreckSettings } from "../generated/TrainwreckSettings";
import { withItem } from "../ui/list";
import { itemName } from "../ui/names";
import {
  Checkbox,
  Choice,
  keys,
  NumberField,
  Section,
  type Setter,
  ShipModeField,
  sub,
  TextRow,
  Toggles,
} from "./fields";
import type { InfoKey } from "./info";
import { LASERS, LAUNCHERS, PARTICLES, ROCKETS } from "./npc-killer";

/** Numbers: [key, label, min, max, step]; switches: [key, label]. */
type Row<T> =
  | readonly [keyof T & string, string]
  | readonly [keyof T & string, string, number, number, number];

function Rows<T extends object>({
  value,
  set,
  rows,
  info,
}: {
  value: T;
  set: Setter<T>;
  rows: readonly Row<T>[];
  /** The rows' info, by key. */
  info?: Partial<Record<keyof T & string, InfoKey>>;
}) {
  return (
    <>
      {rows.map((row) => {
        const [key, label] = row;
        const v = value[key] as unknown;
        if (row.length === 2)
          return (
            <Checkbox
              key={key}
              checked={v as boolean}
              info={info?.[key]}
              onChange={(on) => set({ [key]: on } as Partial<T>)}
            >
              {label}
            </Checkbox>
          );
        const [, , min, max, step] = row;
        return (
          <NumberField
            key={key}
            label={label}
            info={info?.[key]}
            value={v as number}
            min={min}
            max={max}
            step={step}
            onCommit={(n) => set({ [key]: n } as Partial<T>)}
          />
        );
      })}
    </>
  );
}

function TagField({
  label,
  info,
  value,
  tags,
  none,
  onChange,
}: {
  label: string;
  info: InfoKey;
  value: string | null;
  tags: string[];
  none: string;
  onChange: (tag: string | null) => void;
}) {
  return (
    <Choice
      label={label}
      info={info}
      width="w-48"
      value={value}
      options={tags}
      name={(t) => t}
      none={none}
      onChange={onChange}
    />
  );
}

export function Targeting({
  t,
  tags,
  set,
}: {
  t: PvpTargetingSettings;
  tags: string[];
  set: Setter<PvpTargetingSettings>;
}) {
  return (
    <>
      <Section title="Blacklist settings">
        <TagField
          label="Whitelist tag"
          info="pvp.targeting.whitelistTag"
          value={t.whitelistTag}
          tags={tags}
          none="(none)"
          onChange={(whitelistTag) => set({ whitelistTag })}
        />
        <TagField
          label="Blacklist tag"
          info="pvp.targeting.blacklistTag"
          value={t.blacklistTag}
          tags={tags}
          none="(all)"
          onChange={(blacklistTag) => set({ blacklistTag })}
        />
        <Checkbox
          checked={t.shootOthers}
          info="pvp.targeting.shootOthers"
          onChange={(shootOthers) => set({ shootOthers })}
        >
          Shoot other enemies
        </Checkbox>
        <TextRow
          label="Clan blacklist (Tag/ID)"
          info="pvp.targeting.clanBlacklist"
          value={t.clanBlacklist}
          onCommit={(clanBlacklist) => set({ clanBlacklist })}
        />
      </Section>
      <Section title="Attack priority settings">
        <Rows
          value={t}
          set={set}
          rows={[
            ["solaceFirst", "Attack Solace (Plus) first"],
            ["spearheadFirst", "Attack Spearhead (Plus) first"],
            ["citadelFirst", "Attack Citadel (Plus) first"],
            ["ignoreDisruptor", "Ignore Disruptor ships"],
            ["disruptorHigh", "Disruptor high priority"],
            ["disruptorLow", "Disruptor low priority"],
          ]}
          info={{
            solaceFirst: "pvp.targeting.solaceFirst",
            spearheadFirst: "pvp.targeting.spearheadFirst",
            citadelFirst: "pvp.targeting.citadelFirst",
            ignoreDisruptor: "pvp.targeting.ignoreDisruptor",
            disruptorHigh: "pvp.targeting.disruptorHigh",
            disruptorLow: "pvp.targeting.disruptorLow",
          }}
        />
        <TagField
          label="Train leader tag"
          info="pvp.targeting.trainLeaderTag"
          value={t.trainLeaderTag}
          tags={tags}
          none="(none)"
          onChange={(trainLeaderTag) => set({ trainLeaderTag })}
        />
        <TagField
          label="Citadel priority tag"
          info="pvp.targeting.citadelPriorityTag"
          value={t.citadelPriorityTag}
          tags={tags}
          none="(none)"
          onChange={(citadelPriorityTag) => set({ citadelPriorityTag })}
        />
        <Rows
          value={t}
          set={set}
          rows={[
            ["invertPriority", "Invert priority (least priority)"],
            ["petPassiveOnDisruptor", "Set pet passive on disruptor"],
            ["onlyRespond", "Only respond to attacks"],
            ["respondToSameCompany", "Respond to same company attackers"],
            ["ignorePveMode", "Ignore enemies not in PvP mode"],
          ]}
          info={{
            invertPriority: "pvp.targeting.invertPriority",
            petPassiveOnDisruptor: "pvp.targeting.petPassiveOnDisruptor",
            onlyRespond: "pvp.targeting.onlyRespond",
            respondToSameCompany: "pvp.targeting.respondToSameCompany",
            ignorePveMode: "pvp.targeting.ignorePveMode",
          }}
        />
      </Section>
      <Section title="Roaming settings">
        <Checkbox
          checked={t.chaseEnemy}
          info="pvp.targeting.chaseEnemy"
          onChange={(chaseEnemy) => set({ chaseEnemy })}
        >
          Chase enemy
        </Checkbox>
      </Section>
    </>
  );
}

/**
 * The shared PvP settings; `roam`: the PvP module's Roam when nobody is around too; `wait`: the
 * base modules' Wait settings, with Stay this close to base.
 */
export function PvpShared({
  p,
  tags,
  set,
  roam,
  wait,
}: {
  p: PvpSettings;
  tags: string[];
  set: Setter<PvpSettings>;
  roam: boolean;
  wait?: ReactNode;
}) {
  return (
    <>
      <Targeting t={p.targeting} tags={tags} set={sub(set, "targeting")} />
      <Section title="Radius settings">
        <Rows
          value={p}
          set={set}
          rows={[
            ["radius", "Radius", 0, 650, 25],
            ["attackRadius", "Attack radius", 0, 2500, 10],
            ...(wait ? ([["baseRadius", "Stay this close to base", 0, 2500, 10]] as const) : []),
          ]}
          info={{
            radius: "pvp.radius",
            attackRadius: "pvp.attackRadius",
            baseRadius: "pvp.baseRadius",
          }}
        />
      </Section>
      {wait}
      <Section title="Misc settings">
        <Rows
          value={p}
          set={set}
          rows={[
            ["useRsb", "Use RSB"],
            ["ignoreCloakedEnemies", "Ignore cloaked enemies"],
            ["smartShieldRepair", "Smart shield repair"],
            ["runBelowShieldPercent", "Run config below shield", 0, 100, 5],
          ]}
          info={{
            useRsb: "pvp.useRsb",
            ignoreCloakedEnemies: "pvp.ignoreCloakedEnemies",
            smartShieldRepair: "pvp.smartShieldRepair",
            runBelowShieldPercent: "pvp.runBelowShieldPercent",
          }}
        />
      </Section>
      <Section title="Formation settings">
        <Rows
          value={p.formation}
          set={sub(set, "formation")}
          rows={[
            ["smartFormation", "Smart formation"],
            ["ringToHeartPercent", "Ring to heart below", 0, 100, 5],
            ["heartToStarPercent", "Heart to star below", 0, 100, 5],
            ["starToDrillPercent", "Star to drill below", 0, 100, 5],
            ["smartConfigChange", "Smart config change"],
            ["configChangePercent", "Change config below", 0, 100, 5],
            ["configChangeHpPercent", "Change config below HP (no shield config)", 0, 100, 5],
          ]}
          info={{
            smartFormation: "pvp.smartFormation",
            ringToHeartPercent: "pvp.ringToHeartPercent",
            heartToStarPercent: "pvp.heartToStarPercent",
            starToDrillPercent: "pvp.starToDrillPercent",
            smartConfigChange: "pvp.smartConfigChange",
            configChangePercent: "pvp.configChangePercent",
            configChangeHpPercent: "pvp.configChangeHpPercent",
          }}
        />
      </Section>
      <Section title="Engagement">
        <Rows
          value={p}
          set={set}
          rows={[
            ["avoidPortals", "Ignore players near portals"],
            ["portalAvoidRadius", "Portal avoid radius", 100, 3000, 50],
          ]}
          info={{ avoidPortals: "pvp.avoidPortals", portalAvoidRadius: "pvp.portalAvoidRadius" }}
        />
        <Choice
          label="Default ammo"
          info="pvp.defaultAmmo"
          value={p.defaultAmmo}
          options={LASERS}
          onChange={(v) => v && set({ defaultAmmo: v })}
        />
      </Section>
      {roam && (
        <Section title="Roaming settings">
          <Checkbox
            checked={p.roamWhenEmpty}
            info="pvp.roamWhenEmpty"
            onChange={(roamWhenEmpty) => set({ roamWhenEmpty })}
          >
            Roam when nobody is around
          </Checkbox>
        </Section>
      )}
    </>
  );
}

export function Trainwreck({
  t,
  p,
  tags,
  set,
  setPvp,
}: {
  t: TrainwreckSettings;
  p: PvpSettings;
  tags: string[];
  set: Setter<TrainwreckSettings>;
  setPvp: Setter<PvpSettings>;
}) {
  return (
    <>
      <Section title="Follow settings">
        <Checkbox
          checked={t.playerTagEnabled}
          info="trainwreck.playerTagEnabled"
          onChange={(playerTagEnabled) => set({ playerTagEnabled })}
        >
          Enable player tag
        </Checkbox>
        <TagField
          label="Player tag"
          info="trainwreck.playerTag"
          value={t.playerTag}
          tags={tags}
          none="(none)"
          onChange={(playerTag) => set({ playerTag })}
        />
        <Rows
          value={t}
          set={set}
          rows={[
            ["groupMasterEnabled", "Enable group master"],
            ["idMasterEnabled", "Enable ID follow"],
          ]}
          info={{
            groupMasterEnabled: "trainwreck.groupMasterEnabled",
            idMasterEnabled: "trainwreck.idMasterEnabled",
          }}
        />
        <TextRow
          label="Follow IDs"
          info="trainwreck.idMasterIds"
          value={t.idMasterIds}
          onCommit={(idMasterIds) => set({ idMasterIds })}
        />
        <Rows
          value={t}
          set={set}
          rows={[
            ["prioritizeGroupMaster", "Prio group master over tag"],
            ["strictMode", "Strict-mode follow"],
            ["strictModeDestination", "S-M follow master destination"],
            ["chaseEnemy", "Chase escaping enemies"],
          ]}
          info={{
            prioritizeGroupMaster: "trainwreck.prioritizeGroupMaster",
            strictMode: "trainwreck.strictMode",
            strictModeDestination: "trainwreck.strictModeDestination",
            chaseEnemy: "trainwreck.chaseEnemy",
          }}
        />
      </Section>
      <Section title="Attack settings">
        <Rows
          value={t}
          set={set}
          rows={[
            ["autoAttackEnemies", "Auto-attack enemies"],
            ["attackPlayer", "Help attacking players"],
            ["attackNpc", "Help attacking NPCs"],
            ["defendMaster", "Defend master from players"],
            ["prioritizeDefendMaster", "Prioritize defend from players"],
            ["defendYourself", "Defend yourself"],
            ["alienDefendYourself", "Defend yourself from aliens"],
            ["prioritizeDefendYourself", "Prioritize defend yourself"],
          ]}
          info={{
            autoAttackEnemies: "trainwreck.autoAttackEnemies",
            attackPlayer: "trainwreck.attackPlayer",
            attackNpc: "trainwreck.attackNpc",
            defendMaster: "trainwreck.defendMaster",
            prioritizeDefendMaster: "trainwreck.prioritizeDefendMaster",
            defendYourself: "trainwreck.defendYourself",
            alienDefendYourself: "trainwreck.alienDefendYourself",
            prioritizeDefendYourself: "trainwreck.prioritizeDefendYourself",
          }}
        />
      </Section>
      <Section title="Target settings">
        <Choice
          label="Default ammo"
          info="trainwreck.defaultAmmo"
          value={t.defaultAmmo}
          options={LASERS}
          onChange={(v) => v && set({ defaultAmmo: v })}
        />
        <Checkbox
          checked={t.useRsb}
          info="trainwreck.useRsb"
          onChange={(useRsb) => set({ useRsb })}
        >
          Use RSB
        </Checkbox>
        <Choice
          label="Default NPC ammo"
          info="trainwreck.defaultNpcAmmo"
          value={t.defaultNpcAmmo}
          options={LASERS}
          onChange={(v) => v && set({ defaultNpcAmmo: v })}
        />
      </Section>
      <Section title="Safety settings">
        <Checkbox
          checked={t.enableSafety}
          info="trainwreck.enableSafety"
          onChange={(enableSafety) => set({ enableSafety })}
        >
          Enable general safety
        </Checkbox>
      </Section>
      <Section title="Collect settings">
        <Rows
          value={t}
          set={set}
          rows={[
            ["collect", "Enable collect"],
            ["collectWhileAttacking", "Collect while attacking"],
            ["collectRadius", "Collect radius", 250, 10000, 50],
            ["bossBoxCollectMode", "Boss boxes use collect mode"],
          ]}
          info={{
            collect: "trainwreck.collect",
            collectWhileAttacking: "trainwreck.collectWhileAttacking",
            collectRadius: "trainwreck.collectRadius",
            bossBoxCollectMode: "trainwreck.bossBoxCollectMode",
          }}
        />
      </Section>
      <Section title="Miscellaneous settings">
        <Rows
          value={t}
          set={set}
          rows={[
            ["attackRadius", "Attack radius", 0, 2500, 10],
            ["autoAttackRadius", "Auto-attack radius", 0, 2500, 10],
            ["attackCbs", "Attack CBS (battlestation)"],
            ["continueWithoutMaster", "Continue without master"],
            ["copyMasterFormation", "Copy master formation"],
            ["roamFormationDelayMs", "Roam formation delay (ms)", 0, 30000, 250],
            ["fightOnAfterLeaderDiesS", "Fight on after leader dies (s)", 0, 300, 5],
          ]}
          info={{
            attackRadius: "trainwreck.attackRadius",
            autoAttackRadius: "trainwreck.autoAttackRadius",
            attackCbs: "trainwreck.attackCbs",
            continueWithoutMaster: "trainwreck.continueWithoutMaster",
            copyMasterFormation: "trainwreck.copyMasterFormation",
            roamFormationDelayMs: "trainwreck.roamFormationDelayMs",
            fightOnAfterLeaderDiesS: "trainwreck.fightOnAfterLeaderDiesS",
          }}
        />
      </Section>
      <Section title="Map change settings">
        <Rows
          value={t}
          set={set}
          rows={[
            ["groupLeaderMapSync", "Group leader map sync"],
            ["mapSyncCheckIntervalS", "Map sync check interval (sec)", 1, 300, 1],
            ["followViaPortalJump", "Follow via portal jump"],
          ]}
          info={{
            groupLeaderMapSync: "trainwreck.groupLeaderMapSync",
            mapSyncCheckIntervalS: "trainwreck.mapSyncCheckIntervalS",
            followViaPortalJump: "trainwreck.followViaPortalJump",
          }}
        />
      </Section>
      <PvpShared p={p} tags={tags} set={setPvp} roam={false} />
    </>
  );
}

const STYLES: Record<DefenseStyle, string> = { flee: "Flee", fight: "Fight", mixed: "Mixed" };
const GROUPS: Record<AttackerGroup, string> = {
  enemyCompany: "Enemy companies and clans at war with yours",
  sameCompany: "Same company",
  friendly: "Friendlies (own clan, allies, pacts)",
};
const DECIDERS: Record<DecisionMode, string> = { rules: "Rules", neural: "Neural" };
const FORMATION_PICKERS: Record<FormationMode, string> = { optimize: "Optimize", neural: "Neural" };
const FLEE_MINES: Record<FleeMine, string> = { slow: "Slow", damage: "Damage", none: "None" };
const ESCAPES: Record<EscapeMethod, string> = { away: "Away", portal: "Portal" };
const TARGETS: Record<TargetChoice, string> = {
  firstAttacker: "First attacker",
  lowestHp: "Lowest HP",
  nearest: "Nearest",
  scored: "Scored",
};
const GUARDS: Record<ConfigGuard, string> = { strict: "Strict", allowDamage: "Allow damage" };
/** The rockets PvP Defense loads, then DCR-250 and the specials it fires when ready. */
const DEFENSE_ROCKETS = [
  ...ROCKETS,
  ...["dcr-250", "pld-8", "r-ic3", "k-300m", "sp-100x", "sr-5"].map(
    (n) => `ammunition_specialammo_${n}`,
  ),
];
/** PvP Defense's ammo allow-lists: key, label, info, the items. */
const AMMO_LISTS = [
  ["laserAmmo", "Laser ammo allowed", "behaviours.pvpDefense.laserAmmo", LASERS],
  ["rockets", "Rockets allowed", "behaviours.pvpDefense.rockets", DEFENSE_ROCKETS],
  ["launcherAmmo", "Rocket launcher ammo allowed", "behaviours.pvpDefense.launcherAmmo", LAUNCHERS],
  ["cannonAmmo", "Particle cannon slugs allowed", "behaviours.pvpDefense.cannonAmmo", PARTICLES],
] as const;
const TECHS: Record<PvpTech, string> = {
  energyLeech: "Energy Leech",
  backupShields: "Shield Backup",
  battleRepairBot: "Battle Repair Bot",
  precisionTargeter: "Precision Targeter",
  chainImpulse: "Chain Impulse",
  explosiveChargingBlob: "Explosive Charging Blob",
  speedBurst: "Speed Burst",
  burningTrail: "Burning Trail",
  antiMineTransmitter: "Anti-mine Transmitter",
};

/**
 * PvP Helper's: its radii, then Attack while the bot is paused. Targeting, misc,
 * formation and engagement are the shared PvP settings, set under the PvP Module.
 */
export function PvpHelper({ h, set }: { h: PvpHelperSettings; set: Setter<PvpHelperSettings> }) {
  return (
    <>
      <Section title="Radius settings">
        <Rows
          value={h}
          set={set}
          rows={[
            ["radius", "Radius", 0, 650, 25],
            ["attackRadius", "Attack radius", 0, 2500, 10],
          ]}
          info={{
            radius: "behaviours.pvpHelper.radius",
            attackRadius: "behaviours.pvpHelper.attackRadius",
          }}
        />
      </Section>
      <Checkbox
        checked={h.attackWithBotPaused}
        info="behaviours.pvpHelper.attackWithBotPaused"
        onChange={(attackWithBotPaused) => set({ attackWithBotPaused })}
      >
        Attack while the bot is paused
      </Checkbox>
    </>
  );
}

export function PvpDefense({ d, set }: { d: PvpDefenseSettings; set: Setter<PvpDefenseSettings> }) {
  const rows = (r: readonly Row<PvpDefenseSettings>[]) => (
    <Rows
      value={d}
      set={set}
      rows={r}
      info={{
        postFightHoldS: "behaviours.pvpDefense.postFightHoldS",
        useMines: "behaviours.pvpDefense.useMines",
        fleeAtAttackers: "behaviours.pvpDefense.fleeAtAttackers",
        finishOff: "behaviours.pvpDefense.finishOff",
        useSab: "behaviours.pvpDefense.useSab",
        useFortify: "behaviours.pvpDefense.useFortify",
        runThroughPortal: "behaviours.pvpDefense.runThroughPortal",
        holdFireOnRedirect: "behaviours.pvpDefense.holdFireOnRedirect",
      }}
    />
  );
  return (
    <>
      <Choice
        label="When attacked"
        info="behaviours.pvpDefense.style"
        value={d.style}
        names={STYLES}
        onChange={(style) => style && set({ style })}
      />
      <Toggles
        label="Respond to attacks from"
        info="behaviours.pvpDefense.respondTo"
        options={keys(GROUPS)}
        name={(g) => GROUPS[g]}
        value={d.respondTo}
        onToggle={(g, on) => set((now) => ({ respondTo: withItem(now.respondTo, g, on) }))}
      />
      {rows([
        ["postFightHoldS", "Hold after a fight for", 0, 300, 5],
        ["skipGgMaps", "Skip galaxy gate maps"],
      ])}
      <Choice
        label="Who decides in a fight"
        info="behaviours.pvpDefense.decisionMode"
        value={d.decisionMode}
        names={DECIDERS}
        onChange={(decisionMode) => decisionMode && set({ decisionMode })}
      />
      {rows([["switchConfig", "Switch ship config"]])}
      <ShipModeField
        label="Fight config"
        value={d.fightMode}
        onChange={(fightMode) => set({ fightMode })}
      />
      <ShipModeField
        label="Flee config"
        value={d.fleeMode}
        onChange={(fleeMode) => set({ fleeMode })}
      />
      <Choice
        label="Who picks the formation"
        info="behaviours.pvpDefense.formationMode"
        value={d.formationMode}
        names={FORMATION_PICKERS}
        onChange={(formationMode) => formationMode && set({ formationMode })}
      />
      <Choice
        label="Switch into a no-shield config"
        info="behaviours.pvpDefense.configGuard"
        value={d.configGuard}
        names={GUARDS}
        onChange={(configGuard) => configGuard && set({ configGuard })}
      />
      {rows([
        ["useRsb", "Use RSB"],
        ["useDcr", "Use DCR-250"],
      ])}
      {AMMO_LISTS.map(([key, label, info, items]) => (
        <Toggles
          key={key}
          label={label}
          info={info}
          options={items}
          name={itemName}
          value={d[key]}
          onToggle={(item, on) => set((now) => ({ [key]: withItem(now[key], item, on) }))}
        />
      ))}
      {rows([
        ["useSab", "Use SAB-50 when our shield is low"],
        ["useIsh", "Use ISH"],
        ["useEmp", "Use EMP"],
        ["useMines", "Use mines"],
      ])}
      <Choice
        label="Mine while fleeing"
        info="behaviours.pvpDefense.fleeMine"
        value={d.fleeMine}
        names={FLEE_MINES}
        onChange={(fleeMine) => fleeMine && set({ fleeMine })}
      />
      {rows([["useSmb", "Use SMB"]])}
      <Toggles
        label="Tech items allowed"
        info="behaviours.pvpDefense.techs"
        options={keys(TECHS)}
        name={(t) => TECHS[t]}
        value={d.techs}
        onToggle={(t, on) => set((now) => ({ techs: withItem(now.techs, t, on) }))}
      />
      {rows([
        ["useOrcus", "Use Orcus"],
        ["useShipAbility", "Use ship ability"],
        ["useFortify", "Ship ability: rooting abilities (Fortify)"],
        ["petGuardOnAttack", "PET Guard when attacked"],
        ["petHpLink", "Use PET HP-Link"],
        ["fleeHpPercent", "Flee below HP", 0, 100, 5],
        ["cloakOnFlee", "Cloak on flee"],
        ["fleeAtAttackers", "Flee at this many attackers", 0, 6, 1],
      ])}
      <Choice
        label="How to flee"
        info="behaviours.pvpDefense.escapeMethod"
        value={d.escapeMethod}
        names={ESCAPES}
        onChange={(escapeMethod) => escapeMethod && set({ escapeMethod })}
      />
      {rows([
        ["runThroughPortal", "Keep flying through the portal while jumping"],
        ["finishOff", "Finish off instead of fleeing"],
      ])}
      <Choice
        label="Target to shoot"
        info="behaviours.pvpDefense.targetChoice"
        value={d.targetChoice}
        names={TARGETS}
        onChange={(targetChoice) => targetChoice && set({ targetChoice })}
      />
      {rows([
        ["holdFireOnRedirect", "Hold fire on a Disruptor redirect"],
        ["antiPush", "Use anti-push"],
      ])}
    </>
  );
}
