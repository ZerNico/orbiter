// The Behaviours page: what runs alongside any module, listed with a switch each; the one picked
// shows its settings beside the list.

import type { AntiPushSettings } from "../generated/AntiPushSettings";
import type { AutoCpuSettings } from "../generated/AutoCpuSettings";
import type { AutoLabSettings } from "../generated/AutoLabSettings";
import type { CaptainView } from "../generated/CaptainView";
import { useClient } from "../client";
import type { AvoidNpcSettings } from "../generated/AvoidNpcSettings";
import type { CrowdSettings } from "../generated/CrowdSettings";
import type { EventConfigSettings } from "../generated/EventConfigSettings";
import type { EventEntry } from "../generated/EventEntry";
import type { GgGateKind } from "../generated/GgGateKind";
import type { GgGateView } from "../generated/GgGateView";
import type { GgSpinnerSettings } from "../generated/GgSpinnerSettings";
import type { GameDetails } from "../generated/GameDetails";
import type { HpLinkMode } from "../generated/HpLinkMode";
import type { HpLinkSkip } from "../generated/HpLinkSkip";
import type { LabOre } from "../generated/LabOre";
import type { NovaSettings } from "../generated/NovaSettings";
import type { PetGearSettings } from "../generated/PetGearSettings";
import type { Profile } from "../generated/Profile";
import type { Recovery } from "../generated/Recovery";
import type { Response } from "../generated/Response";
import type { SharedDangerSettings } from "../generated/SharedDangerSettings";
import type { StuckSettings } from "../generated/StuckSettings";
import type { UrgentQuestSettings } from "../generated/UrgentQuestSettings";
import type { TrinitySettings } from "../generated/TrinitySettings";
import {
  Cell,
  Checkbox,
  Choice,
  keys,
  NumberField,
  type Save,
  section,
  type Setter,
  sub,
  SubLabel,
  TableHead,
  Table,
  Toggles,
  cellSmall,
} from "./fields";
import { Abilities, LearnedRanges } from "./abilities";
import { AmmoRulesSettings } from "./ammo-rules";
import { Assembly } from "./assembly";
import { Auction } from "./auction";
import { AutoLoadout } from "./loadout";
import { CustomEvents } from "./custom-events";
import { Dispatch, GateDispatch } from "./dispatch";
import { FeatureList, type Feature } from "./feature-list";
import { GroupManagerFields } from "./group";
import { OreSellerSettings } from "./ore-seller";
import { PvpDefense, PvpHelper } from "./pvp";
import { Upgrade } from "./upgrade";
import { capitalize } from "../ui/names";
import { BareCheckbox } from "../ui/checkbox";
import { withItem } from "../ui/list";
import { Fragment } from "react";

/** The behaviours whose settings are a group of their own. */
type Edited =
  | "abilities"
  | "antiPush"
  | "assembly"
  | "auction"
  | "autoLoadout"
  | "ammoRules"
  | "autoLab"
  | "avoidNpcs"
  | "bonusCalendar"
  | "crowd"
  | "customEvents"
  | "dispatch"
  | "eventConfig"
  | "gateDispatch"
  | "ggSpinner"
  | "groupManager"
  | "petGears"
  | "pvpDefense"
  | "pvpHelper"
  | "sharedDanger"
  | "nova"
  | "stuck"
  | "trinity"
  | "upgrade"
  | "urgentQuest";

const RECOVERIES: Record<Recovery, string> = { reconnect: "Reconnect", relog: "Relog" };
const RESPONSES: Record<Response, string> = {
  ignore: "Ignore",
  disengage: "Disengage",
  flee: "Flee",
  pause: "Pause",
  fleeThenPause: "Flee then pause",
  logOut: "Log out",
  fleeThenLogOut: "Flee then log out",
};
const HP_LINK_MODES: Record<HpLinkMode, string> = {
  off: "Off",
  anyTarget: "Any target",
  anyTargetPvp: "Any target + PvP",
};
const SKIPS: Record<HpLinkSkip, string> = {
  orcus: "Orcus",
  prismaticEndurance: "Prismatic Endurance",
  energyLeech: "Energy Leech",
  radiation: "Radiation zone",
};

