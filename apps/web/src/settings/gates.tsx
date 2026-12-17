// The Galaxy Gate and the event gates' settings on the Modules page: Voyager's Ascent, the
// Vortexes, LoW, Trinity Trials, Gauntlet of Plutus, Mimesis Mutiny, Kristallon Apotheosis, Fiesta
// Gate, Treacherous Domain, Hades, Quarantine, Eternal Blacklight and Deep Space Echoes.

import type { ReactNode } from "react";
import type { GalaxyGateSettings } from "../generated/GalaxyGateSettings";
import type { GateSpinSettings } from "../generated/GateSpinSettings";
import type { HadesSettings } from "../generated/HadesSettings";
import type { HadesStartPosition } from "../generated/HadesStartPosition";
import type { NoAttempts } from "../generated/NoAttempts";
import type { NoAttemptsAction } from "../generated/NoAttemptsAction";
import type { TreacherousDomainSettings } from "../generated/TreacherousDomainSettings";
import type { LowCpu } from "../generated/LowCpu";
import type { QuarantineSettings } from "../generated/QuarantineSettings";
import type { EternalBlacklightSettings } from "../generated/EternalBlacklightSettings";
import type { EbgBoosterPriority } from "../generated/EbgBoosterPriority";
import type { QuarantineStartPosition } from "../generated/QuarantineStartPosition";
import type { TrinityTrialsSettings } from "../generated/TrinityTrialsSettings";
import type { VortexOfTerrorSettings } from "../generated/VortexOfTerrorSettings";
import type { VortexOfGreedSettings } from "../generated/VortexOfGreedSettings";
import type { LabyrinthSettings } from "../generated/LabyrinthSettings";
import type { LabMap } from "../generated/LabMap";
import type { LabZone } from "../generated/LabZone";
import type { LowGateSettings } from "../generated/LowGateSettings";
import { LASERS } from "./npc-killer";
import type { VoyagersAscentSettings } from "../generated/VoyagersAscentSettings";
import type { GauntletOfPlutusSettings } from "../generated/GauntletOfPlutusSettings";
import type { MimesisMutinySettings } from "../generated/MimesisMutinySettings";
import type { FiestaGateSettings } from "../generated/FiestaGateSettings";
import type { ApotheosisEntryMap } from "../generated/ApotheosisEntryMap";
import type { KristallonApotheosisSettings } from "../generated/KristallonApotheosisSettings";
import type { DeepSpaceEchoesSettings } from "../generated/DeepSpaceEchoesSettings";
import type { DseBossOrder } from "../generated/DseBossOrder";
import type { DseDefenseOrder } from "../generated/DseDefenseOrder";
import type { DseDestroyAllOrder } from "../generated/DseDestroyAllOrder";
import type { DseMode } from "../generated/DseMode";
import { useClient } from "../client";
import type { GameDetails } from "../generated/GameDetails";
import type { GateRow } from "../generated/GateRow";
import type { HangarView } from "../generated/HangarView";
import {
  Cell,
  Checkbox,
  Choice,
  Info,
  NumberField,
  Section,
  type Setter,
  ShipModeField,
  keys,
  sub,
  SubLabel,
  TableHead,
  TextRow,
  Toggles,
  Table,
  cellSmall,
  narrowOnly,
  wideOnly,
} from "./fields";
import type { InfoKey } from "./info";
import { withItem } from "../ui/list";
import { MODULES } from "./scheduler";
import { hangarName } from "./farming";
import { BareCheckbox } from "../ui/checkbox";

/** The gates: settings key, name, the gate builder's name, default priority. */
const GATES = [
  ["alpha", "Alpha", "alpha"],
  ["beta", "Beta", "beta"],
  ["gamma", "Gamma", "gamma"],
  ["delta", "Delta", "delta"],
  ["epsilon", "Epsilon", "epsilon"],
  ["zeta", "Zeta", "zeta"],
  ["kappa", "Kappa", "kappa"],
  ["lambda", "Lambda", "lambda"],
  ["kronos", "Kronos", "kronos"],
  ["kuiper", "Kuiper", "streuner"],
].map(([key = "", name = "", mode = ""], i) => ({ key, name, mode, priority: 100 + 10 * i }));

/** The levels (difficulties) of Voyager's Ascent and Trinity Trials, 0 the hardest open. */
const LEVELS = ["Hardest available", "Easy", "Normal", "Hard", "Expert", "Nightmare"];

export function VoyagersAscent({
  v,
  set,
}: {
  v: VoyagersAscentSettings;
  set: Setter<VoyagersAscentSettings>;
}) {
  return (
    <Section title="Voyager's Ascent">
      <Choice
        label="Difficulty level"
        info="voyagersAscent.difficultyLevel"
        width="w-44"
        value={v.difficultyLevel}
        options={LEVELS.map((_, i) => i)}
        name={(o) => LEVELS[o] ?? String(o)}
        onChange={(o) => o !== null && set({ difficultyLevel: o })}
      />
      <Checkbox
        checked={v.logStatus}
        info="voyagersAscent.logStatus"
        onChange={(logStatus) => set({ logStatus })}
      >
        Log status
      </Checkbox>
      <GateCombatFields v={v} set={set} info="voyagersAscent.cornerRule" />
      <NoAttemptsFields
        title="Action when out of attempts"
        info={{
          title: "voyagersAscent.noAttempts",
          action: "voyagersAscent.noAttempts.action",
          pauseS: "voyagersAscent.noAttempts.pauseS",
          profile: "voyagersAscent.noAttempts.profile",
          module: "voyagersAscent.noAttempts.module",
          recheckS: "voyagersAscent.noAttempts.recheckS",
        }}
        n={v.noAttempts}
        set={sub(set, "noAttempts")}
      />
    </Section>
  );
}

export function VortexOfTerror({
  v,
  set,
}: {
  v: VortexOfTerrorSettings;
  set: Setter<VortexOfTerrorSettings>;
}) {
  return (
    <Section title="Vortex of Terrors">
      <Checkbox checked={v.collectBoxes} onChange={(collectBoxes) => set({ collectBoxes })}>
        Collect gate reward boxes
      </Checkbox>
      <Checkbox
        checked={v.petLootsOddPriority}
        info="vortexOfTerror.petLootsOddPriority"
        onChange={(petLootsOddPriority) => set({ petLootsOddPriority })}
      >
        Pet loots odd-priority boxes
      </Checkbox>
      <Checkbox checked={v.logStatus} onChange={(logStatus) => set({ logStatus })}>
        Log gate status
      </Checkbox>
      <NoAttemptsFields
        title="Action when gate unavailable"
        info={{
          title: "vortexOfTerror.noAttempts",
          action: "vortexOfTerror.noAttempts.action",
          pauseS: "vortexOfTerror.noAttempts.pauseS",
          profile: "vortexOfTerror.noAttempts.profile",
          module: "vortexOfTerror.noAttempts.module",
          recheckS: "vortexOfTerror.noAttempts.recheckS",
        }}
        n={v.noAttempts}
        set={sub(set, "noAttempts")}
      />
    </Section>
  );
}

