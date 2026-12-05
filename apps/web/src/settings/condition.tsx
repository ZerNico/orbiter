// A condition setting: a button that reads the condition out, opening "Edit Condition" with up to
// three clauses, read left to right.

import {
  Dialog,
  DialogBackdrop,
  DialogClose,
  DialogContent,
  DialogTrigger,
} from "@ui-sdk/react/dialog";
import { useState } from "react";
import type { Clause } from "../generated/Clause";
import type { Comparator } from "../generated/Comparator";
import type { Condition } from "../generated/Condition";
import type { Join } from "../generated/Join";
import type { ShipEffect } from "../generated/ShipEffect";
import type { Subject } from "../generated/Subject";
import { buttonClass } from "../ui/button";
import { DialogHeader, dialogBody, dialogFooter } from "../ui/dialog";
import { backdrop, dialog } from "../ui/styles";
import { Choice, keys, NumberField, SubLabel } from "./fields";
import type { InfoKey } from "./info";

const SUBJECTS: Record<Subject, string> = {
  always: "Always",
  heroHpPercent: "Hero HP %",
  heroHp: "Hero HP",
  heroShieldPercent: "Hero shield %",
  heroShield: "Hero shield",
  heroEffectiveHpPercent: "Hero HP+shield %",
  heroIsAttackedByPlayer: "Hero attacked by player",
  heroIsAttackedByNpc: "Hero attacked by NPC",
  heroIsMoving: "Hero is moving",
  enemiesNearby: "Enemies nearby",
  nearestEnemyDistance: "Distance to nearest enemy",
  hasTarget: "Has a target",
  targetHpPercent: "Target HP %",
  targetHp: "Target HP",
  targetShieldPercent: "Target shield %",
  targetShield: "Target shield",
  targetDistance: "Target distance",
  targetIsPlayer: "Target is a player",
  targetIsNpc: "Target is an NPC",
  targetIsAttackingHero: "Target is attacking hero",
  targetIsShooting: "Target is shooting",
  targetIsShootingSomeoneElse: "Target is shooting someone else",
  targetIsMoving: "Target is moving",
  targetSpeed: "Target speed",
  targetShieldRegenerating: "Target shield regenerating",
  targetIsInvulnerable: "Target has Berserker Revenge",
  targetHasPvpProtection: "Target has PvP protection",
  heroHasEffect: "Hero has effect",
  targetHasEffect: "Target has effect",
  petIsEnabled: "Pet is enabled",
};

const NUMERIC: Subject[] = [
  "heroHpPercent",
  "heroHp",
  "heroShieldPercent",
  "heroShield",
  "heroEffectiveHpPercent",
  "enemiesNearby",
  "nearestEnemyDistance",
  "targetHpPercent",
  "targetHp",
  "targetShieldPercent",
  "targetShield",
  "targetDistance",
  "targetSpeed",
];
const EFFECT_SUBJECTS: Subject[] = ["heroHasEffect", "targetHasEffect"];

const COMPARATORS: Record<Comparator, string> = {
  atMost: "is at most",
  below: "is below",
  atLeast: "is at least",
  above: "is above",
  equals: "equals",
  notEquals: "does not equal",
  isTrue: "is true",
  isFalse: "is false",
};
const YES_NO: Comparator[] = ["isTrue", "isFalse"];

const JOINS: Record<Join, string> = { onlyFirst: "only the first", and: "and", or: "or" };

const EFFECTS: Record<ShipEffect, string> = {
  prismaticEndurance: "Prismatic Endurance",
  citadelFortify: "Citadel · fortify",
  citadelProtected: "Citadel · protected by one",
  drawFireVictim: "Draw fire · victim",
  diminisherWeakenShields: "Diminisher · weaken shields",
  lightning: "Lightning",
  solarisIncinerate: "Solaris · incinerate",
  hecateParticleBeam: "Hecate · particle beam",
  mimesisPhaseOut: "Mimesis · phase out",
  prometheusShotLoaded: "Prometheus · shot loaded",
  tartarusSpeedBoost: "Tartarus · speed boost",
  tartarusRapidFire: "Tartarus · rapid fire",
  holoReversalSelf: "Holo reversal · self",
  holoReversalEnemy: "Holo reversal · enemy",
  assimilate: "Assimilate",
  berserkerShieldLink: "Berserker · shield link",
  berserkerBerserk: "Berserker · berserk",
  berserkerRevenge: "Berserker · revenge",
  disruptorRedirect: "Disruptor · redirect",
  disruptorShieldDisarray: "Disruptor · shield disarray",
  disruptorDdol: "Disruptor · DDOL",
  npcIsh: "NPC ISH shield",
  energyLeech: "Energy leech",
  battleRepairBot: "Battle repair bot",
  battleRepairBot2: "Battle repair bot II",
  hpLink: "HP link",
  pvpProtection: "PvP protection",
  markedTargetRed: "Marked target · red",
  markedTargetBlue: "Marked target · blue",
  speedBurstTech: "Speed burst tech",
  antiMineTransmitterTech: "Anti-mine transmitter",
  stickyBomb: "Sticky bomb",
  emperorLordakiumSpawn: "Emperor Lordakium · spawning",
  infection: "Infection",
  polarityPositive: "Polarity · positive",
  polarityNegative: "Polarity · negative",
  polarity: "Polarity",
  bigPumpkinAbility1: "Big pumpkin · ability 1",
  deflectorShield: "Station deflector shield",
  cooldownTimer: "Cooldown timer shown",
  leonovHomeBonus: "Leonov home bonus",
  warpAnimation: "Warping (ship change)",
  warpPowerup: "Warp power-up",
  boxCollecting: "Collecting a box",
  bootyCollecting: "Collecting booty",
};