export function BehavioursPage({
  profile,
  details,
  save,
}: {
  profile: Profile;
  details: GameDetails | undefined;
  save: Save;
}) {
  const b = profile.behaviours;
  const behaviours = section(save, "behaviours");
  const edit = <K extends Edited>(key: K) => sub(behaviours, key);
  const list: Feature[] = [
    {
      name: "Ability Controller",
      about: "Auto-activates ship abilities",
      on: b.abilities.enabled,
      turn: (enabled) => edit("abilities")({ enabled }),
      settings: <Abilities value={b.abilities} set={edit("abilities")} />,
    },
    {
      name: "Anti Push",
      about:
        "Stops or disengages the bot when a player repeatedly kills the hero, or uses draw fire on it",
      info: "behaviours.antiPush.enabled",
      on: b.antiPush.enabled,
      turn: (enabled) => edit("antiPush")({ enabled }),
      settings: <AntiPush value={b.antiPush} set={edit("antiPush")} />,
    },
    {
      name: "Ammo Rules",
      about: "Overrides ammo, rockets and launcher ammo on conditions",
      on: b.ammoRules.enabled,
      turn: (enabled) => edit("ammoRules")({ enabled }),
      settings: <AmmoRulesSettings value={b.ammoRules} set={edit("ammoRules")} />,
    },
    {
      name: "Auto Assembly",
      about: "Auto-build and collect assembly recipes",
      on: b.assembly.enabled,
      turn: (enabled) => edit("assembly")({ enabled }),
      settings: (
        <Assembly
          value={b.assembly}
          recipes={details?.recipes}
          items={details?.items}
          set={edit("assembly")}
        />
      ),
    },
    {
      name: "Auto Auction",
      about: "Bids on in-game auction lots shortly before their slot ends, up to your max per lot",
      on: b.auction.enabled,
      turn: (enabled) => edit("auction")({ enabled }),
      settings: (
        <Auction
          value={b.auction}
          lots={details?.auctions}
          results={details?.auctionResults}
          set={edit("auction")}
        />
      ),
    },
    {
      name: "Auto CPU selector",
      about:
        "Selects the equipped auto-fire and auto-repair CPUs, and fires those weapons by hand for ships that don't own the CPU",
      on: profile.autoCpu.enabled,
      turn: (enabled) => section(save, "autoCpu")({ enabled }),
      settings: <AutoCpu value={profile.autoCpu} set={section(save, "autoCpu")} />,
    },
    {
      name: "Auto Loadout",
      about: "Equips the loadout template bound to the running profile and module",
      on: b.autoLoadout.enabled,
      turn: (enabled) => edit("autoLoadout")({ enabled }),
      settings: <AutoLoadout value={b.autoLoadout} set={edit("autoLoadout")} />,
    },
    {
      name: "Auto lab upgrade",
      about:
        "Tops up the laser, rocket, speed and shield upgrade slots with prime ore from cargo when they fall below a per-slot level",
      info: "behaviours.autoLab.enabled",
      on: b.autoLab.enabled,
      turn: (enabled) => edit("autoLab")({ enabled }),
      settings: <AutoLab value={b.autoLab} set={edit("autoLab")} />,
    },
    {
      name: "Auto Range Detector",
      about: "Learns laser reach from combat hits",
      on: b.autoRange,
      turn: (autoRange) => section(save, "behaviours")({ autoRange }),
      settings: (
        <LearnedRanges
          overall={details?.learnedRange}
          rows={details?.learnedRanges}
          radius={(npc) => profile.npcKiller.npcs[npc]?.radius}
          setRadius={(npc, radius) =>
            save((p) => {
              const row = p.npcKiller.npcs[npc];
              if (!row) return p;
              const npcs = { ...p.npcKiller.npcs, [npc]: { ...row, radius } };
              return { ...p, npcKiller: { ...p.npcKiller, npcs } };
            })
          }
        />
      ),
    },
    {
      name: "Auto Upgrade",
      about: "Upgrades item levels from a rule table",
      on: b.upgrade.enabled,
      turn: (enabled) => edit("upgrade")({ enabled }),
      settings: <Upgrade value={b.upgrade} owned={details?.upgradeable} set={edit("upgrade")} />,
    },
    {
      name: "Avoid NPCs",
      about: "Keeps the ship away from the chosen NPCs",
      info: "behaviours.avoidNpcs.enabled",
      on: b.avoidNpcs.enabled,
      turn: (enabled) => edit("avoidNpcs")({ enabled }),
      settings: (
        <AvoidNpcs
          value={b.avoidNpcs}
          table={Object.keys(profile.npcKiller.npcs)}
          set={edit("avoidNpcs")}
        />
      ),
    },
    {
      name: "Bonus Calendar",
      about: "Automatically claims the daily login calendar reward",
      info: "behaviours.bonusCalendar.enabled",
      on: b.bonusCalendar.enabled,
      turn: (enabled) => edit("bonusCalendar")({ enabled }),
      settings: (
        <NumberField
          label="Startup delay (s)"
          info="behaviours.bonusCalendar.startupDelayS"
          value={b.bonusCalendar.startupDelayS}
          min={0}
          max={600}
          step={5}
          onCommit={(startupDelayS) => edit("bonusCalendar")({ startupDelayS })}
        />
      ),
    },
    {
      name: "Captcha",
      about: "Detects and solves captcha boxes",
      on: b.captcha,
      turn: (captcha) => section(save, "behaviours")({ captcha }),
      settings: null,
    },
    {
      name: "Crowd Avoidance",
      about: "Detects crowded areas around the ship and moves away from them",
      on: b.crowd.enabled,
      turn: (enabled) => edit("crowd")({ enabled }),
      settings: <Crowd value={b.crowd} set={edit("crowd")} />,
    },
    {
      name: "Custom Events",
      about: "Uses abilities, items, pet gear and config switches on conditions",
      on: b.customEvents.enabled,
      turn: (enabled) => edit("customEvents")({ enabled }),
      settings: (
        <CustomEvents value={b.customEvents} items={details?.items} set={edit("customEvents")} />
      ),
    },
    {
      name: "Dispatch",
      about: "Auto-hire and collect dispatch retrievers",
      on: b.dispatch.enabled,
      turn: (enabled) => edit("dispatch")({ enabled }),
      settings: <Dispatch value={b.dispatch} set={edit("dispatch")} />,
    },
    {
      name: "Gate Dispatch",
      about: "Auto-dispatch galaxy gates using GGEU",
      on: b.gateDispatch.enabled,
      turn: (enabled) => edit("gateDispatch")({ enabled }),
      settings: (
        <GateDispatch
          value={b.gateDispatch}
          gates={details?.dispatchGates}
          set={edit("gateDispatch")}
        />
      ),
    },
    {
      name: "Event Config Changer",
      about: "Switch config profile when NPC events are active",
      on: b.eventConfig.enabled,
      turn: (enabled) => edit("eventConfig")({ enabled }),
      settings: <EventConfig value={b.eventConfig} set={edit("eventConfig")} />,
    },
    {
      name: "GG Spinner",
      about: "Background galaxy gate spinner",
      info: "behaviours.ggSpinner.enabled",
      on: b.ggSpinner.enabled,
      turn: (enabled) => edit("ggSpinner")({ enabled }),
      settings: (
        <GgSpinner
          value={b.ggSpinner}
          gates={details?.ggGates}
          free={details?.ggFree}
          set={edit("ggSpinner")}
        />
      ),
    },
    {
      name: "Group Manager",
      about: "Leader-side kick rules (off-map, tag-whitelist)",
      on: b.groupManager.enabled,
      turn: (enabled) => edit("groupManager")({ enabled }),
      settings: (
        <GroupManagerFields
          value={b.groupManager}
          tags={profile.playerTags.map((t) => t.name)}
          set={edit("groupManager")}
        />
      ),
    },
    {
      name: "Nova Rotation",
      about: "Swap N.O.V.A. captain when its energy runs low",
      on: b.nova.enabled,
      turn: (enabled) => edit("nova")({ enabled }),
      settings: <Nova value={b.nova} captains={details?.captains} set={edit("nova")} />,
    },
    {
      name: "Ore Seller",
      about: "Auto-sell ores at the refinery when the cargo is full enough",
      on: profile.oreSeller.enabled,
      turn: (enabled) => section(save, "oreSeller")({ enabled }),
      settings: <OreSellerSettings profile={profile} save={save} />,
    },
    {
      name: "Pet Gear Manager",
      about: "HP-Link mid-combat, auto-repair between waves",
      on: b.petGears.enabled,
      turn: (enabled) => edit("petGears")({ enabled }),
      settings: <PetGears value={b.petGears} set={edit("petGears")} />,
    },
    {
      name: "PvP Defense",
      about: "Fights back an enemy player that opens fire, in the module's place",
      on: b.pvpDefense.enabled,
      turn: (enabled) => edit("pvpDefense")({ enabled }),
      settings: <PvpDefense d={b.pvpDefense} set={edit("pvpDefense")} />,
    },
    {
      name: "PvP Helper",
      about: "Attacks enemy players alongside any module, or while paused",
      on: b.pvpHelper.enabled,
      turn: (enabled) => edit("pvpHelper")({ enabled }),
      settings: <PvpHelper h={b.pvpHelper} set={edit("pvpHelper")} />,
    },
    {
      name: "Shared Danger",
      about:
        "Tells the other accounts on the game server who attacked or killed this one, and flees them",
      info: "behaviours.sharedDanger.enabled",
      on: b.sharedDanger.enabled,
      turn: (enabled) => edit("sharedDanger")({ enabled }),
      settings: <SharedDanger value={b.sharedDanger} set={edit("sharedDanger")} />,
    },
    {
      name: "Stuck Detector",
      about: "Reconnects a frozen bot, and relogs when the server stops applying loadout changes",
      on: b.stuck.enabled,
      turn: (enabled) => edit("stuck")({ enabled }),
      settings: <Stuck value={b.stuck} set={edit("stuck")} />,
    },
    {
      name: "Trinity Trials Level Upgrade",
      about: "Auto-upgrades Trinity Trials drop-level progress, with optional timed-build skip",
      on: b.trinity.enabled,
      turn: (enabled) => edit("trinity")({ enabled }),
      settings: <Trinity value={b.trinity} set={edit("trinity")} />,
    },
    {
      name: "Urgent quest",
      about:
        "Takes urgent quests: flies to the base quest giver, accepts, works the objectives and hands back",
      on: b.urgentQuest.enabled,
      turn: (enabled) => edit("urgentQuest")({ enabled }),
      settings: <UrgentQuest value={b.urgentQuest} set={edit("urgentQuest")} />,
    },
  ];
  return <FeatureList label="Behaviours" list={list} />;
}