export function VortexOfGreed({
  v,
  set,
}: {
  v: VortexOfGreedSettings;
  set: Setter<VortexOfGreedSettings>;
}) {
  return (
    <Section title="Vortex of Greed">
      <Checkbox
        checked={v.fightBoss}
        info="vortexOfGreed.fightBoss"
        onChange={(fightBoss) => set({ fightBoss })}
      >
        Fight the Deadly Battleray
      </Checkbox>
      <NumberField
        label="Evacuate at coins"
        info="vortexOfGreed.evacuateAtCoins"
        value={v.evacuateAtCoins}
        min={0}
        max={5000}
        step={10}
        onCommit={(evacuateAtCoins) => set({ evacuateAtCoins })}
      />
      <NumberField
        label="Evacuate with seconds left"
        info="vortexOfGreed.evacuateBelowS"
        value={v.evacuateBelowS}
        min={30}
        max={420}
        step={10}
        onCommit={(evacuateBelowS) => set({ evacuateBelowS })}
      />
    </Section>
  );
}

const LAB_MAPS: Record<LabMap, string> = {
  atlasA: "ATLAS A",
  atlasB: "ATLAS B",
  atlasC: "ATLAS C",
  cygni: "Cygni",
  helvetios: "Helvetios",
  eridani: "Eridani",
  sirius: "Sirius",
  sadatoni: "Sadatoni",
  persei: "Persei",
  volantis: "Volantis",
  alcyone: "Alcyone",
  auriga: "Auriga",
  bootes: "Bootes",
  aquila: "Aquila",
  orion: "Orion",
  maia: "Maia",
};

const LAB_ZONES: Record<LabZone, string> = {
  topLeft: "top left",
  topRight: "top right",
  bottomLeft: "bottom left",
  bottomRight: "bottom right",
};

export function Labyrinth({ l, set }: { l: LabyrinthSettings; set: Setter<LabyrinthSettings> }) {
  return (
    <Section title="Labyrinth module">
      <Checkbox
        checked={l.chaseSynk}
        info="labyrinth.chaseSynk"
        onChange={(chaseSynk) => set({ chaseSynk })}
      >
        Chase Synk
      </Checkbox>
      <Checkbox
        checked={l.chaseSkoll}
        info="labyrinth.chaseSkoll"
        onChange={(chaseSkoll) => set({ chaseSkoll })}
      >
        Chase skoll
      </Checkbox>
      <Toggles
        label="Lab map to travel"
        info="labyrinth.labMaps"
        options={keys(LAB_MAPS)}
        name={(m) => LAB_MAPS[m]}
        value={l.labMaps}
        onToggle={(m, on) => set((now) => ({ labMaps: withItem(now.labMaps, m, on) }))}
      />
      <Toggles
        label="Map zone to travel"
        info="labyrinth.zones"
        options={keys(LAB_ZONES)}
        name={(z) => LAB_ZONES[z]}
        value={l.zones}
        onToggle={(z, on) => set((now) => ({ zones: withItem(now.zones, z, on) }))}
      />
      <NoAttemptsFields
        title="Action when closed"
        info={{
          title: "labyrinth.whenClosed",
          action: "labyrinth.whenClosed.action",
          pauseS: "labyrinth.whenClosed.pauseS",
          profile: "labyrinth.whenClosed.profile",
          module: "labyrinth.whenClosed.module",
          recheckS: "labyrinth.whenClosed",
        }}
        recheck={false}
        n={l.whenClosed}
        set={sub(set, "whenClosed")}
      />
    </Section>
  );
}

export function LowGate({ l, set }: { l: LowGateSettings; set: Setter<LowGateSettings> }) {
  return (
    <Section title="LoW Gate">
      <Checkbox checked={l.waitForMembers} onChange={(waitForMembers) => set({ waitForMembers })}>
        Wait for group members
      </Checkbox>
      <Checkbox checked={l.deadWeightMode} onChange={(deadWeightMode) => set({ deadWeightMode })}>
        Just park inside (dead weight)
      </Checkbox>
      <Choice
        label="Relay charging ammo"
        value={l.relayAmmo}
        options={LASERS}
        onChange={(relayAmmo) => relayAmmo && set({ relayAmmo })}
      />
    </Section>
  );
}

export function TrinityTrials({
  t,
  set,
}: {
  t: TrinityTrialsSettings;
  set: Setter<TrinityTrialsSettings>;
}) {
  return (
    <Section title="Trinity Trials">
      <Choice
        label="Difficulty"
        info="trinityTrials.difficulty"
        width="w-44"
        value={t.difficulty}
        options={LEVELS.map((_, i) => i)}
        name={(o) => LEVELS[o] ?? String(o)}
        onChange={(o) => o !== null && set({ difficulty: o })}
      />
      <Checkbox
        checked={t.logStatus}
        info="trinityTrials.logStatus"
        onChange={(logStatus) => set({ logStatus })}
      >
        Log status
      </Checkbox>
      <GateCombatFields v={t} set={set} info="trinityTrials.cornerRule" />
      <NoAttemptsFields
        title="Action when no keys"
        info={{
          title: "trinityTrials.noAttempts",
          action: "trinityTrials.noAttempts.action",
          pauseS: "trinityTrials.noAttempts.pauseS",
          profile: "trinityTrials.noAttempts.profile",
          module: "trinityTrials.noAttempts.module",
          recheckS: "trinityTrials.noAttempts.recheckS",
        }}
        n={t.noAttempts}
        set={sub(set, "noAttempts")}
      />
    </Section>
  );
}

export function GauntletOfPlutus({
  v,
  set,
}: {
  v: GauntletOfPlutusSettings;
  set: Setter<GauntletOfPlutusSettings>;
}) {
  return (
    <Section title="Gauntlet of Plutus">
      <Checkbox
        checked={v.easyVersion}
        info="gauntletOfPlutus.easyVersion"
        onChange={(easyVersion) => set({ easyVersion })}
      >
        Easy mode
      </Checkbox>
      <ShipModeField
        label="Kill burst config"
        info="gauntletOfPlutus.endGateConfig"
        value={v.endGateConfig}
        onChange={(endGateConfig) => set({ endGateConfig })}
      />
      <Checkbox
        checked={v.autoEmp}
        info="gauntletOfPlutus.autoEmp"
        onChange={(autoEmp) => set({ autoEmp })}
      >
        Auto EMP
      </Checkbox>
      <Checkbox
        checked={v.collectAfterWave}
        onChange={(collectAfterWave) => set({ collectAfterWave })}
      >
        Collect after each wave
      </Checkbox>
      <Checkbox
        checked={v.logStatus}
        info="gauntletOfPlutus.logStatus"
        onChange={(logStatus) => set({ logStatus })}
      >
        Log status
      </Checkbox>
      <GateCombatFields v={v} set={set} info="gauntletOfPlutus.cornerRule" />
    </Section>
  );
}

