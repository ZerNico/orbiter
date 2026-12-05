// The Eternal Blacklight (Hagel) module's settings: general, the Orcus config, the P.E.T., and ten
// bands of 51 waves, each with its NPC table.

import { useState } from "react";
import type { EbgHagelSettings } from "../generated/EbgHagelSettings";
import type { EbgHagelWave } from "../generated/EbgHagelWave";
import type { HagelNpc } from "../generated/HagelNpc";
import type { HagelSafetyCheck } from "../generated/HagelSafetyCheck";
import type { HpRange } from "../generated/HpRange";
import type { NpcRow } from "../generated/NpcRow";
import {
  Checkbox,
  Choice,
  NumberField,
  Section,
  type Setter,
  ShipModeField,
  sub,
  SubLabel,
  TextRow,
} from "./fields";
import type { InfoKey } from "./info";
import { BareCheckbox } from "../ui/checkbox";
import { withItem } from "../ui/list";

/** The Eternal Blacklight's maps: the NPCs seen there make the wave tables. */
const EBG_MAPS = [460, 461, 462, 463, 464, 465];
const BANDS = 10;
const SAFETY: [HagelSafetyCheck, string][] = [
  ["orcus", "Orcus"],
  ["prismaticEndurance", "Prismatic Endurance"],
  ["instaShield", "Insta Shield"],
  ["energyLeech", "Energy Leech"],
  ["radiation", "Radiation"],
];
const NPC_COLUMNS: [keyof HagelNpc, string][] = [
  ["ish", "ISH"],
  ["emp", "EMP"],
  ["hpLink", "HP-Link"],
  ["berserker", "Orcus (Berserker)"],
];

const share = (label: string, value: number, onCommit: (v: number) => void, info?: InfoKey) => (
  <NumberField
    label={label}
    info={info}
    value={value}
    min={0}
    max={1}
    step={0.01}
    onCommit={onCommit}
  />
);

function Range({
  label,
  value,
  set,
}: {
  label: string;
  value: HpRange;
  set: (r: HpRange) => void;
}) {
  return (
    <div className="flex gap-3">
      {share(`${label} from`, value.min, (min) => set({ ...value, min }))}
      {share(`${label} to`, value.max, (max) => set({ ...value, max }))}
    </div>
  );
}