function UrgentQuest({
  value: u,
  set,
}: {
  value: UrgentQuestSettings;
  set: Setter<UrgentQuestSettings>;
}) {
  const kinds = [
    ["killNpcs", "Kill NPCs"],
    ["collectOre", "Collect ore (Prometium, Endurium, Terbium)"],
    ["collectBoxes", "Collect boxes (bonus, cargo, loot)"],
    ["sellOre", "Sell ore"],
  ] as const;
  return (
    <>
      <NumberField
        label="Give up after (minutes)"
        value={u.giveUpMin}
        min={5}
        max={240}
        step={5}
        onCommit={(giveUpMin) => set({ giveUpMin })}
      />
      <Checkbox checked={u.allowInGates} onChange={(allowInGates) => set({ allowInGates })}>
        Also inside galaxy gates (leave at the next exit portal)
      </Checkbox>
      <SubLabel>Quests to do</SubLabel>
      {kinds.map(([key, label]) => (
        <Checkbox key={key} checked={u[key]} onChange={(on) => set({ [key]: on })}>
          {label}
        </Checkbox>
      ))}
    </>
  );
}

function Stuck({ value: s, set }: { value: StuckSettings; set: Setter<StuckSettings> }) {
  return (
    <>
      <Choice
        label="If the ship freezes in place"
        value={s.frozen}
        names={RECOVERIES}
        onChange={(r) => r && set({ frozen: r })}
      />
      <Checkbox checked={s.ignoredChanges} onChange={(ignoredChanges) => set({ ignoredChanges })}>
        Recover when config changes are ignored
      </Checkbox>
      {s.ignoredChanges && (
        <>
          <Choice
            label="Recovery action"
            value={s.ignoredAction}
            names={RECOVERIES}
            onChange={(r) => r && set({ ignoredAction: r })}
          />
          <NumberField
            label="Ignored change requests before recovering"
            value={s.ignoredSends}
            min={2}
            max={50}
            onCommit={(ignoredSends) => set({ ignoredSends })}
          />
          <NumberField
            label="Unconfirmed change time before recovering"
            value={s.ignoredS}
            min={5}
            max={600}
            step={5}
            onCommit={(ignoredS) => set({ ignoredS })}
          />
        </>
      )}
    </>
  );
}