export function MimesisMutiny({
  m,
  set,
}: {
  m: MimesisMutinySettings;
  set: Setter<MimesisMutinySettings>;
}) {
  return (
    <Section title="Mimesis Mutiny">
      <Checkbox
        checked={m.collectBoxes}
        info="mimesisMutiny.collectBoxes"
        onChange={(collectBoxes) => set({ collectBoxes })}
      >
        Collect boxes while farming keys
      </Checkbox>
      <NumberField
        label="Leave below HP (%)"
        info="mimesisMutiny.leaveBelowHpPercent"
        value={m.leaveBelowHpPercent}
        min={0}
        max={100}
        step={5}
        onCommit={(leaveBelowHpPercent) => set({ leaveBelowHpPercent })}
      />
      <NumberField
        label="Collect while fighting (radius)"
        info="mimesisMutiny.collectWhileFighting"
        value={m.collectWhileFighting}
        min={0}
        max={1000}
        step={50}
        onCommit={(collectWhileFighting) => set({ collectWhileFighting })}
      />
      <NumberField
        label="Rotate elites every (ms)"
        info="mimesisMutiny.rotateElitesMs"
        value={m.rotateElitesMs}
        min={0}
        max={30000}
        step={500}
        onCommit={(rotateElitesMs) => set({ rotateElitesMs })}
      />
      <NumberField
        label="Energy Leech after (minutes)"
        info="mimesisMutiny.leechAfterMin"
        value={m.leechAfterMin}
        min={-1}
        max={45}
        onCommit={(leechAfterMin) => set({ leechAfterMin })}
      />
      <NumberField
        label="Energy Leech below HP (%)"
        info="mimesisMutiny.leechBelowHpPercent"
        value={m.leechBelowHpPercent}
        min={5}
        max={100}
        step={5}
        onCommit={(leechBelowHpPercent) => set({ leechBelowHpPercent })}
      />
      <Checkbox
        checked={m.useJumpCpu}
        info="mimesisMutiny.useJumpCpu"
        onChange={(useJumpCpu) => set({ useJumpCpu })}
      >
        Jump home with the Jump CPU
      </Checkbox>
      <ShipModeField
        label="After the run"
        info="mimesisMutiny.endMode"
        value={m.endMode}
        onChange={(endMode) => set({ endMode })}
      />
      <NumberField
        label="Go to the entrance this early (s)"
        info="mimesisMutiny.startTravelS"
        value={m.startTravelS}
        min={0}
        max={900}
        step={10}
        onCommit={(startTravelS) => set({ startTravelS })}
      />
      <NumberField
        label="Wait distance"
        info="mimesisMutiny.followRadius"
        value={m.followRadius}
        min={200}
        max={1200}
        step={50}
        onCommit={(followRadius) => set({ followRadius })}
      />
      <Checkbox
        checked={m.logStatus}
        info="mimesisMutiny.logStatus"
        onChange={(logStatus) => set({ logStatus })}
      >
        Log status
      </Checkbox>
      <GateCombatFields v={m} set={set} info="mimesisMutiny.cornerRule" />
      <NoAttemptsFields
        title="Between escorts"
        info={{
          title: "mimesisMutiny.noAttempts",
          action: "mimesisMutiny.noAttempts.action",
          pauseS: "mimesisMutiny.noAttempts.pauseS",
          profile: "mimesisMutiny.noAttempts.profile",
          module: "mimesisMutiny.noAttempts.module",
          recheckS: "mimesisMutiny.noAttempts.recheckS",
        }}
        n={m.noAttempts}
        set={sub(set, "noAttempts")}
      />
    </Section>
  );
}

const ENTRY_MAPS: Record<ApotheosisEntryMap, string> = {
  ownFaction: "Own company (1-1 / 2-1 / 3-1)",
  map11: "1-1",
  map21: "2-1",
  map31: "3-1",
};

export function KristallonApotheosis({
  k,
  set,
}: {
  k: KristallonApotheosisSettings;
  set: Setter<KristallonApotheosisSettings>;
}) {
  return (
    <Section title="Kristallon Apotheosis">
      <Checkbox checked={k.farmPoints} onChange={(farmPoints) => set({ farmPoints })}>
        Participate in farming
      </Checkbox>
      <Checkbox checked={k.enterBoss} onChange={(enterBoss) => set({ enterBoss })}>
        Participate in boss fights
      </Checkbox>
      <Choice
        label="Boss entry map"
        info="kristallonApotheosis.entryMap"
        width="w-56"
        value={k.entryMap}
        names={ENTRY_MAPS}
        onChange={(o) => o && set({ entryMap: o })}
      />
      <NoAttemptsFields
        title="When event is inactive or waiting"
        n={k.inactive}
        set={sub(set, "inactive")}
      />
    </Section>
  );
}

/** The Fiesta Gate's tiers, 0 the hardest unlocked. */
const TIERS = [
  "Hardest difficulty available",
  "Tranquil",
  "Standard",
  "Fierce",
  "Savage",
  "Mythic",
];

export function FiestaGate({ v, set }: { v: FiestaGateSettings; set: Setter<FiestaGateSettings> }) {
  return (
    <Section title="Fiesta Gate">
      <Choice
        label="Difficulty"
        info="fiestaGate.difficulty"
        width="w-56"
        value={v.difficulty}
        options={TIERS.map((_, i) => i)}
        name={(o) => TIERS[o] ?? String(o)}
        onChange={(o) => o !== null && set({ difficulty: o })}
      />
      <NumberField
        label="Galaxy Coupon reserve"
        info="fiestaGate.couponReserve"
        value={v.couponReserve}
        min={0}
        max={10000}
        onCommit={(couponReserve) => set({ couponReserve })}
      />
      <Checkbox
        checked={v.autoClaimRewards}
        info="fiestaGate.autoClaimRewards"
        onChange={(autoClaimRewards) => set({ autoClaimRewards })}
      >
        Auto-claim rewards
      </Checkbox>
      <Checkbox
        checked={v.logStatus}
        info="fiestaGate.logStatus"
        onChange={(logStatus) => set({ logStatus })}
      >
        Log status
      </Checkbox>
      <GateCombatFields v={v} set={set} info="fiestaGate.cornerRule" />
    </Section>
  );
}

