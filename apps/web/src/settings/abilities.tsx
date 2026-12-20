// The Ability Controller's settings and what the Auto Range Detector learnt.

import { Menu, MenuContent, MenuItem, MenuTrigger } from "@ui-sdk/react/menu";
import { RulerIcon } from "lucide-react";
import type { AbilitySettings } from "../generated/AbilitySettings";
import type { LearnedRangeView } from "../generated/LearnedRangeView";
import { popup, popupItem } from "../ui/styles";
import { Checkbox, NumberField, type Setter, SubLabel, sub, Table } from "./fields";
import type { ReactNode } from "react";
import type { InfoKey } from "./info";

/** A share in percent, in steps of 5. */
function Percent({
  label,
  value,
  onCommit,
}: {
  label: string;
  value: number;
  onCommit: (value: number) => void;
}) {
  return <NumberField label={label} value={value} min={0} max={100} step={5} onCommit={onCommit} />;
}

/** A box, and what it needs below it while it's ticked. */
function Flag({
  label,
  info,
  checked,
  onChange,
  children,
}: {
  label: string;
  info?: InfoKey;
  checked: boolean;
  onChange: (on: boolean) => void;
  children?: ReactNode;
}) {
  return (
    <>
      <Checkbox checked={checked} onChange={onChange} info={info}>
        {label}
      </Checkbox>
      {checked && children}
    </>
  );
}

export function Abilities({
  value: a,
  set,
}: {
  value: AbilitySettings;
  set: Setter<AbilitySettings>;
}) {
  const general = sub(set, "general");
  const solace = sub(set, "solace");
  const aegis = sub(set, "aegis");
  const orcus = sub(set, "orcus");
  const citadel = sub(set, "citadel");
  const spearhead = sub(set, "spearhead");
  const berserker = sub(set, "berserker");
  const { general: g, solace: s, citadel: c, berserker: b } = a;
  return (
    <>
      <SubLabel>General (EMP, PLD-8, ISH, Energy Leech)</SubLabel>
      <Flag label="EMP enabled" checked={g.emp} onChange={(emp) => general({ emp })}>
        <Percent
          label="EMP target shield threshold"
          value={g.empThresholdPercent}
          onCommit={(empThresholdPercent) => general({ empThresholdPercent })}
        />
        <Percent
          label="EMP when my HP below"
          value={g.empHeroHpBelowPercent}
          onCommit={(empHeroHpBelowPercent) => general({ empHeroHpBelowPercent })}
        />
      </Flag>
      <Flag label="PLD-8 enabled" checked={g.pld8} onChange={(pld8) => general({ pld8 })}>
        <Percent
          label="PLD-8 min HP"
          value={g.pld8MinHpPercent}
          onCommit={(pld8MinHpPercent) => general({ pld8MinHpPercent })}
        />
      </Flag>
      <Flag label="ISH on HP enabled" checked={g.ish} onChange={(ish) => general({ ish })}>
        <Percent
          label="ISH HP threshold"
          value={g.ishHpPercent}
          onCommit={(ishHpPercent) => general({ ishHpPercent })}
        />
      </Flag>
      <Flag
        label="Energy Leech enabled"
        checked={g.energyLeech}
        onChange={(energyLeech) => general({ energyLeech })}
      >
        <Percent
          label="Energy Leech HP threshold"
          value={g.energyLeechHpPercent}
          onCommit={(energyLeechHpPercent) => general({ energyLeechHpPercent })}
        />
      </Flag>

      <SubLabel group>Solace Ability</SubLabel>
      <Flag
        label="Use Solace on me"
        info="behaviours.abilities.solace.healSelf"
        checked={s.healSelf}
        onChange={(healSelf) => solace({ healSelf })}
      >
        <Percent
          label="Solace HP threshold"
          value={s.hpPercent}
          onCommit={(hpPercent) => solace({ hpPercent })}
        />
      </Flag>
      <Flag
        label="Use Solace for group members"
        info="behaviours.abilities.solace.healGroup"
        checked={s.healGroup}
        onChange={(healGroup) => solace({ healGroup })}
      >
        <Percent
          label="Solace group HP threshold"
          value={s.groupHpPercent}
          onCommit={(groupHpPercent) => solace({ groupHpPercent })}
        />
      </Flag>

      <SubLabel group>Aegis Ability</SubLabel>
      <Flag
        label="Use Aegis hull repair for group members"
        info="behaviours.abilities.aegis.healGroup"
        checked={a.aegis.healGroup}
        onChange={(healGroup) => aegis({ healGroup })}
      >
        <Percent
          label="Aegis group HP threshold"
          value={a.aegis.groupHpPercent}
          onCommit={(groupHpPercent) => aegis({ groupHpPercent })}
        />
      </Flag>

      <SubLabel group>Orcus Ability</SubLabel>
      <Flag
        label="Use Orcus Assimilate"
        checked={a.orcus.enabled}
        onChange={(enabled) => orcus({ enabled })}
      >
        <Percent
          label="Orcus HP threshold"
          value={a.orcus.hpPercent}
          onCommit={(hpPercent) => orcus({ hpPercent })}
        />
      </Flag>

      <SubLabel group>Citadel / Citadel Plus Ability</SubLabel>
      <Flag
        label="Use Prismatic Endurance"
        info="behaviours.abilities.citadel.prismatic"
        checked={c.prismatic}
        onChange={(prismatic) => citadel({ prismatic })}
      >
        <Percent
          label="Prismatic when HP below"
          value={c.prismaticHpPercent}
          onCommit={(prismaticHpPercent) => citadel({ prismaticHpPercent })}
        />
        <Percent
          label="Prismatic when shield below"
          value={c.prismaticShieldPercent}
          onCommit={(prismaticShieldPercent) => citadel({ prismaticShieldPercent })}
        />
      </Flag>
      <Flag
        label="Use Draw Fire for enemies"
        info="behaviours.abilities.citadel.drawFire"
        checked={c.drawFire}
        onChange={(drawFire) => citadel({ drawFire })}
      >
        <Checkbox
          checked={c.drawFireOnlyOnLeaderAttack}
          info="behaviours.abilities.citadel.drawFireOnlyOnLeaderAttack"
          onChange={(drawFireOnlyOnLeaderAttack) => citadel({ drawFireOnlyOnLeaderAttack })}
        >
          Draw Fire only when the group leader is attacked
        </Checkbox>
      </Flag>
      <Flag
        label="Use Protection (shield the group)"
        info="behaviours.abilities.citadel.protection"
        checked={c.protection}
        onChange={(protection) => citadel({ protection })}
      />

      <SubLabel group>Spearhead / Spearhead Plus Ability</SubLabel>
      <Flag
        label="Use JAMX"
        info="behaviours.abilities.spearhead.jamx"
        checked={a.spearhead.jamx}
        onChange={(jamx) => spearhead({ jamx })}
      />
      <Flag
        label="Use Target Marker"
        info="behaviours.abilities.spearhead.targetMarker"
        checked={a.spearhead.targetMarker}
        onChange={(targetMarker) => spearhead({ targetMarker })}
      />

      <SubLabel group>Berserker Ability</SubLabel>
      <Flag
        label="Use Berserk to attack enemies"
        info="behaviours.abilities.berserker.berserk"
        checked={b.berserk}
        onChange={(berserk) => berserker({ berserk })}
      >
        <NumberField
          label="Berserk: min. enemies on map"
          value={b.berserkMinEnemies}
          min={1}
          max={30}
          onCommit={(berserkMinEnemies) => berserker({ berserkMinEnemies })}
        />
      </Flag>
      <Flag
        label="Use Revenge when players shoot me"
        checked={b.revenge}
        onChange={(revenge) => berserker({ revenge })}
      >
        <NumberField
          label="Revenge: min. players shooting me"
          value={b.revengeMinShooters}
          min={1}
          max={20}
          onCommit={(revengeMinShooters) => berserker({ revengeMinShooters })}
        />
      </Flag>
    </>
  );
}