function AntiPush({ value: a, set }: { value: AntiPushSettings; set: Setter<AntiPushSettings> }) {
  return (
    <>
      <Checkbox
        checked={a.trackKillers}
        onChange={(trackKillers) => set({ trackKillers })}
        info="behaviours.antiPush.trackKillers"
      >
        Track repeat killers
      </Checkbox>
      {a.trackKillers && (
        <>
          <NumberField
            label="Max deaths by one player"
            info="behaviours.antiPush.maxDeaths"
            value={a.maxDeaths}
            min={1}
            max={50}
            onCommit={(maxDeaths) => set({ maxDeaths })}
          />
          <NumberField
            label="Death tracking window (minutes)"
            info="behaviours.antiPush.windowMin"
            value={a.windowMin}
            min={5}
            max={1440}
            step={5}
            onCommit={(windowMin) => set({ windowMin })}
          />
          <Choice
            label="Action on repeat deaths"
            info="behaviours.antiPush.deathAction"
            value={a.deathAction}
            names={RESPONSES}
            onChange={(deathAction) => deathAction && set({ deathAction })}
          />
          {logsOut(a.deathAction) && (
            <NumberField
              label="Disconnect for (minutes)"
              info="behaviours.antiPush.deathLogoutMin"
              value={a.deathLogoutMin}
              min={0}
              max={1440}
              step={5}
              onCommit={(deathLogoutMin) => set({ deathLogoutMin })}
            />
          )}
        </>
      )}
      <Checkbox
        checked={a.drawFire}
        onChange={(drawFire) => set({ drawFire })}
        info="behaviours.antiPush.drawFire"
      >
        Detect draw fire
      </Checkbox>
      {a.drawFire && (
        <>
          <Choice
            label="Action on draw fire"
            info="behaviours.antiPush.drawFireAction"
            value={a.drawFireAction}
            names={RESPONSES}
            onChange={(drawFireAction) => drawFireAction && set({ drawFireAction })}
          />
          {logsOut(a.drawFireAction) && (
            <NumberField
              label="Disconnect for (minutes)"
              info="behaviours.antiPush.drawFireLogoutMin"
              value={a.drawFireLogoutMin}
              min={0}
              max={1440}
              step={5}
              onCommit={(drawFireLogoutMin) => set({ drawFireLogoutMin })}
            />
          )}
          <NumberField
            label="Ignore lurer for (seconds)"
            info="behaviours.antiPush.ignoreLurerS"
            value={a.ignoreLurerS}
            min={5}
            max={900}
            step={5}
            onCommit={(ignoreLurerS) => set({ ignoreLurerS })}
          />
        </>
      )}
      <NumberField
        label="Flee timeout (seconds)"
        info="behaviours.antiPush.fleeTimeoutS"
        value={a.fleeTimeoutS}
        min={5}
        max={300}
        step={5}
        onCommit={(fleeTimeoutS) => set({ fleeTimeoutS })}
      />
    </>
  );
}