export function TreacherousDomain({
  t,
  set,
}: {
  t: TreacherousDomainSettings;
  set: Setter<TreacherousDomainSettings>;
}) {
  return (
    <Section title="Treacherous Domain">
      <Checkbox checked={t.reenterOnDeath} onChange={(reenterOnDeath) => set({ reenterOnDeath })}>
        Re-enter after dying
      </Checkbox>
      <Checkbox
        checked={t.preferOutpostEntry}
        onChange={(preferOutpostEntry) => set({ preferOutpostEntry })}
      >
        Prefer the outpost entry
      </Checkbox>
    </Section>
  );
}

const HADES_START_POSITIONS: Record<HadesStartPosition, string> = {
  centre: "Centre",
  random: "Random",
  group: "Group",
  one: "1",
  two: "2",
  three: "3",
  four: "4",
  five: "5",
  six: "6",
  seven: "7",
  eight: "8",
};

export function Hades({
  h,
  set,
  details,
}: {
  h: HadesSettings;
  set: Setter<HadesSettings>;
  details: GameDetails | undefined;
}) {
  // A number is [key, label, min, max, step], a switch [key, label].
  const number = (key: keyof HadesSettings, label: string, min: number, max: number, step = 1) => (
    <NumberField
      key={key}
      label={label}
      value={h[key] as number}
      min={min}
      max={max}
      step={step}
      onCommit={(v) => set({ [key]: v })}
    />
  );
  const toggle = (key: keyof HadesSettings, label: string) => (
    <Checkbox key={key} checked={h[key] as boolean} onChange={(v) => set({ [key]: v })}>
      {label}
    </Checkbox>
  );
  return (
    <Section title="Hades Gate">
      {number("repairFromPercent", "Repair range from (%)", 0, 100)}
      {number("repairUntilPercent", "Repair range to (%)", 0, 100)}
      <ShipModeField
        label="End-of-gate config"
        value={h.endGateConfig}
        onChange={(endGateConfig) => set({ endGateConfig })}
      />
      {number("switchEndConfigPercent", "Switch to it below boss HP (%)", 1, 100)}
      {toggle("waitPlayers", "Wait for players")}
      {number("polaritySafeDistance", "Polarity safe distance", 50, 600, 50)}
      <Choice
        label="Start position"
        value={h.startPosition}
        names={HADES_START_POSITIONS}
        onChange={(o) => o && set({ startPosition: o })}
      />
      {number("startRingRadius", "Start ring radius", 0, 2500, 100)}
      {number("arrivalWaitMs", "Wait after a jump, at most (ms)", 0, 10000, 500)}
      {number("kickStragglersS", "Kick a slow member holding up a stage after (s)", 0, 300, 5)}
      {number(
        "kickElsewhereS",
        "Kick a member on another stage or outside the gate after (s)",
        0,
        300,
        5,
      )}
      <GateSpinFields s={h.spin} set={sub(set, "spin")} info="hades.spin" details={details} />
      <SubLabel group>Automatic fixes</SubLabel>
      {toggle("ghostNpcReconnect", "Reconnect on ghost NPCs")}
      {toggle("stuckGateRadiationDeath", "Die in radiation when the gate is stuck")}
      {toggle("wrongGateExit", "Leave a wrong gate")}
      {toggle("polarityFlee", "Flee polarity")}
      {toggle("groupResetOnError", "Reset the group on errors")}
      {toggle("splitInstanceRejoin", "Rejoin when the group is split over two copies of the gate")}
      <SubLabel group>Sticky bomb</SubLabel>
      {toggle("ishEnabled", "Use ISH")}
      {number("ishDelayMs", "ISH delay", 1000, 10000, 500)}
      {toggle("logCombatDiagnostics", "Log combat diagnostics")}
    </Section>
  );
}

/** A gate module's own spinning: on, free energy only, the uridium kept, then its advanced
 * settings; the gate builder's state as last read. */
export function GateSpinFields({
  s,
  set,
  info,
  details,
  abg = false,
  children,
}: {
  s: GateSpinSettings;
  set: Setter<GateSpinSettings>;
  info: InfoKey;
  details: GameDetails | undefined;
  /** Alpha, Beta and Gamma among its gates: the full-sibling rule shown. */
  abg?: boolean;
  /** The module's own spin settings, before the advanced ones. */
  children?: ReactNode;
}) {
  const built = details?.ggGates ?? [];
  return (
    <>
      <SubLabel group info={info}>
        Spinning
      </SubLabel>
      {built.length > 0 && (
        <div className="flex flex-wrap gap-x-5 gap-y-1 text-xs text-muted">
          {built.map((gate) => (
            <span key={gate.name}>
              <span className="text-fg capitalize">{gate.name}</span> {gate.parts}/{gate.total}
              {gate.lives > 0 && `, on the map (${gate.lives} lives)`}
            </span>
          ))}
          <span>
            Free spins <span className="text-fg">{details?.ggFree ?? 0}</span>
          </span>
        </div>
      )}
      <Checkbox
        checked={s.enabled}
        onChange={(enabled) => set({ enabled })}
        info="gateSpin.enabled"
      >
        Spin gates
      </Checkbox>
      {s.enabled && (
        <>
          <Checkbox
            checked={s.energyOnly}
            onChange={(energyOnly) => set({ energyOnly })}
            info="gateSpin.energyOnly"
          >
            Free energy only
          </Checkbox>
          <NumberField
            label="Uridium reserve"
            info="gateSpin.minUri"
            value={s.minUri}
            min={0}
            max={100000000}
            step={100000}
            onCommit={(minUri) => set({ minUri })}
          />
          {children}
          <SubLabel group>Advanced</SubLabel>
          <NumberField
            label="Max spin cost"
            info="gateSpin.maxSpinCost"
            value={s.maxSpinCost}
            min={0}
            max={200}
            step={5}
            onCommit={(maxSpinCost) => set({ maxSpinCost })}
          />
          <Checkbox
            checked={s.useMultiplier}
            onChange={(useMultiplier) => set({ useMultiplier })}
            info="gateSpin.useMultiplier"
          >
            Use multiplier
          </Checkbox>
          <Checkbox
            checked={s.autoPlace}
            onChange={(autoPlace) => set({ autoPlace })}
            info="gateSpin.autoPlace"
          >
            Auto place
          </Checkbox>
          {abg && (
            <Checkbox
              checked={s.spinPastFullSibling}
              onChange={(spinPastFullSibling) => set({ spinPastFullSibling })}
              info="gateSpin.spinPastFullSibling"
            >
              Keep spinning past a full A/B/G gate
            </Checkbox>
          )}
          {(
            [
              ["x100UntilPercent", "Spin x100 until", "gateSpin.x100UntilPercent"],
              ["x10UntilPercent", "Spin x10 until", "gateSpin.x10UntilPercent"],
              ["x5UntilPercent", "Spin x5 until", "gateSpin.x5UntilPercent"],
            ] as const
          ).map(([key, label, tip]) => (
            <NumberField
              key={key}
              label={label}
              info={tip}
              value={s[key]}
              min={0}
              max={100}
              step={5}
              onCommit={(v) => set({ [key]: v })}
            />
          ))}
          <NumberField
            label="Wait between spins (ms)"
            info="gateSpin.waitMs"
            value={s.waitMs}
            min={100}
            max={10000}
            step={100}
            onCommit={(waitMs) => set({ waitMs })}
          />
        </>
      )}
    </>
  );
}