/** The learned ranges table (shown only: nothing flies by it), with a way to copy a
 * learnt distance into the NPC's radius in the NPC table, when it has a row. */
export function LearnedRanges({
  overall,
  rows,
  radius,
  setRadius,
}: {
  overall: number | null | undefined;
  rows: LearnedRangeView[] | undefined;
  /** The NPC's radius in the profile's NPC table; none: no row. */
  radius: (npc: string) => number | undefined;
  setRadius: (npc: string, radius: number) => void;
}) {
  if (!rows?.length) {
    return <p className="text-xs text-muted">Nothing learnt yet.</p>;
  }
  const head = "py-1.5 pr-2 text-right font-medium";
  const cell = "py-1 pr-2 text-right tabular-nums";
  return (
    <>
      <span className="text-xs text-muted">Learned range: {overall ?? "–"}</span>
      <Table className="text-xs">
        <thead className="text-muted">
          <tr className="border-b border-line">
            <th className="py-1.5 pr-2 font-medium">NPC</th>
            <th className={head}>Our Range</th>
            <th className={head}>Our Max</th>
            <th className={head}>NPC Range</th>
            <th className={head}>NPC Max</th>
            <th className={head}>Samples</th>
            <th aria-label="Radius" />
          </tr>
        </thead>
        <tbody>
          {rows.map((r) => {
            const learnt = learntValues(r);
            const current = radius(r.npc);
            return (
              <tr key={r.npc} className="border-b border-line/60">
                <td className="py-1 pr-2">{r.npc}</td>
                {learnt.map(([label, v]) => (
                  <td key={label} className={cell}>
                    {v ?? "–"}
                  </td>
                ))}
                <td className={cell}>{r.hits + r.npcHits}</td>
                <td className="py-1 text-right">
                  {current !== undefined && learnt.some(([, v]) => v !== undefined) && (
                    <Menu>
                      <MenuTrigger
                        aria-label={`Set ${r.npc}'s radius`}
                        title={`Radius ${current}`}
                        className="rounded px-1 text-muted hover:bg-hover hover:text-fg"
                      >
                        <RulerIcon aria-hidden="true" className="size-3.5" />
                      </MenuTrigger>
                      <MenuContent align="end" className={popup}>
                        {learnt.map(
                          ([label, v]) =>
                            v !== undefined && (
                              <MenuItem
                                key={label}
                                className={popupItem}
                                onSelect={() => setRadius(r.npc, v)}
                              >
                                Radius {v} ({label})
                              </MenuItem>
                            ),
                        )}
                      </MenuContent>
                    </Menu>
                  )}
                </td>
              </tr>
            );
          })}
        </tbody>
      </Table>
    </>
  );
}

/** A row's distances by column; none where no hit was learnt that way. */
function learntValues(r: LearnedRangeView): [string, number | undefined][] {
  const ours = r.hits > 0;
  const theirs = r.npcHits > 0;
  return [
    ["Our Range", ours ? r.reach : undefined],
    ["Our Max", ours ? r.max : undefined],
    ["NPC Range", theirs ? r.npcReach : undefined],
    ["NPC Max", theirs ? r.npcMax : undefined],
  ];
}