function SharedDanger({
  value: d,
  set,
}: {
  value: SharedDangerSettings;
  set: Setter<SharedDangerSettings>;
}) {
  return (
    <>
      <NumberField
        label="Flee attackers for (minutes)"
        info="behaviours.sharedDanger.rememberMin"
        value={d.rememberMin}
        min={1}
        max={120}
        onCommit={(rememberMin) => set({ rememberMin })}
      />
      <Checkbox
        checked={d.keepOff}
        onChange={(keepOff) => set({ keepOff })}
        info="behaviours.sharedDanger.keepOff"
      >
        Keep off deadly maps
      </Checkbox>
      {d.keepOff && (
        <>
          <NumberField
            label="Kills by one player"
            info="behaviours.sharedDanger.keepOffKills"
            value={d.keepOffKills}
            min={1}
            max={50}
            onCommit={(keepOffKills) => set({ keepOffKills })}
          />
          <NumberField
            label="Within (minutes)"
            info="behaviours.sharedDanger.keepOffMin"
            value={d.keepOffMin}
            min={5}
            max={360}
            step={5}
            onCommit={(keepOffMin) => set({ keepOffMin })}
          />
        </>
      )}
      <Checkbox
        checked={d.antiPush}
        onChange={(antiPush) => set({ antiPush })}
        info="behaviours.sharedDanger.antiPush"
      >
        Count for Anti Push
      </Checkbox>
    </>
  );
}

const DAMAGE_ORES: LabOre[] = ["off", "prometid", "promerium", "seprom", "osmium"];
const SPEED_ORES: LabOre[] = ["off", "duranium", "promerium"];
const SHIELD_ORES: LabOre[] = ["off", "duranium", "promerium", "seprom", "osmium"];

/** The lab slots: their ore, its label and choices, and the level to keep; their infos. */
const LAB_SLOTS = [
  ["lasers", "lasersTarget", "Laser damage ore", "Keep laser at least at", DAMAGE_ORES],
  ["rockets", "rocketsTarget", "Rocket damage ore", "Keep rockets at least at", DAMAGE_ORES],
  ["speed", "speedTarget", "Speed ore", "Keep speed at least at", SPEED_ORES],
  ["shield", "shieldTarget", "Shield ore", "Keep shield at least at", SHIELD_ORES],
] as const;
const LAB_INFOS = {
  lasers: ["behaviours.autoLab.lasers", "behaviours.autoLab.lasersTarget"],
  rockets: ["behaviours.autoLab.rockets", "behaviours.autoLab.rocketsTarget"],
  speed: ["behaviours.autoLab.speed", "behaviours.autoLab.speedTarget"],
  shield: ["behaviours.autoLab.shield", "behaviours.autoLab.shieldTarget"],
} as const;

function AutoLab({ value: a, set }: { value: AutoLabSettings; set: Setter<AutoLabSettings> }) {
  return (
    <>
      {LAB_SLOTS.map(([ore, target, oreLabel, targetLabel, ores]) => (
        <Fragment key={ore}>
          <Choice
            label={oreLabel}
            info={LAB_INFOS[ore][0]}
            value={a[ore]}
            options={ores}
            name={capitalize}
            onChange={(o) => o && set({ [ore]: o })}
          />
          <NumberField
            label={targetLabel}
            info={LAB_INFOS[ore][1]}
            value={a[target]}
            min={0}
            max={1000000}
            step={10000}
            onCommit={(v) => set({ [target]: v })}
          />
        </Fragment>
      ))}
      <Choice
        label="Top up with"
        info="behaviours.autoLab.applyMax"
        value={a.applyMax ? "max" : "1000"}
        options={["1000", "max"]}
        name={(o) => (o === "max" ? "Max" : "1000")}
        onChange={(o) => o && set({ applyMax: o === "max" })}
      />
      <NumberField
        label="Check every (min)"
        info="behaviours.autoLab.intervalMin"
        value={a.intervalMin}
        min={1}
        max={720}
        onCommit={(intervalMin) => set({ intervalMin })}
      />
      <NumberField
        label="Keep in cargo"
        info="behaviours.autoLab.keepInCargo"
        value={a.keepInCargo}
        min={0}
        max={1000000}
        step={100}
        onCommit={(keepInCargo) => set({ keepInCargo })}
      />
    </>
  );
}

const GG_GATES: Record<GgGateKind, string> = {
  alpha: "Alpha / Beta / Gamma",
  delta: "Delta",
  epsilon: "Epsilon",
  zeta: "Zeta",
  kappa: "Kappa",
  lambda: "Lambda",
  hades: "Hades",
  kuiper: "Streuner",
};