/** The start positions' labels. */
const QZ_START_POSITIONS: Record<QuarantineStartPosition, string> = {
  random: "Random",
  group: "By group position",
  one: "1 - top left",
  two: "2 - middle left",
  three: "3 - bottom left",
  four: "4 - upper left-centre",
  five: "5 - lower left-centre",
  six: "6 - top centre",
  seven: "7 - bottom centre",
  eight: "8 - middle centre",
};

export function Quarantine({ q, set }: { q: QuarantineSettings; set: Setter<QuarantineSettings> }) {
  return (
    <Section title="Quarantine">
      <NumberField
        label="Minimum group members"
        value={q.minGroupMembers}
        min={1}
        max={8}
        onCommit={(minGroupMembers) => set({ minGroupMembers })}
      />
      <NumberField
        label="Wait for more members (s)"
        info="quarantine.waitForMoreS"
        value={q.waitForMoreS}
        min={0}
        max={300}
        step={5}
        onCommit={(waitForMoreS) => set({ waitForMoreS })}
      />
      <NumberField
        label="Pause after a run"
        value={q.postRunPauseS}
        min={0}
        max={600}
        step={5}
        onCommit={(postRunPauseS) => set({ postRunPauseS })}
      />
      <Checkbox checked={q.playSafe} onChange={(playSafe) => set({ playSafe })}>
        Play safe
      </Checkbox>
      <Choice
        label="Start position"
        width="w-56"
        value={q.startPosition}
        names={QZ_START_POSITIONS}
        onChange={(o) => o && set({ startPosition: o })}
      />
      <NumberField
        label="Boss range safety margin"
        value={q.bossSafetyDiff}
        min={0}
        max={0.9}
        step={0.01}
        onCommit={(bossSafetyDiff) => set({ bossSafetyDiff })}
      />
      <Checkbox
        checked={q.attackPlagueRocket}
        onChange={(attackPlagueRocket) => set({ attackPlagueRocket })}
      >
        Attack Plague Rockets
      </Checkbox>
      <Checkbox
        checked={q.useCombatBeacon}
        onChange={(useCombatBeacon) => set({ useCombatBeacon })}
      >
        Use the combat beacon
      </Checkbox>
      <Checkbox
        checked={q.buyPrcBooster}
        info="quarantine.buyPrcBooster"
        onChange={(buyPrcBooster) => set({ buyPrcBooster })}
      >
        Buy PRC booster
      </Checkbox>
      <NumberField
        label="Buy PRC booster below (min)"
        info="quarantine.prcBoosterBuyBelowMin"
        value={q.prcBoosterBuyBelowMin}
        min={0}
        max={1440}
        step={10}
        onCommit={(prcBoosterBuyBelowMin) => set({ prcBoosterBuyBelowMin })}
      />
      <GateCombatFields v={q} set={set} info="quarantine.cornerRule" />
      <LowCpuFields
        low={q.lowCpu}
        confirmInfo="quarantine.lowCpu.confirmS"
        set={(lowCpu) => set({ lowCpu })}
      />
    </Section>
  );
}

/** A CPU gate's "When CPUs run low". */
function LowCpuFields({
  low,
  set,
  confirmInfo,
}: {
  low: LowCpu;
  set: (low: LowCpu) => void;
  confirmInfo?: InfoKey;
}) {
  const profiles = useClient((s) => s.profiles);
  const change = (c: Partial<LowCpu>) => set({ ...low, ...c });
  return (
    <>
      <SubLabel group>When CPUs run low</SubLabel>
      <NumberField
        label="Minimum CPUs to enter"
        value={low.minCpuToEnter}
        min={0}
        max={1000}
        onCommit={(minCpuToEnter) => change({ minCpuToEnter })}
      />
      <NumberField
        label="Confirm out-of-CPUs after (s)"
        info={confirmInfo}
        value={low.confirmS}
        min={5}
        max={300}
        step={5}
        onCommit={(confirmS) => change({ confirmS })}
      />
      <Choice
        label="Action"
        width="w-44"
        value={low.action}
        names={NO_ATTEMPTS_ACTIONS}
        onChange={(o) => o && change({ action: o })}
      />
      <Choice
        label="Fallback profile"
        width="w-44"
        value={low.profile}
        options={profiles.map((p) => p.name)}
        name={(p) => p}
        none="None"
        onChange={(profile) => change({ profile })}
      />
      <Choice
        label="Fallback module"
        width="w-44"
        value={low.module}
        names={MODULES}
        none="None"
        onChange={(m) => change({ module: m })}
      />
    </>
  );
}

/** The Eternal Blacklight's booster kinds. */
const EBG_BOOSTERS: [keyof EbgBoosterPriority, string][] = [
  ["damage", "Damage"],
  ["damageLaser", "Damage laser"],
  ["hitpoints", "Hitpoints"],
  ["speed", "Speed"],
  ["damageRockets", "Damage rockets"],
  ["hitchanceLaser", "Hitchance laser"],
  ["abilityCooldownTime", "Ability cooldown time"],
  ["shield", "Shield"],
];