export function EbgHagel({
  h,
  npcs,
  set,
}: {
  h: EbgHagelSettings;
  npcs: Record<string, NpcRow>;
  set: Setter<EbgHagelSettings>;
}) {
  const [band, setBand] = useState(0);
  const g = h.general;
  const pet = h.pet;
  const general = sub(set, "general");
  const petSet = sub(set, "pet");
  const abilitySet = sub(set, "ability");
  const wave = h.waves[band];
  const waveSet: Setter<EbgHagelWave> = (c) =>
    set((now) => ({
      waves: now.waves.map((w, i) =>
        i === band ? { ...w, ...(typeof c === "function" ? c(w) : c) } : w,
      ),
    }));
  const names = Object.keys(npcs)
    .filter((k) => npcs[k]?.maps.some((m) => EBG_MAPS.includes(m)))
    .concat(Object.keys(wave?.npcs ?? {}))
    .filter((k, i, all) => all.indexOf(k) === i)
    .toSorted();
  return (
    <>
      <Section title="Eternal Blacklight (Hagel)">
        <ShipModeField
          label="Collect config"
          value={g.collectMode}
          onChange={(collectMode) => general({ collectMode })}
        />
        <NumberField
          label="Suicide at wave"
          value={g.suicideWave}
          min={1}
          max={1000}
          onCommit={(suicideWave) => general({ suicideWave })}
        />
        {share(
          "Prepare collect mode below NPC HP",
          g.modePrepHpShare,
          (modePrepHpShare) => general({ modePrepHpShare }),
          "eternalBlacklightHagel.general.modePrepHpShare",
        )}
        <Checkbox
          checked={g.modeReadyStandoff}
          info="eternalBlacklightHagel.general.modeReadyStandoff"
          onChange={(modeReadyStandoff) => general({ modeReadyStandoff })}
        >
          Hold the kill until the mode is confirmed
        </Checkbox>
        <NumberField
          label="Standoff radius while waiting"
          value={g.modeReadyRadius}
          min={800}
          max={5000}
          step={100}
          onCommit={(modeReadyRadius) => general({ modeReadyRadius })}
        />
        <NumberField
          label="Give up holding the kill after"
          info="eternalBlacklightHagel.general.modeReadyTimeoutS"
          value={g.modeReadyTimeoutS}
          min={0}
          max={300}
          step={5}
          onCommit={(modeReadyTimeoutS) => general({ modeReadyTimeoutS })}
        />
        <ShipModeField
          label="Suicide config"
          value={g.suicideMode}
          onChange={(suicideMode) => general({ suicideMode })}
        />
        <TextRow
          label="HP leech waves"
          value={g.hpLeechWaves}
          trim
          onCommit={(hpLeechWaves) => general({ hpLeechWaves })}
        />
        <Checkbox
          checked={g.autoCloaking}
          info="eternalBlacklightHagel.general.autoCloaking"
          onChange={(autoCloaking) => general({ autoCloaking })}
        >
          Cloak outside the gate
        </Checkbox>
        <Checkbox
          checked={g.buyCloak}
          info="eternalBlacklightHagel.general.buyCloak"
          onChange={(buyCloak) => general({ buyCloak })}
        >
          Buy a CL04K-XS when none is stocked
        </Checkbox>
        <Checkbox
          checked={g.aggressiveFollowing}
          onChange={(aggressiveFollowing) => general({ aggressiveFollowing })}
        >
          Follow NPCs aggressively
        </Checkbox>
        <NumberField
          label="Stop following aggressively at wave"
          value={g.waveStopAggressiveFollow}
          min={1}
          max={1000}
          onCommit={(waveStopAggressiveFollow) => general({ waveStopAggressiveFollow })}
        />
        <Checkbox
          checked={g.dodgeAfterAbility}
          onChange={(dodgeAfterAbility) => general({ dodgeAfterAbility })}
        >
          Dodge after an ability
        </Checkbox>
        <Checkbox
          checked={g.onlyKillTableNpcs}
          info="eternalBlacklightHagel.general.onlyKillTableNpcs"
          onChange={(onlyKillTableNpcs) => general({ onlyKillTableNpcs })}
        >
          Only kill NPCs ticked in the table
        </Checkbox>
        <Checkbox
          checked={g.logOrbitDiagnostics}
          onChange={(logOrbitDiagnostics) => general({ logOrbitDiagnostics })}
        >
          Log orbit diagnostics
        </Checkbox>
        <Checkbox
          checked={g.logSmartItems}
          info="eternalBlacklightHagel.general.logSmartItems"
          onChange={(logSmartItems) => general({ logSmartItems })}
        >
          Log ability decisions
        </Checkbox>
      </Section>
      <Section title="Ability">
        <Checkbox checked={h.ability.enabled} onChange={(enabled) => abilitySet({ enabled })}>
          Enabled
        </Checkbox>
        <Choice
          label="Config while Orcus runs out"
          value={h.ability.cooldownConfig}
          options={[1, 2]}
          name={String}
          onChange={(o) => o !== null && abilitySet({ cooldownConfig: o })}
        />
      </Section>
      <Section title="Pet settings">
        <Checkbox
          checked={pet.enabled}
          info="eternalBlacklightHagel.pet.enabled"
          onChange={(enabled) => petSet({ enabled })}
        >
          Manage the pet from this module
        </Checkbox>
        {share("Fire HP-Link below hero HP", pet.hpLinkHeroHpShare, (hpLinkHeroHpShare) =>
          petSet({ hpLinkHeroHpShare }),
        )}
        {share(
          "Minimum pet HP to link",
          pet.hpLinkMinPetHpShare,
          (hpLinkMinPetHpShare) => petSet({ hpLinkMinPetHpShare }),
          "eternalBlacklightHagel.pet.hpLinkMinPetHpShare",
        )}
        <NumberField
          label="HP-Link max distance"
          info="eternalBlacklightHagel.pet.hpLinkMaxDistance"
          value={pet.hpLinkMaxDistance}
          min={0}
          max={20000}
          step={100}
          onCommit={(hpLinkMaxDistance) => petSet({ hpLinkMaxDistance })}
        />
        <Checkbox
          checked={pet.hpLinkEveryTarget}
          info="eternalBlacklightHagel.pet.hpLinkEveryTarget"
          onChange={(hpLinkEveryTarget) => petSet({ hpLinkEveryTarget })}
        >
          Link on any target
        </Checkbox>
        <>
          <SubLabel info="eternalBlacklightHagel.pet.safetyChecks">
            Skip HP-Link while these are active
          </SubLabel>
          {SAFETY.map(([check, name]) => (
            <Checkbox
              key={check}
              checked={pet.safetyChecks.includes(check)}
              onChange={(on) =>
                petSet((now) => ({ safetyChecks: withItem(now.safetyChecks, check, on) }))
              }
            >
              {name}
            </Checkbox>
          ))}
        </>
        <Checkbox
          checked={pet.useComboRepair}
          info="eternalBlacklightHagel.pet.useComboRepair"
          onChange={(useComboRepair) => petSet({ useComboRepair })}
        >
          Combo Repair while retreating
        </Checkbox>
        {share("Combo Repair below hero HP", pet.comboHeroHpShare, (comboHeroHpShare) =>
          petSet({ comboHeroHpShare }),
        )}
        <Checkbox
          checked={pet.stayInFightDuringLink}
          info="eternalBlacklightHagel.pet.stayInFightDuringLink"
          onChange={(stayInFightDuringLink) => petSet({ stayInFightDuringLink })}
        >
          Keep fighting during HP-Link
        </Checkbox>
        <Checkbox
          checked={pet.useRepairGear}
          onChange={(useRepairGear) => petSet({ useRepairGear })}
        >
          Repair the pet
        </Checkbox>
        {share("Repair pet below", pet.repairBelowPetHpShare, (repairBelowPetHpShare) =>
          petSet({ repairBelowPetHpShare }),
        )}
      </Section>
      <Section title="Wave settings" wide>
        <Choice
          label="Waves"
          width="w-64"
          value={band}
          options={Array.from({ length: BANDS }, (_, i) => i)}
          name={(o) => `NPC settings for waves ${o * 51 + 1}–${o * 51 + 51}`}
          onChange={(o) => o !== null && setBand(o)}
        />
        {wave && <Wave w={wave} names={names} set={waveSet} />}
      </Section>
    </>
  );
}