function GgSpinner({
  value: g,
  gates: built,
  free,
  set,
}: {
  value: GgSpinnerSettings;
  gates: GgGateView[] | undefined;
  free: number | undefined;
  set: Setter<GgSpinnerSettings>;
}) {
  const gates = Object.keys(GG_GATES);
  const name = (k: string) => GG_GATES[k as GgGateKind];
  return (
    <>
      {built && built.length > 0 && (
        <div className="flex flex-wrap gap-x-5 gap-y-1 text-xs text-muted">
          {built.map((gate) => (
            <span key={gate.name}>
              <span className="text-fg capitalize">{gate.name}</span> {gate.parts}/{gate.total}
              {gate.lives > 0 && `, on the map (${gate.lives} lives)`}
            </span>
          ))}
          <span>
            Free spins <span className="text-fg">{free ?? 0}</span>
          </span>
        </div>
      )}
      <Checkbox
        checked={g.energyOnly}
        onChange={(energyOnly) => set({ energyOnly })}
        info="behaviours.ggSpinner.energyOnly"
      >
        Free energy only
      </Checkbox>
      <Choice
        label="Gate (1st priority)"
        info="behaviours.ggSpinner.gate"
        value={g.gate}
        options={gates}
        name={name}
        onChange={(v) => v && set({ gate: v as GgGateKind })}
      />
      {(["gate2", "gate3", "gate4"] as const).map((key, i) => (
        <Choice
          key={key}
          label={`Then spin (${["2nd", "3rd", "4th"][i]})`}
          info={
            (
              [
                "behaviours.ggSpinner.gate2",
                "behaviours.ggSpinner.gate3",
                "behaviours.ggSpinner.gate4",
              ] as const
            )[i]
          }
          value={g[key]}
          options={gates}
          name={name}
          none="None"
          onChange={(v) => set({ [key]: v as GgGateKind | null })}
        />
      ))}
      <NumberField
        label="Max spin cost"
        info="behaviours.ggSpinner.maxSpinCost"
        value={g.maxSpinCost}
        min={0}
        max={200}
        step={5}
        onCommit={(maxSpinCost) => set({ maxSpinCost })}
      />
      <NumberField
        label="Uridium reserve"
        info="behaviours.ggSpinner.minUri"
        value={g.minUri}
        min={0}
        max={10000000}
        step={1000}
        onCommit={(minUri) => set({ minUri })}
      />
      {(
        [
          ["x100UntilPercent", "Spin x100 until", "behaviours.ggSpinner.x100UntilPercent"],
          ["x10UntilPercent", "Spin x10 until", "behaviours.ggSpinner.x10UntilPercent"],
          ["x5UntilPercent", "Spin x5 until", "behaviours.ggSpinner.x5UntilPercent"],
        ] as const
      ).map(([key, label, info]) => (
        <NumberField
          key={key}
          label={label}
          info={info}
          value={g[key]}
          min={0}
          max={100}
          step={5}
          onCommit={(v) => set({ [key]: v })}
        />
      ))}
      <Checkbox
        checked={g.useMultiplier}
        onChange={(useMultiplier) => set({ useMultiplier })}
        info="behaviours.ggSpinner.useMultiplier"
      >
        Use multiplier
      </Checkbox>
      <Checkbox
        checked={g.autoPlace}
        onChange={(autoPlace) => set({ autoPlace })}
        info="behaviours.ggSpinner.autoPlace"
      >
        Auto place
      </Checkbox>
      <NumberField
        label="Wait between spins (ms)"
        info="behaviours.ggSpinner.waitMs"
        value={g.waitMs}
        min={100}
        max={10000}
        step={100}
        onCommit={(waitMs) => set({ waitMs })}
      />
      <Checkbox
        checked={g.logStatus}
        onChange={(logStatus) => set({ logStatus })}
        info="behaviours.ggSpinner.logStatus"
      >
        Log status
      </Checkbox>
    </>
  );
}