export function EternalBlacklight({
  e,
  set,
}: {
  e: EternalBlacklightSettings;
  set: Setter<EternalBlacklightSettings>;
}) {
  const priority = (key: keyof EbgBoosterPriority, value: number) =>
    set((now) => ({ boosterPriority: { ...now.boosterPriority, [key]: value } }));
  return (
    <Section title="Eternal Blacklight">
      <Checkbox checked={e.autoBooster} onChange={(autoBooster) => set({ autoBooster })}>
        Buy boosters automatically
      </Checkbox>
      <Table fit>
        <thead className="text-xs text-muted">
          <tr className="border-b border-line">
            <th className="py-1.5 pr-6 font-medium">Booster priority</th>
            <th className="py-1.5 font-medium">Priority</th>
          </tr>
        </thead>
        <tbody>
          {EBG_BOOSTERS.map(([key, name]) => (
            <tr key={key} className="border-b border-line last:border-0">
              <td className="py-1 pr-6">{name}</td>
              <td className="py-1">
                <Cell
                  label={`${name} priority`}
                  value={e.boosterPriority[key]}
                  min={0}
                  max={99}
                  width={cellSmall}
                  onCommit={(value) => priority(key, value)}
                />
              </td>
            </tr>
          ))}
        </tbody>
      </Table>
      <Checkbox checked={e.playSafe} onChange={(playSafe) => set({ playSafe })}>
        Play safe
      </Checkbox>
      <NumberField
        label="Pause after a run"
        value={e.postRunPauseS}
        min={0}
        max={600}
        step={5}
        onCommit={(postRunPauseS) => set({ postRunPauseS })}
      />
      <Checkbox
        checked={e.cloakOutsideGate}
        onChange={(cloakOutsideGate) => set({ cloakOutsideGate })}
      >
        Cloak outside the gate
      </Checkbox>
      <LowCpuFields
        low={e.lowCpu}
        set={(lowCpu) => set({ lowCpu })}
        confirmInfo="eternalBlacklight.lowCpu.confirmS"
      />
      <TextRow
        label="Energy Leech waves"
        value={e.energyLeechWaves}
        trim
        onCommit={(energyLeechWaves) => set({ energyLeechWaves })}
      />
      <NumberField
        label="Suicide at wave"
        value={e.suicideAtWave}
        min={0}
        max={1000}
        onCommit={(suicideAtWave) => set({ suicideAtWave })}
      />
      <ShipModeField
        label="Suicide config"
        value={e.suicideMode}
        onChange={(suicideMode) => set({ suicideMode })}
      />
      <Checkbox
        checked={e.useStrokelightMode}
        onChange={(useStrokelightMode) => set({ useStrokelightMode })}
      >
        Use a Strokelight config
      </Checkbox>
      <ShipModeField
        label="Strokelight config"
        value={e.strokelightMode}
        onChange={(strokelightMode) => set({ strokelightMode })}
      />
      <NumberField
        label="Strokelight config below HP"
        value={e.strokelightHpShare}
        min={0.05}
        max={0.3}
        step={0.01}
        onCommit={(strokelightHpShare) => set({ strokelightHpShare })}
      />
      <Checkbox
        checked={e.doubleLockOnSpawn}
        onChange={(doubleLockOnSpawn) => set({ doubleLockOnSpawn })}
        info="eternalBlacklight.doubleLockOnSpawn"
      >
        Double lock Strokelight on spawn
      </Checkbox>
      <Checkbox
        checked={e.cornerRule}
        onChange={(cornerRule) => set({ cornerRule })}
        info="eternalBlacklight.cornerRule"
      >
        Leave cornered NPCs for last
      </Checkbox>
      <NumberField
        label="Corner attack radius"
        info="eternalBlacklight.cornerAttackRadius"
        value={e.cornerAttackRadius}
        min={300}
        max={1000}
        step={5}
        onCommit={(cornerAttackRadius) => set({ cornerAttackRadius })}
      />
      <Checkbox
        checked={e.splitUberKristallons}
        onChange={(splitUberKristallons) => set({ splitUberKristallons })}
        info="eternalBlacklight.splitUberKristallons"
      >
        Split Uber Kristallons into different corners
      </Checkbox>
    </Section>
  );
}

/** "Energy Leech waves": a list of waves, saved when typing is done. */
export function GateCombatFields({
  v,
  set,
  info,
}: {
  v: { cornerRule: boolean };
  set: (c: { cornerRule?: boolean }) => void;
  info?: InfoKey;
}) {
  return (
    <Checkbox checked={v.cornerRule} info={info} onChange={(cornerRule) => set({ cornerRule })}>
      Leave cornered NPCs for last
    </Checkbox>
  );
}

const NO_ATTEMPTS_ACTIONS: Record<NoAttemptsAction, string> = {
  stopBot: "Stop bot",
  pause: "Pause",
  switchProfile: "Switch profile",
  switchModule: "Switch module",
  farmWorkingMap: "Farm working map",
};

/** A gate module's "no attempts" block. */
export function NoAttemptsFields({
  title,
  info,
  recheck = true,
  n,
  set,
}: {
  title: string;
  /** The texts: the block's (`title`) and each field's. */
  info?: Record<"title" | keyof NoAttempts, InfoKey>;
  /** The recheck shown (not where the server says when it opens). */
  recheck?: boolean;
  n: NoAttempts;
  set: Setter<NoAttempts>;
}) {
  const profiles = useClient((s) => s.profiles);
  return (
    <>
      <span className="mt-2 text-xs font-medium text-muted">
        {title}
        {info && (
          <>
            {" "}
            <Info k={info.title} />
          </>
        )}
      </span>
      <Choice
        label="Action"
        info={info?.action}
        width="w-44"
        value={n.action}
        names={NO_ATTEMPTS_ACTIONS}
        onChange={(o) => o && set({ action: o })}
      />
      <NumberField
        label="Pause (s)"
        info={info?.pauseS}
        value={n.pauseS}
        min={60}
        max={86400}
        step={60}
        onCommit={(pauseS) => set({ pauseS })}
      />
      <Choice
        label="Fallback profile"
        info={info?.profile}
        width="w-44"
        value={n.profile}
        options={profiles.map((p) => p.name)}
        name={(p) => p}
        none="None"
        onChange={(profile) => set({ profile })}
      />
      <Choice
        label="Fallback module"
        info={info?.module}
        width="w-44"
        value={n.module}
        names={MODULES}
        none="None"
        onChange={(m) => set({ module: m })}
      />
      {recheck && (
        <NumberField
          label="Recheck (s)"
          info={info?.recheckS}
          value={n.recheckS}
          min={60}
          max={86400}
          step={60}
          onCommit={(recheckS) => set({ recheckS })}
        />
      )}
    </>
  );
}

const DSE_MODES: Record<DseMode, string> = { farm: "Farm", push: "Push" };

const DSE_DEFENSE_ORDERS: Record<DseDefenseOrder, string> = {
  protectAlly: "Protect the ally",
  nearest: "Nearest",
  bossesFirst: "Bosses first",
};

const DSE_BOSS_ORDERS: Record<DseBossOrder, string> = {
  targetOnly: "Target only",
  nearest: "Nearest",
};

const DSE_DESTROY_ALL_ORDERS: Record<DseDestroyAllOrder, string> = {
  missileStormFirst: "Missile-Storm first",
  nearest: "Nearest",
};

const radius = (value: number, info: InfoKey, commit: (v: number) => void) => (
  <NumberField
    label="Radius %"
    info={info}
    value={value}
    min={20}
    max={100}
    step={5}
    onCommit={commit}
  />
);