function Wave({ w, names, set }: { w: EbgHagelWave; names: string[]; set: Setter<EbgHagelWave> }) {
  const tick = (name: string, key: keyof HagelNpc, on: boolean) => {
    const row: HagelNpc = w.npcs[name] ?? {
      ish: false,
      emp: false,
      hpLink: false,
      berserker: false,
    };
    set((now) => ({ npcs: { ...now.npcs, [name]: { ...(now.npcs[name] ?? row), [key]: on } } }));
  };
  return (
    <>
      <Checkbox
        checked={w.useCustomRepairRange}
        onChange={(useCustomRepairRange) => set({ useCustomRepairRange })}
      >
        Use a custom repair range
      </Checkbox>
      <Range
        label="Repair range"
        value={w.repairHpRange}
        set={(repairHpRange) => set({ repairHpRange })}
      />
      <Checkbox checked={w.useSpecialIsh} onChange={(useSpecialIsh) => set({ useSpecialIsh })}>
        Use ISH in this range
      </Checkbox>
      {share("ISH below own HP", w.ishHpShare, (ishHpShare) => set({ ishHpShare }))}
      <Checkbox checked={w.useSpecialEmp} onChange={(useSpecialEmp) => set({ useSpecialEmp })}>
        Use EMP in this range
      </Checkbox>
      {share("EMP below own HP", w.empHpShare, (empHpShare) => set({ empHpShare }))}
      <Checkbox
        checked={w.useSpecialHpLink}
        onChange={(useSpecialHpLink) => set({ useSpecialHpLink })}
      >
        Use HP-Link in this range
      </Checkbox>
      <Checkbox
        checked={w.finishWounded}
        info="eternalBlacklightHagel.waves.finishWounded"
        onChange={(finishWounded) => set({ finishWounded })}
      >
        Finish wounded targets through repair
      </Checkbox>
      {share("Finish below target HP", w.finishTargetBelowHpShare, (finishTargetBelowHpShare) =>
        set({ finishTargetBelowHpShare }),
      )}
      {share(
        "Only finish above own HP",
        w.finishMinHeroHpShare,
        (finishMinHeroHpShare) => set({ finishMinHeroHpShare }),
        "eternalBlacklightHagel.waves.finishMinHeroHpShare",
      )}
      <NumberField
        label="Finisher orbit radius"
        info="eternalBlacklightHagel.waves.finishRadius"
        value={w.finishRadius}
        min={100}
        max={700}
        step={10}
        onCommit={(finishRadius) => set({ finishRadius })}
      />
      <Checkbox
        checked={w.useUberKristallonRepair}
        info="eternalBlacklightHagel.waves.useUberKristallonRepair"
        onChange={(useUberKristallonRepair) => set({ useUberKristallonRepair })}
      >
        Special repair range for UberKristallons
      </Checkbox>
      <Range
        label="UberKristallon repair range"
        value={w.uberKristallonHpRange}
        set={(uberKristallonHpRange) => set({ uberKristallonHpRange })}
      />
      <Checkbox
        checked={w.carefulWithUberKristallon}
        info="eternalBlacklightHagel.waves.carefulWithUberKristallon"
        onChange={(carefulWithUberKristallon) => set({ carefulWithUberKristallon })}
      >
        Careful with UberKristallons
      </Checkbox>
      <NumberField
        label="UberKristallon safe radius"
        info="eternalBlacklightHagel.waves.uberKristallonSafeRadius"
        value={w.uberKristallonSafeRadius}
        min={600}
        max={4000}
        step={50}
        onCommit={(uberKristallonSafeRadius) => set({ uberKristallonSafeRadius })}
      />
      <Checkbox
        checked={w.useBerserkerMode}
        onChange={(useBerserkerMode) => set({ useBerserkerMode })}
      >
        Use berserker mode
      </Checkbox>
      <NumberField
        label="Berserker from wave"
        value={w.berserkerModeWave}
        min={1}
        max={1000}
        onCommit={(berserkerModeWave) => set({ berserkerModeWave })}
      />
      <table className="text-left">
        <thead className="text-xs text-muted">
          <tr className="border-b border-line">
            <th className="py-1.5 pr-6 font-medium">NPC</th>
            {NPC_COLUMNS.map(([key, name]) => (
              <th key={key} className="py-1.5 pr-4 font-medium">
                {name}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {names.map((name) => (
            <tr key={name} className="border-b border-line last:border-0">
              <td className="py-1 pr-6">{name}</td>
              {NPC_COLUMNS.map(([key, column]) => (
                <td key={key} className="py-1 pr-4">
                  <BareCheckbox
                    label={`${name}: ${column}`}
                    checked={w.npcs[name]?.[key] ?? false}
                    onChange={(on) => tick(name, key, on)}
                  />
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </>
  );
}