function Nova({
  value: n,
  captains,
  set,
}: {
  value: NovaSettings;
  captains: CaptainView[] | undefined;
  set: Setter<NovaSettings>;
}) {
  const setRow = (id: number, change: Partial<{ enabled: boolean; priority: number }>) =>
    set((now) => {
      const key = String(id);
      const row = now.captains[key] ?? { enabled: false, priority: 0 };
      return { captains: { ...now.captains, [key]: { ...row, ...change } } };
    });
  const row = (id: number) => n.captains[String(id)] ?? { enabled: false, priority: 0 };
  // The rotation's first, by priority, then by name.
  const sorted = (captains ?? []).toSorted(
    (a, b) =>
      Number(row(b.id).enabled) - Number(row(a.id).enabled) ||
      row(a.id).priority - row(b.id).priority ||
      a.name.localeCompare(b.name),
  );
  return (
    <>
      <NumberField
        label="Swap captain at energy"
        value={n.swapEnergyPercent}
        min={0}
        max={100}
        step={5}
        onCommit={(swapEnergyPercent) => set({ swapEnergyPercent })}
      />
      <NumberField
        label="Minimum energy for a new captain"
        value={n.minEnergyPercent}
        min={0}
        max={100}
        step={5}
        onCommit={(minEnergyPercent) => set({ minEnergyPercent })}
      />
      {sorted.length === 0 ? (
        <p className="text-xs text-muted">Captains show once the account's bot asked for them.</p>
      ) : (
        <Table>
          <TableHead columns={["Name", "Perk 1", "Perk 2", "Enabled", "Priority", "Status"]} />
          <tbody>
            {sorted.map((c) => (
              <tr key={c.id} className="border-b border-line/60">
                <td className="py-1 pr-2">{c.name}</td>
                <td className="py-1 pr-2 text-muted">{c.perks[0] ?? ""}</td>
                <td className="py-1 pr-2 text-muted">{c.perks[1] ?? ""}</td>
                <td className="py-1 pr-2">
                  <BareCheckbox
                    label="Enabled"
                    checked={row(c.id).enabled}
                    onChange={(enabled) => setRow(c.id, { enabled })}
                  />
                </td>
                <td className="py-1 pr-2">
                  <Cell
                    label={`${c.name} priority`}
                    value={row(c.id).priority}
                    min={0}
                    max={9999}
                    width={cellSmall}
                    onCommit={(priority) => setRow(c.id, { priority })}
                  />
                </td>
                <td className="py-1 text-muted">
                  {c.active ? "Active" : c.energy > 0 ? "Ready" : "Recharging"}
                </td>
              </tr>
            ))}
          </tbody>
        </Table>
      )}
    </>
  );
}

/** The events the Event Config Changer follows: their settings' key and label. */
const EVENTS = [
  ["npc", "NPC event"],
  ["agatus", "Agatus event"],
  ["worldBoss", "World boss event"],
] as const;

function EventConfig({
  value: e,
  set,
}: {
  value: EventConfigSettings;
  set: Setter<EventConfigSettings>;
}) {
  const profiles = useClient((s) => s.profiles).map((p) => p.name);
  const setEntry = (key: (typeof EVENTS)[number][0], change: Partial<EventEntry>) =>
    set((now) => ({ [key]: { ...now[key], ...change } }));
  return (
    <>
      {EVENTS.map(([key, label]) => (
        <div key={key} className="flex flex-col gap-2">
          <Checkbox checked={e[key].enabled} onChange={(enabled) => setEntry(key, { enabled })}>
            {label}
          </Checkbox>
          {e[key].enabled && (
            <>
              <Choice
                label="Profile while active"
                value={e[key].profileActive}
                options={profiles}
                name={(p) => p}
                none="(as it is)"
                onChange={(profileActive) => setEntry(key, { profileActive })}
              />
              <Choice
                label="Profile while inactive"
                value={e[key].profileInactive}
                options={profiles}
                name={(p) => p}
                none="(as it is)"
                onChange={(profileInactive) => setEntry(key, { profileInactive })}
              />
            </>
          )}
        </div>
      ))}
    </>
  );
}

function Trinity({ value: t, set }: { value: TrinitySettings; set: Setter<TrinitySettings> }) {
  return (
    <>
      <Checkbox
        checked={t.upgrade}
        onChange={(upgrade) => set({ upgrade })}
        info="behaviours.trinity.upgrade"
      >
        Upgrade drop level
      </Checkbox>
      <NumberField
        label="Check every"
        info="behaviours.trinity.checkIntervalMin"
        value={t.checkIntervalMin}
        min={1}
        max={120}
        onCommit={(checkIntervalMin) => set({ checkIntervalMin })}
      />
      <Checkbox checked={t.skip} onChange={(skip) => set({ skip })} info="behaviours.trinity.skip">
        Enable skip
      </Checkbox>
      <NumberField
        label="Skip only if over (min)"
        info="behaviours.trinity.skipAboveMin"
        value={t.skipAboveMin}
        min={0}
        max={1440}
        step={5}
        onCommit={(skipAboveMin) => set({ skipAboveMin })}
      />
      <Checkbox
        checked={t.redeemPass}
        onChange={(redeemPass) => set({ redeemPass })}
        info="behaviours.trinity.redeemPass"
      >
        Redeem Trinity Pass rewards
      </Checkbox>
    </>
  );
}

const logsOut = (r: Response) => r === "logOut" || r === "fleeThenLogOut";

function Crowd({ value: c, set }: { value: CrowdSettings; set: Setter<CrowdSettings> }) {
  return (
    <>
      <NumberField
        label="Ships that make a crowd"
        value={c.count}
        min={1}
        max={20}
        onCommit={(count) => set({ count })}
      />
      <NumberField
        label="Crowd radius"
        value={c.radius}
        min={100}
        max={2000}
        step={50}
        onCommit={(radius) => set({ radius })}
      />
      <Checkbox checked={c.npcs} onChange={(npcs) => set({ npcs })}>
        Count NPCs
      </Checkbox>
      <Checkbox checked={c.enemies} onChange={(enemies) => set({ enemies })}>
        Count enemies
      </Checkbox>
      <Checkbox checked={c.allies} onChange={(allies) => set({ allies })}>
        Count allies
      </Checkbox>
      <Checkbox checked={c.runConfig} onChange={(runConfig) => set({ runConfig })}>
        Use run config while avoiding
      </Checkbox>
    </>
  );
}