export function DeepSpaceEchoes({
  d,
  hangars,
  set,
}: {
  d: DeepSpaceEchoesSettings;
  hangars: HangarView[] | undefined;
  set: Setter<DeepSpaceEchoesSettings>;
}) {
  const level = (key: keyof DeepSpaceEchoesSettings, label: string, info: InfoKey) => (
    <NumberField
      label={label}
      info={info}
      value={d[key] as number}
      min={1}
      max={50}
      onCommit={(v) => set({ [key]: v })}
    />
  );
  const check = (key: keyof DeepSpaceEchoesSettings, label: string, info?: InfoKey) => (
    <Checkbox checked={d[key] as boolean} info={info} onChange={(v) => set({ [key]: v })}>
      {label}
    </Checkbox>
  );
  const { defense, killTarget, killAll } = d;
  const setDefense = sub(set, "defense");
  const setKillTarget = sub(set, "killTarget");
  const setKillAll = sub(set, "killAll");
  return (
    <Section title="Deep Space Echoes">
      <Choice
        width="w-44"
        label="Mode"
        info="deepSpaceEchoes.mode"
        value={d.mode}
        names={DSE_MODES}
        onChange={(mode) => mode && set({ mode })}
      />
      {level("farmResetAboveLevel", "Farm reset level", "deepSpaceEchoes.farmResetAboveLevel")}
      {level("farmRestartAtLevel", "Restart at level", "deepSpaceEchoes.farmRestartAtLevel")}
      <NumberField
        label="Uridium reserve"
        info="deepSpaceEchoes.uridiumReserve"
        value={d.uridiumReserve}
        min={0}
        max={100000000}
        step={10000}
        onCommit={(uridiumReserve) => set({ uridiumReserve })}
      />
      <TextRow
        label="Bosses"
        info="deepSpaceEchoes.bossNames"
        value={d.bossNames}
        onCommit={(bossNames) => set({ bossNames })}
      />
      {check(
        "rsbEveryTarget",
        "RSB-75 on every target (timed levels)",
        "deepSpaceEchoes.rsbEveryTarget",
      )}
      {check("stormShieldCharge", "Retreat to recharge shield in storms")}
      {check("diagnostics", "Log diagnostics")}
      {check("leaveWhenDone", "Leave when done", "deepSpaceEchoes.leaveWhenDone")}
      {check("collectCommonChests", "Collect common chests", "deepSpaceEchoes.collectCommonChests")}
      {check("collectRareChests", "Collect rare chests", "deepSpaceEchoes.collectRareChests")}
      {check("collectEpicChests", "Collect epic chests", "deepSpaceEchoes.collectEpicChests")}
      {check(
        "collectLegendaryChests",
        "Collect legendary chests",
        "deepSpaceEchoes.collectLegendaryChests",
      )}
      {check("autoBuyKeys", "Buy keys when needed", "deepSpaceEchoes.autoBuyKeys")}
      {level("pushStopAtLevel", "Push stop level", "deepSpaceEchoes.pushStopAtLevel")}
      <Choice
        label="Preferred ship"
        info="deepSpaceEchoes.shipHangar"
        width="w-56"
        value={d.shipHangar}
        options={[0, ...(hangars ?? []).map((h) => h.id)]}
        name={(id) => (id === 0 ? "None" : hangarName(hangars, id))}
        onChange={(shipHangar) => shipHangar !== null && set({ shipHangar })}
      />
      {check("autoBuyTicket", "Buy entry ticket", "deepSpaceEchoes.autoBuyTicket")}
      <SubLabel group>Defense levels (Command Center / escort)</SubLabel>
      {radius(defense.radiusPercent, "deepSpaceEchoes.defense.radiusPercent", (radiusPercent) =>
        setDefense({ radiusPercent }),
      )}
      <Choice
        width="w-44"
        label="Target order"
        info="deepSpaceEchoes.defense.targetOrder"
        value={defense.targetOrder}
        names={DSE_DEFENSE_ORDERS}
        onChange={(targetOrder) => targetOrder && setDefense({ targetOrder })}
      />
      <NumberField
        label="Wait distance from the ally"
        info="deepSpaceEchoes.defense.waitDistance"
        value={defense.waitDistance}
        min={0}
        max={3000}
        step={100}
        onCommit={(waitDistance) => setDefense({ waitDistance })}
      />
      <Checkbox
        checked={defense.followTransport}
        info="deepSpaceEchoes.defense.followTransport"
        onChange={(followTransport) => setDefense({ followTransport })}
      >
        Fly beside the Transport Ship
      </Checkbox>
      <NumberField
        label="Distance from the Transport Ship"
        info="deepSpaceEchoes.defense.followDistance"
        value={defense.followDistance}
        min={100}
        max={2000}
        step={50}
        onCommit={(followDistance) => setDefense({ followDistance })}
      />
      <Checkbox
        checked={defense.instaShield}
        info="deepSpaceEchoes.defense.instaShield"
        onChange={(instaShield) => setDefense({ instaShield })}
      >
        Insta-shield on Missile-Storm fire
      </Checkbox>
      <SubLabel group>Boss levels (destroy one target)</SubLabel>
      {radius(
        killTarget.radiusPercent,
        "deepSpaceEchoes.killTarget.radiusPercent",
        (radiusPercent) => setKillTarget({ radiusPercent }),
      )}
      <Choice
        width="w-44"
        label="Target order"
        info="deepSpaceEchoes.killTarget.targetOrder"
        value={killTarget.targetOrder}
        names={DSE_BOSS_ORDERS}
        onChange={(targetOrder) => targetOrder && setKillTarget({ targetOrder })}
      />
      <Checkbox
        checked={killTarget.instaShield}
        info="deepSpaceEchoes.killTarget.instaShield"
        onChange={(instaShield) => setKillTarget({ instaShield })}
      >
        Insta-shield on Missile-Storm fire
      </Checkbox>
      <SubLabel group>Destroy-all levels</SubLabel>
      {radius(killAll.radiusPercent, "deepSpaceEchoes.killAll.radiusPercent", (radiusPercent) =>
        setKillAll({ radiusPercent }),
      )}
      <Choice
        width="w-44"
        label="Target order"
        info="deepSpaceEchoes.killAll.targetOrder"
        value={killAll.targetOrder}
        names={DSE_DESTROY_ALL_ORDERS}
        onChange={(targetOrder) => targetOrder && setKillAll({ targetOrder })}
      />
      <Checkbox
        checked={killAll.bossOnly}
        info="deepSpaceEchoes.killAll.bossOnly"
        onChange={(bossOnly) => setKillAll({ bossOnly })}
      >
        Attack only the boss
      </Checkbox>
      <Checkbox
        checked={killAll.instaShield}
        info="deepSpaceEchoes.killAll.instaShield"
        onChange={(instaShield) => setKillAll({ instaShield })}
      >
        Insta-shield on Missile-Storm fire
      </Checkbox>
    </Section>
  );
}