/** A clause in words: "Hero HP % is below 50 and Target is an NPC is true". */
function clauseText(c: Clause) {
  const subject = SUBJECTS[c.subject];
  const comparator = COMPARATORS[c.comparator];
  if (EFFECT_SUBJECTS.includes(c.subject)) return `${subject} ${EFFECTS[c.effect]} ${comparator}`;
  if (YES_NO.includes(c.comparator)) return `${subject} ${comparator}`;
  return `${subject} ${comparator} ${c.value}`;
}

/** A condition that always holds: a new rule's. */
export const ALWAYS: Condition = {
  first: { subject: "always", comparator: "atMost", value: 50, effect: "prismaticEndurance" },
  join: "onlyFirst",
  second: { subject: "always", comparator: "atMost", value: 50, effect: "prismaticEndurance" },
  secondJoin: "onlyFirst",
  third: { subject: "always", comparator: "atMost", value: 50, effect: "prismaticEndurance" },
};

function conditionText(c: Condition) {
  if (c.first.subject === "always" && c.join === "onlyFirst") return "Always";
  let text = clauseText(c.first);
  if (c.join === "onlyFirst") return text;
  text += ` ${JOINS[c.join]} ${clauseText(c.second)}`;
  if (c.secondJoin === "onlyFirst") return text;
  return `${text} ${JOINS[c.secondJoin]} ${clauseText(c.third)}`;
}

/** The comparator `subject` takes. */
function fitted(subject: Subject, comparator: Comparator): Comparator {
  const numeric = NUMERIC.includes(subject);
  if (numeric === !YES_NO.includes(comparator)) return comparator;
  return numeric ? "atMost" : "isTrue";
}

function ClauseFields({ clause, onChange }: { clause: Clause; onChange: (c: Clause) => void }) {
  const numeric = NUMERIC.includes(clause.subject);
  return (
    <div className="flex flex-wrap items-end gap-3">
      <Choice
        label="When"
        info="condition.subject"
        width="w-64"
        value={clause.subject}
        names={SUBJECTS}
        onChange={(v) => {
          const subject = v ?? "always";
          onChange({ ...clause, subject, comparator: fitted(subject, clause.comparator) });
        }}
      />
      {clause.subject !== "always" && (
        <Choice
          label="Comparison"
          info="condition.comparator"
          value={fitted(clause.subject, clause.comparator)}
          options={numeric ? keys(COMPARATORS).filter((c) => !YES_NO.includes(c)) : YES_NO}
          name={(c) => COMPARATORS[c]}
          onChange={(v) => v && onChange({ ...clause, comparator: v })}
        />
      )}
      {numeric && (
        <NumberField
          label="Value"
          info="condition.value"
          value={clause.value}
          min={0}
          max={10000000}
          onCommit={(value) => onChange({ ...clause, value })}
        />
      )}
      {EFFECT_SUBJECTS.includes(clause.subject) && (
        <Choice
          label="Effect"
          info="condition.effect"
          width="w-64"
          value={clause.effect}
          names={EFFECTS}
          onChange={(v) => v && onChange({ ...clause, effect: v })}
        />
      )}
    </div>
  );
}

function JoinField({
  value,
  info,
  onChange,
}: {
  value: Join;
  info: InfoKey;
  onChange: (join: Join) => void;
}) {
  return (
    <Choice
      label="Combine with"
      info={info}
      value={value}
      names={JOINS}
      onChange={(v) => v && onChange(v)}
    />
  );
}

export function ConditionField({
  label,
  info,
  value,
  onChange,
}: {
  label: string;
  info?: InfoKey;
  value: Condition;
  onChange: (condition: Condition) => void;
}) {
  const [draft, setDraft] = useState(value);
  const set = (change: Partial<Condition>) => setDraft((d) => ({ ...d, ...change }));
  return (
    <div className="flex flex-col gap-1.5">
      <SubLabel info={info}>{label}</SubLabel>
      <Dialog
        onOpenChange={(open) => {
          if (open) setDraft(value);
        }}
      >
        <DialogTrigger className={`${buttonClass()} max-w-full justify-start truncate`}>
          {conditionText(value)}
        </DialogTrigger>
        <DialogBackdrop className={backdrop} />
        <DialogContent className={`${dialog} w-[min(44rem,calc(100vw-2rem))]`}>
          <DialogHeader>Edit Condition</DialogHeader>
          <div className={dialogBody}>
            <ClauseFields clause={draft.first} onChange={(first) => set({ first })} />
            <JoinField
              value={draft.join}
              info="condition.join"
              onChange={(join) => set({ join })}
            />
            {draft.join !== "onlyFirst" && (
              <>
                <h4 className="text-xs font-semibold text-muted">Second condition</h4>
                <ClauseFields clause={draft.second} onChange={(second) => set({ second })} />
                <JoinField
                  value={draft.secondJoin}
                  info="condition.secondJoin"
                  onChange={(secondJoin) => set({ secondJoin })}
                />
                {draft.secondJoin !== "onlyFirst" && (
                  <>
                    <h4 className="text-xs font-semibold text-muted">Third condition</h4>
                    <ClauseFields clause={draft.third} onChange={(third) => set({ third })} />
                  </>
                )}
              </>
            )}
          </div>
          <div className={dialogFooter}>
            <DialogClose className={buttonClass()}>Cancel</DialogClose>
            <DialogClose className={buttonClass("primary")} onClick={() => onChange(draft)}>
              OK
            </DialogClose>
          </div>
        </DialogContent>
      </Dialog>
    </div>
  );
}