function AvoidNpcs({
  value: a,
  table,
  set,
}: {
  value: AvoidNpcSettings;
  /** The NPC table's keys. */
  table: string[];
  set: Setter<AvoidNpcSettings>;
}) {
  const names = [...new Set([...table, ...a.npcs])].toSorted((x, y) => x.localeCompare(y));
  return (
    <>
      <Toggles
        label="NPCs"
        options={names}
        name={(n) => n}
        value={a.npcs}
        onToggle={(n, on) => set((now) => ({ npcs: withItem(now.npcs, n, on) }))}
      />
      <NumberField
        label="Distance"
        value={a.distance}
        min={500}
        max={5000}
        step={100}
        onCommit={(distance) => set({ distance })}
      />
    </>
  );
}

function AutoCpu({ value: c, set }: { value: AutoCpuSettings; set: Setter<AutoCpuSettings> }) {
  return (
    <>
      <Checkbox
        checked={c.repairBot}
        onChange={(repairBot) => set({ repairBot })}
        info="autoCpu.repairBot"
      >
        Repair-bot auto CPU (NC-RRB)
      </Checkbox>
      <Checkbox checked={c.rocket} onChange={(rocket) => set({ rocket })} info="autoCpu.rocket">
        Auto rocket CPU (ARoL-X)
      </Checkbox>
      <Checkbox
        checked={c.rocketLauncher}
        onChange={(rocketLauncher) => set({ rocketLauncher })}
        info="autoCpu.rocketLauncher"
      >
        Rocket launcher CPU (RL-LB1)
      </Checkbox>
      <Checkbox
        checked={c.particleCannon}
        onChange={(particleCannon) => set({ particleCannon })}
        info="autoCpu.particleCannon"
      >
        Auto particle cannon CPU (RG-SL)
      </Checkbox>
      <Checkbox
        checked={c.singularityDrive}
        onChange={(singularityDrive) => set({ singularityDrive })}
        info="autoCpu.singularityDrive"
      >
        Auto singularity drive CPU (AGS)
      </Checkbox>
      <Checkbox
        checked={c.manualFallback}
        onChange={(manualFallback) => set({ manualFallback })}
        info="autoCpu.manualFallback"
      >
        Fire manually without the CPU
      </Checkbox>
    </>
  );
}

function PetGears({ value: g, set }: { value: PetGearSettings; set: Setter<PetGearSettings> }) {
  return (
    <>
      <Choice
        label="HP-Link"
        value={g.hpLink}
        names={HP_LINK_MODES}
        onChange={(m) => m && set({ hpLink: m })}
      />
      {g.hpLink !== "off" && (
        <>
          <NumberField
            label="Fire below hero HP"
            value={g.hpLinkBelowPercent}
            min={1}
            max={100}
            step={5}
            onCommit={(hpLinkBelowPercent) => set({ hpLinkBelowPercent })}
          />
          <NumberField
            label="Maximum range"
            value={g.hpLinkRange}
            min={100}
            max={5000}
            step={50}
            onCommit={(hpLinkRange) => set({ hpLinkRange })}
          />
          <NumberField
            label="Minimum PET HP"
            value={g.hpLinkMinPetHpPercent}
            min={0}
            max={100}
            step={5}
            onCommit={(hpLinkMinPetHpPercent) => set({ hpLinkMinPetHpPercent })}
          />
          <>
            <SubLabel>Skip while these are active</SubLabel>
            {keys(SKIPS).map((skip) => (
              <Checkbox
                key={skip}
                checked={g.skipWhile.includes(skip)}
                onChange={(on) => set((now) => ({ skipWhile: withItem(now.skipWhile, skip, on) }))}
              >
                {SKIPS[skip]}
              </Checkbox>
            ))}
          </>
        </>
      )}
      <Checkbox checked={g.comboRepair} onChange={(comboRepair) => set({ comboRepair })}>
        Use Combo Repair
      </Checkbox>
      {g.comboRepair && (
        <NumberField
          label="Combo Repair below hero HP"
          value={g.comboRepairBelowPercent}
          min={10}
          max={95}
          step={5}
          onCommit={(comboRepairBelowPercent) => set({ comboRepairBelowPercent })}
        />
      )}
      <Checkbox checked={g.petRepair} onChange={(petRepair) => set({ petRepair })}>
        Use PET repair
      </Checkbox>
      {g.petRepair && (
        <NumberField
          label="Repair PET below"
          value={g.petRepairBelowPercent}
          min={10}
          max={100}
          step={5}
          onCommit={(petRepairBelowPercent) => set({ petRepairBelowPercent })}
        />
      )}
    </>
  );
}