export function GalaxyGate({
  g,
  set,
  row,
  setRow,
  details,
  hangars,
}: {
  g: GalaxyGateSettings;
  set: Setter<GalaxyGateSettings>;
  row: (key: string, priority: number) => GateRow;
  setRow: (key: string, priority: number, change: Partial<GateRow>) => void;
  details: GameDetails | undefined;
  hangars: HangarView[] | undefined;
}) {
  return (
    <Section title="Galaxy Gate">
      <Table>
        <TableHead
          columns={["Gate", "Enabled", "Priority", "Min lives", "Jump out wave", "Lives"]}
          wide={["Lives"]}
        />
        <tbody>
          {GATES.map(({ key, name, mode, priority }) => {
            const r = row(key, priority);
            const lives = details?.ggGates.find((x) => x.name === mode)?.lives;
            return (
              <tr key={key} className="border-b border-line/60">
                <td className="py-1 pr-2">
                  {name}
                  {lives !== undefined && (
                    <span className={`block text-xs text-muted tabular-nums ${narrowOnly}`}>
                      {lives} lives
                    </span>
                  )}
                </td>
                <td className="py-1 pr-2">
                  <BareCheckbox
                    label={`Run ${name}`}
                    checked={r.enabled}
                    onChange={(enabled) => setRow(key, priority, { enabled })}
                  />
                </td>
                <td className="py-1 pr-2">
                  <Cell
                    label={`${name} priority`}
                    value={r.priority}
                    min={0}
                    max={999}
                    width={cellSmall}
                    onCommit={(p) => setRow(key, priority, { priority: p })}
                  />
                </td>
                <td className="py-1 pr-2">
                  <Cell
                    label={`${name} min lives`}
                    value={r.minLives}
                    min={0}
                    max={99}
                    width={cellSmall}
                    onCommit={(minLives) => setRow(key, priority, { minLives })}
                  />
                </td>
                <td className="py-1 pr-2">
                  <Cell
                    label={`${name} jump out wave`}
                    value={r.jumpOutWave}
                    min={0}
                    max={99}
                    width={cellSmall}
                    onCommit={(jumpOutWave) => setRow(key, priority, { jumpOutWave })}
                  />
                </td>
                <td className={`py-1 text-muted tabular-nums ${wideOnly}`}>{lives ?? "–"}</td>
              </tr>
            );
          })}
        </tbody>
      </Table>
      <GateSpinFields
        s={g.spin}
        set={sub(set, "spin")}
        info="galaxyGate.spin"
        details={details}
        abg
      >
        <Checkbox
          checked={g.spinForKronos}
          onChange={(spinForKronos) => set({ spinForKronos })}
          info="galaxyGate.spinForKronos"
        >
          Spin for Kronos
        </Checkbox>
        <Choice
          label="Spin on ship"
          info="galaxyGate.spinShipHangar"
          width="w-56"
          value={g.spinShipHangar}
          options={[0, ...(hangars ?? []).map((h) => h.id)]}
          name={(id) => (id === 0 ? "None" : hangarName(hangars, id))}
          onChange={(spinShipHangar) => spinShipHangar !== null && set({ spinShipHangar })}
        />
      </GateSpinFields>
      <Checkbox checked={g.collectBoxes} onChange={(collectBoxes) => set({ collectBoxes })}>
        Collect boxes
      </Checkbox>
      {g.collectBoxes && (
        <Checkbox
          checked={g.collectBeforeJump}
          onChange={(collectBeforeJump) => set({ collectBeforeJump })}
          info="galaxyGate.collectBeforeJump"
        >
          Collect boxes before the wave jump
        </Checkbox>
      )}
      <Checkbox
        checked={g.dragTopLeft}
        onChange={(dragTopLeft) => set({ dragTopLeft })}
        info="galaxyGate.dragTopLeft"
      >
        Drag the fight to the top-left
      </Checkbox>
      <NumberField
        label="Wait after a gate"
        value={g.postGateWaitS}
        min={0}
        max={300}
        step={5}
        onCommit={(postGateWaitS) => set({ postGateWaitS })}
      />
      <Checkbox
        checked={g.corneredLast}
        onChange={(corneredLast) => set({ corneredLast })}
        info="galaxyGate.corneredLast"
      >
        Leave cornered NPCs for last
      </Checkbox>
      {g.corneredLast && (
        <NumberField
          label="Corner attack radius"
          info="galaxyGate.cornerRadius"
          value={g.cornerRadius}
          min={300}
          max={1000}
          step={5}
          onCommit={(cornerRadius) => set({ cornerRadius })}
        />
      )}
      <Checkbox
        checked={g.avoidWalls}
        onChange={(avoidWalls) => set({ avoidWalls })}
        info="galaxyGate.avoidWalls"
      >
        Circle away from the map walls
      </Checkbox>
      <Checkbox
        checked={g.herdRetreat}
        onChange={(herdRetreat) => set({ herdRetreat })}
        info="galaxyGate.herdRetreat"
      >
        Back off from a herd
      </Checkbox>
      <Checkbox
        checked={g.repairStraightFlee}
        onChange={(repairStraightFlee) => set({ repairStraightFlee })}
        info="galaxyGate.repairStraightFlee"
      >
        Straight repair flee
      </Checkbox>
      <ShipModeField
        label="End-of-gate config"
        value={g.endGateConfig}
        onChange={(endGateConfig) => set({ endGateConfig })}
      />
      <NumberField
        label="End-of-gate early switch HP (%)"
        info="galaxyGate.endGateLeadHpPercent"
        value={g.endGateLeadHpPercent}
        min={0}
        max={100}
        step={5}
        onCommit={(endGateLeadHpPercent) => set({ endGateLeadHpPercent })}
      />
      <NumberField
        label="End-of-gate config after no NPCs for (s)"
        info="galaxyGate.endGateClearS"
        value={g.endGateClearS}
        min={0}
        max={30}
        onCommit={(endGateClearS) => set({ endGateClearS })}
      />
      <Checkbox
        checked={g.stuckRadiationReset}
        onChange={(stuckRadiationReset) => set({ stuckRadiationReset })}
        info="galaxyGate.stuckRadiationReset"
      >
        Reset a stuck gate in the radiation
      </Checkbox>
      {g.stuckRadiationReset && (
        <NumberField
          label="Stuck gate reset after no progress for (s)"
          info="galaxyGate.stuckResetS"
          value={g.stuckResetS}
          min={180}
          max={1800}
          step={30}
          onCommit={(stuckResetS) => set({ stuckResetS })}
        />
      )}
      <Checkbox
        checked={g.logCombatDiagnostics}
        onChange={(logCombatDiagnostics) => set({ logCombatDiagnostics })}
      >
        Log combat diagnostics
      </Checkbox>
    </Section>
  );
}
