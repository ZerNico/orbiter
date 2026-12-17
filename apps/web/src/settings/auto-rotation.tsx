// The Auto Rotation page: the plan this account follows with Start/Stop, its ships for prime time
// and Farming, then the plan itself (shared by every account on it): the Farming and prime-time
// configs, the timing, and the rules, checked top to bottom. What it switches to is temporary: when
// a rule ends, the account is back on its schedule's hour.

import { Field, FieldLabel } from "@ui-sdk/react/field";
import { Popover, PopoverContent, PopoverTrigger } from "@ui-sdk/react/popover";
import { TimeInput } from "@ui-sdk/react/time-input";
import { ArrowDownIcon, ArrowUpIcon, ChevronDownIcon, RotateCcwIcon } from "lucide-react";
import { useState } from "react";
import { call, useClient } from "../client";
import type { AccountRotation } from "../generated/AccountRotation";
import type { AccountView } from "../generated/AccountView";
import type { GateAvailability } from "../generated/GateAvailability";
import type { ModeTarget } from "../generated/ModeTarget";
import type { ModuleKind } from "../generated/ModuleKind";
import type { RotationMode } from "../generated/RotationMode";
import type { RotationPlan } from "../generated/RotationPlan";
import type { RotationRule } from "../generated/RotationRule";
import type { RuleKind } from "../generated/RuleKind";
import { Button } from "../ui/button";
import { BareCheckbox, Checkbox as Tick } from "../ui/checkbox";
import { inputBase, popup } from "../ui/styles";
import { useLatestSave } from "../ui/latest-save";
import { Checkbox, Choice, Info, keys, NumberField, Section, Table } from "./fields";
import type { InfoKey } from "./info";
import { MODULES } from "./scheduler";
import { attempt } from "../ui/attempt";
import { hm, pad } from "../ui/format";
import { useNow } from "../ui/now";
import { withItem } from "../ui/list";
import { LibraryBar } from "./library-bar";

const RULES: Record<RuleKind, string> = {
  urgentQuest: "Urgent quest",
  vortexOfTerror: "Vortex of Terrors",
  trinityTrials: "Trinity Trials",
  voyagersAscent: "Voyager's Ascent",
  gauntletOfPlutus: "Gauntlet of Plutus",
  galaxyTrek: "Galaxy Trek Dailies",
  curcubitors: "Curcubitors",
  npcEvent: "NPC event (any)",
  agatusEvent: "Agatus event",
  worldBoss: "World boss",
  kristallonApotheosis: "Kristallon Apotheosis",
  mimesisMutiny: "Mimesis Mutiny",
  deepSpaceEchoes: "Deep Space Echoes",
  galaxyGates: "Galaxy Gates",
  vortexOfGreed: "Vortex of Greed",
  dailyQuests: "Daily Quests",
  fiestaGate: "Fiesta Gate",
};
/** The module a rule runs whatever it says. */
export const FIXED: Partial<Record<RuleKind, ModuleKind>> = {
  vortexOfTerror: "vortexOfTerror",
  trinityTrials: "trinityTrials",
  voyagersAscent: "voyagersAscent",
  gauntletOfPlutus: "gauntletOfPlutus",
  galaxyTrek: "galaxyTrekDailies",
  kristallonApotheosis: "kristallonApotheosis",
  mimesisMutiny: "mimesisMutiny",
  deepSpaceEchoes: "deepSpaceEchoes",
  galaxyGates: "galaxyGate",
  vortexOfGreed: "vortexOfGreed",
  dailyQuests: "dailyQuests",
  fiestaGate: "fiestaGate",
};
/** The gate a gate rule waits for (its `gateKey`): it has a timer. */
const GATE_KEYS: Partial<Record<RuleKind, string>> = {
  vortexOfTerror: "vortex_of_terror",
  trinityTrials: "trinity_trials",
  voyagersAscent: "voyagers_ascent",
  gauntletOfPlutus: "gauntlet_of_plutus",
  mimesisMutiny: "mimesis_mutiny",
  galaxyTrek: "galaxy_trek_dailies",
  deepSpaceEchoes: "deep_space_echoes",
  vortexOfGreed: "vortex_of_greed",
  dailyQuests: "daily_quests",
  fiestaGate: "fiesta_gate",
};
const SOURCES = {
  completed: "run finished",
  serverCooldown: "server cooldown",
  dailyDone: "done today",
  noAttempts: "recheck",
} as const;
const HOURS = Array.from({ length: 24 }, (_, h) => h);
const DAYS = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const WEEKEND = [5, 6];
const WEEKDAYS = [0, 1, 2, 3, 4];

const newPlan = (): RotationPlan => ({
  defaultProfile: null,
  defaultModule: null,
  primeTimeProfile: null,
  primeTimeFrom: "",
  primeTimeTo: "",
  serverOffsetH: 0,
  maxCombatWaitS: 60,
  minStayS: 120,
  enterWithinMin: 20,
  retryAfterMin: 60,
  commandTimeoutMin: 240,
  logStatus: true,
  rules: keys(RULES).map((kind) => ({
    kind,
    enabled: false,
    profile: null,
    module: null,
    leaveEarly: true,
    days: [],
    gateDiscount: false,
  })),
});

const same = (a: number[], b: number[]) =>
  a.length === b.length && a.toSorted((x, y) => x - y).every((d, i) => d === b[i]);

/** When a gate rule's gate opens (`Next`): "open", or in how long and why it's out. */
function nextOpen(kind: RuleKind, gates: GateAvailability | undefined, now: number) {
  const key = GATE_KEYS[kind];
  if (!key || !gates) return "–";
  const out = gates.gates[key];
  if (!out || out.until <= now) return "open";
  const minutes = Math.max(1, Math.ceil((out.until - now) / 60000));
  return `in ${hm(minutes * 60)} (${SOURCES[out.source]})`;
}

function daysName(days: number[]) {
  if (days.length === 0 || days.length === 7) return "Any day";
  if (same(days, WEEKEND)) return "Weekend (Sat, Sun)";
  if (same(days, WEEKDAYS)) return "Weekdays (Mon–Fri)";
  return days
    .toSorted((a, b) => a - b)
    .map((d) => DAYS[d])
    .join(", ");
}

export function AutoRotationPage({ account }: { account: AccountView | undefined }) {
  const rotationPlans = useClient((s) => s.rotationPlans);
  // Without an account, the plan shown here is only the one being edited.
  const [shown, setShown] = useState<string | null>(null);
  const rotation = account?.rotation;
  const active = account ? (rotation?.plan ?? null) : (shown ?? rotationPlans[0]?.name ?? null);
  const open = rotationPlans.find((p) => p.name === active);

  const sent = useLatestSave<AccountRotation>();
  function setRotation(change: Partial<AccountRotation>) {
    if (!account || !rotation) return;
    const id = account.id;
    const next = { ...sent.newest(id, rotation), ...change };
    void sent.send(id, next, () =>
      attempt("Couldn't save the Auto Rotation", () =>
        call({ type: "SetAccountRotation", id, rotation: next }),
      ),
    );
  }

  /** Picked: the account follows it, stopped. */
  const use = (name: string | null) =>
    account ? setRotation({ plan: name ?? undefined, running: false }) : setShown(name);

  const status = account?.rotationStatus;
  // With no plan yet, the bar alone: it asks for the first.
  const any = rotationPlans.length > 0;
  const line = !any
    ? null
    : !account
      ? "Open the settings from an account to choose its plan."
      : !rotation?.plan
        ? null
        : !rotation.running
          ? "Stopped: edit freely, press Start when ready"
          : (status?.line ?? "Starts with the bot");

  return (
    <div className="flex flex-col gap-5">
      <div className="flex flex-col gap-1.5">
        <LibraryBar
          noun="plan"
          label={account ? "This account follows" : "Plan"}
          names={rotationPlans.map((p) => p.name)}
          active={active}
          none={account ? "(none)" : undefined}
          use={use}
          create={async (name, copy) => {
            const plan = copy && open ? open.plan : newPlan();
            await call({ type: "SaveRotationPlan", name, plan });
            use(name);
          }}
          rename={async (name, to) => {
            await call({ type: "RenameRotationPlan", name, to });
            if (!account) setShown(to);
          }}
          remove={async (name) => {
            await call({ type: "DeleteRotationPlan", name });
            setShown(null);
          }}
          removeDetail="Every account that follows it stops routing. This can't be undone."
          first="No rotation plan yet"
          beside={
            account &&
            rotation?.plan && (
              <Button
                variant={rotation.running ? "default" : "primary"}
                onClick={() => setRotation({ running: !rotation.running })}
              >
                {rotation.running ? "Stop" : "Start"}
              </Button>
            )
          }
        />
        {line && (
          <span className="flex items-center gap-1.5 text-xs text-muted">
            <span
              aria-hidden="true"
              className={`size-1.5 rounded-full ${rotation?.running ? "bg-ok" : "bg-muted/60"}`}
            />
            {line}
          </span>
        )}
      </div>

      {any && account && <DailyResetRow account={account} />}

      {any && account && rotation && (
        <Ships
          account={account}
          rotation={rotation}
          hold={open?.plan.commandTimeoutMin}
          save={setRotation}
        />
      )}

      {open && (
        <PlanEditor
          key={open.name}
          name={open.name}
          plan={open.plan}
          account={account}
          statuses={rotation?.running && rotation.plan === open.name ? status?.rules : undefined}
        />
      )}
    </div>
  );
}

/** The hour the account's gates done for the day open again, on the server's or this PC's clock. */
function DailyResetRow({ account }: { account: AccountView }) {
  const reset = account.gates.dailyReset;
  const save = (change: Partial<typeof reset>) =>
    void attempt("Couldn't save the daily reset", () =>
      call({ type: "SetDailyReset", id: account.id, reset: { ...reset, ...change } }),
    );
  return (
    <div className="flex min-h-8 flex-wrap items-center gap-2">
      <span className="text-muted">Daily reset at</span>
      <Choice
        compact
        label="Daily reset hour"
        value={reset.hour}
        options={HOURS}
        name={(h) => `${pad(h)}:00`}
        width="w-24"
        onChange={(hour) => hour !== null && save({ hour })}
      />
      <Choice
        compact
        label="Daily reset clock"
        value={reset.server ? "server" : "local"}
        options={["server", "local"]}
        name={(c) => (c === "server" ? "server time" : "this PC's time")}
        width="w-36"
        onChange={(c) => c !== null && save({ server: c === "server" })}
      />
    </div>
  );
}

const COMMANDS: Record<RotationMode, string> = { primeTime: "!primetime", farming: "!farming" };

/** The account's ships for prime time and Farming, its options, and the commands. */
function Ships({
  account,
  rotation,
  hold,
  save,
}: {
  account: AccountView;
  rotation: AccountRotation;
  /** The chosen plan's command hold, in minutes. */
  hold: number | undefined;
  save: (change: Partial<AccountRotation>) => unknown;
}) {
  const profiles = useClient((s) => s.profiles);
  const hangars = account.session?.hangars ?? [];
  const row = (label: string, info: InfoKey, target: ModeTarget, set: (t: ModeTarget) => void) => (
    <div className="flex items-center gap-2">
      <span className="w-24 shrink-0 text-muted">
        {label} <Info k={info} />
      </span>
      <Choice
        compact
        label={`${label} hangar`}
        value={target.hangar ?? null}
        options={[
          ...new Set([
            ...hangars.map((h) => h.id),
            ...(target.hangar === undefined ? [] : [target.hangar]),
          ]),
        ]}
        name={(id) => {
          const h = hangars.find((each) => each.id === id);
          return h ? `${h.slot}: ${h.name || h.ship}` : `Hangar ${id}`;
        }}
        none="not used"
        width="w-44"
        onChange={(hangar) => set({ ...target, hangar: hangar ?? undefined })}
      />
      <Choice
        compact
        label={`${label} config profile`}
        value={target.profile ?? null}
        options={profiles.map((p) => p.name)}
        name={(p) => p}
        none="not used"
        width="w-44"
        onChange={(profile) => set({ ...target, profile: profile ?? undefined })}
      />
    </div>
  );
  const command = account.command;
  const holds = (hold ?? 240) === 0 ? "until applied" : `${hold ?? 240} min`;
  const send = (mode: RotationMode) =>
    void attempt(`Couldn't send ${COMMANDS[mode]}`, () =>
      call({ type: "ShipCommand", id: account.id, mode }),
    );
  return (
    <Section title="Ship switching (this account, optional)">
      {row("Prime time", "shipSwitcher.primeTime", rotation.primeTime, (primeTime) =>
        save({ primeTime }),
      )}
      {row("Farming", "shipSwitcher.farming", rotation.farming, (farming) => save({ farming }))}
      <div className="flex items-center gap-2">
        <span className="w-24 shrink-0 text-muted">Command</span>
        {keys(COMMANDS).map((mode) => (
          <Button
            key={mode}
            variant={command?.mode === mode ? "primary" : "default"}
            onClick={() => send(mode)}
          >
            {COMMANDS[mode]}
          </Button>
        ))}
        {command && (
          <span className="text-xs text-muted">
            {COMMANDS[command.mode]} since{" "}
            {new Date(command.at).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })},
            holds {holds}
          </span>
        )}
      </div>
      <Checkbox
        checked={rotation.leaveGateEarly}
        onChange={(leaveGateEarly) => save({ leaveGateEarly })}
        info="shipSwitcher.leaveGateEarly"
      >
        Leave a gate early for a mode switch
      </Checkbox>
      <Checkbox
        checked={rotation.resumeAfterSwitch}
        onChange={(resumeAfterSwitch) => save({ resumeAfterSwitch })}
        info="shipSwitcher.resumeAfterSwitch"
      >
        !primetime / !farming resume a paused bot
      </Checkbox>
      <Checkbox
        checked={rotation.alignProfileOnStartup}
        onChange={(alignProfileOnStartup) => save({ alignProfileOnStartup })}
        info="shipSwitcher.alignProfileOnStartup"
      >
        On startup, load the profile of the ship being flown
      </Checkbox>
    </Section>
  );
}

function PlanEditor({
  name,
  plan,
  account,
  statuses,
}: {
  name: string;
  plan: RotationPlan;
  /** The account the page is open from: its gates' timers. */
  account: AccountView | undefined;
  statuses: { kind: RuleKind; status: string }[] | undefined;
}) {
  const profiles = useClient((s) => s.profiles);
  const now = useNow(true, 60_000, Date.now);
  const resetTimer = (kind: RuleKind) =>
    account &&
    void attempt("Couldn't reset the timer", () =>
      call({ type: "ResetGateTimer", id: account.id, kind }),
    );
  const profileNames = profiles.map((p) => p.name);
  const sent = useLatestSave<RotationPlan>();
  function update(change: (now: RotationPlan) => RotationPlan) {
    const next = change(sent.newest(name, plan));
    void sent.send(name, next, () =>
      attempt("Couldn't save the plan", () => call({ type: "SaveRotationPlan", name, plan: next })),
    );
  }
  const set = (change: Partial<RotationPlan>) => update((p) => ({ ...p, ...change }));
  const setRule = (kind: RuleKind, change: Partial<RotationRule>) =>
    update((p) => ({
      ...p,
      rules: p.rules.map((r) => (r.kind === kind ? { ...r, ...change } : r)),
    }));
  const move = (index: number, by: number) =>
    update((p) => {
      const rules = [...p.rules];
      const [rule] = rules.splice(index, 1);
      if (rule) rules.splice(index + by, 0, rule);
      return { ...p, rules };
    });

  return (
    <>
      <Section title="Plan">
        <div className="flex items-end gap-2">
          <Choice
            label="Farming config"
            value={plan.defaultProfile}
            options={profileNames}
            name={(p) => p}
            none="The schedule's or own"
            width="w-48"
            onChange={(defaultProfile) => set({ defaultProfile })}
          />
          <Choice
            label="Module"
            value={plan.defaultModule}
            names={MODULES}
            none="The profile's own"
            width="w-40"
            onChange={(m) => set({ defaultModule: m })}
          />
        </div>
        <div className="flex items-end gap-2">
          <Choice
            label="Prime time config"
            value={plan.primeTimeProfile}
            options={profileNames}
            name={(p) => p}
            none="Stay on the current config"
            width="w-48"
            onChange={(primeTimeProfile) => set({ primeTimeProfile })}
          />
          <Time
            label="From"
            value={plan.primeTimeFrom}
            onChange={(primeTimeFrom) => set({ primeTimeFrom })}
          />
          <span className="h-8 leading-8 text-muted">to</span>
          <Time
            label="To"
            value={plan.primeTimeTo}
            onChange={(primeTimeTo) => set({ primeTimeTo })}
          />
        </div>
        <NumberField
          label="Server time offset (h)"
          value={plan.serverOffsetH}
          min={-12}
          max={14}
          onCommit={(serverOffsetH) => set({ serverOffsetH })}
        />
      </Section>

      <Section title="Timing">
        <div className="flex items-end gap-2">
          <NumberField
            label="Stay on a profile at least (s)"
            value={plan.minStayS}
            min={0}
            max={3600}
            step={30}
            onCommit={(minStayS) => set({ minStayS })}
          />
          <NumberField
            label="Finish the fight first, up to (s)"
            value={plan.maxCombatWaitS}
            min={0}
            max={600}
            step={10}
            onCommit={(maxCombatWaitS) => set({ maxCombatWaitS })}
          />
        </div>
        <div className="flex items-end gap-2">
          <NumberField
            label="Give up entering a gate after (min)"
            value={plan.enterWithinMin}
            min={5}
            max={180}
            step={5}
            onCommit={(enterWithinMin) => set({ enterWithinMin })}
          />
          <NumberField
            label="Then try it again after (min)"
            value={plan.retryAfterMin}
            min={10}
            max={1440}
            step={10}
            onCommit={(retryAfterMin) => set({ retryAfterMin })}
          />
          <NumberField
            label="A !primetime / !farming holds (min)"
            value={plan.commandTimeoutMin}
            min={0}
            max={1440}
            step={5}
            onCommit={(commandTimeoutMin) => set({ commandTimeoutMin })}
          />
        </div>
        <Checkbox checked={plan.logStatus} onChange={(logStatus) => set({ logStatus })}>
          Log switches
        </Checkbox>
      </Section>

      <Section title="Rules: checked top to bottom, the first that is due wins" wide>
        <Table>
          <thead className="text-xs text-muted">
            <tr className="[&>th]:px-1.5 [&>th]:pb-1.5 [&>th]:font-medium">
              <th className="w-6">#</th>
              <th>Rule</th>
              <th>On</th>
              <th>Profile</th>
              <th>Module</th>
              <th>Leave early</th>
              <th>Days</th>
              <th>Gate discount</th>
              <th>Next</th>
              <th>Status</th>
              <th />
            </tr>
          </thead>
          <tbody>
            {plan.rules.map((rule, i) => {
              const urgent = rule.kind === "urgentQuest";
              const gates = rule.kind === "galaxyGates";
              const fixed = FIXED[rule.kind];
              const status = statuses?.find((s) => s.kind === rule.kind)?.status;
              return (
                <tr
                  key={rule.kind}
                  className={`border-t border-line [&>td]:px-1.5 [&>td]:py-1 ${rule.enabled ? "" : "text-muted"}`}
                >
                  <td className="text-muted tabular-nums">{i + 1}</td>
                  <td className="whitespace-nowrap">
                    {RULES[rule.kind]}
                    {gates && <span className="text-xs text-muted"> · always due</span>}
                  </td>
                  <td>
                    <BareCheckbox
                      label="On"
                      checked={rule.enabled}
                      onChange={(enabled) => setRule(rule.kind, { enabled })}
                    />
                  </td>
                  <td>
                    {urgent ? (
                      <span className="text-xs text-muted">as loaded</span>
                    ) : (
                      <Choice
                        compact
                        label={`${RULES[rule.kind]} profile`}
                        value={rule.profile}
                        options={profileNames}
                        name={(p) => p}
                        none="As loaded"
                        width="w-36"
                        onChange={(profile) => setRule(rule.kind, { profile })}
                      />
                    )}
                  </td>
                  <td>
                    {urgent ? (
                      <span className="text-xs text-muted">Urgent quest</span>
                    ) : fixed ? (
                      <span className="text-xs text-muted">{MODULES[fixed]}</span>
                    ) : (
                      <Choice
                        compact
                        label={`${RULES[rule.kind]} module`}
                        value={rule.module}
                        names={MODULES}
                        none="The profile's"
                        width="w-32"
                        onChange={(m) => setRule(rule.kind, { module: m })}
                      />
                    )}
                  </td>
                  <td>
                    {fixed && (
                      <BareCheckbox
                        label="Leave early"
                        checked={rule.leaveEarly}
                        onChange={(leaveEarly) => setRule(rule.kind, { leaveEarly })}
                      />
                    )}
                  </td>
                  <td>
                    <Days days={rule.days} onChange={(days) => setRule(rule.kind, { days })} />
                  </td>
                  <td>
                    <BareCheckbox
                      label="Gate discount"
                      checked={rule.gateDiscount}
                      onChange={(gateDiscount) => setRule(rule.kind, { gateDiscount })}
                    />
                  </td>
                  <td className="text-xs whitespace-nowrap text-muted tabular-nums">
                    {nextOpen(rule.kind, account?.gates, now)}
                  </td>
                  <td className="max-w-64 truncate text-xs text-muted" title={status}>
                    {status ?? ""}
                  </td>
                  <td className="whitespace-nowrap">
                    {account && GATE_KEYS[rule.kind] && (
                      <Button
                        variant="ghost"
                        aria-label="Reset timer"
                        title="Forget this gate's timer for this account, so it is due again now"
                        onClick={() => resetTimer(rule.kind)}
                        size="icon"
                      >
                        <RotateCcwIcon aria-hidden="true" />
                      </Button>
                    )}
                    <Button
                      variant="ghost"
                      aria-label="Up"
                      disabled={i === 0}
                      onClick={() => move(i, -1)}
                      size="icon"
                    >
                      <ArrowUpIcon aria-hidden="true" />
                    </Button>
                    <Button
                      variant="ghost"
                      aria-label="Down"
                      disabled={i === plan.rules.length - 1}
                      onClick={() => move(i, 1)}
                      size="icon"
                    >
                      <ArrowDownIcon aria-hidden="true" />
                    </Button>
                  </td>
                </tr>
              );
            })}
          </tbody>
        </Table>
      </Section>
    </>
  );
}

/** A prime-time end, `HH:MM` on a 24-hour clock; emptied, no window. */
function Time({
  label,
  value,
  onChange,
}: {
  label: string;
  value: string;
  onChange: (value: string) => void;
}) {
  return (
    <Field className="flex flex-col gap-1.5">
      <FieldLabel className="text-xs font-medium text-muted">{label}</FieldLabel>
      <TimeInput
        key={value}
        defaultValue={value || null}
        hourCycle={24}
        onValueChange={(next) => (next ?? "") !== value && onChange(next ?? "")}
        className={`${inputBase} flex h-8 w-20 items-center gap-0.5 tabular-nums [&_[data-empty]]:text-muted/60 [&_[data-type=literal]]:text-muted`}
      />
    </Field>
  );
}

/** A rule's days: any, the weekend, weekdays, or chosen ones. */
function Days({ days, onChange }: { days: number[]; onChange: (days: number[]) => void }) {
  const toggle = (d: number, on: boolean) =>
    onChange(withItem(days, d, on).toSorted((a, b) => a - b));
  return (
    <Popover>
      <PopoverTrigger
        className={`${inputBase} flex h-7 w-40 items-center justify-between gap-1 text-left`}
      >
        <span className="truncate">{daysName(days)}</span>
        <ChevronDownIcon aria-hidden="true" className="size-3.5 shrink-0 text-muted" />
      </PopoverTrigger>
      <PopoverContent className={`${popup} flex w-48 flex-col gap-2 p-2`}>
        <div className="flex flex-wrap gap-1">
          <Button variant="ghost" onClick={() => onChange([])}>
            Any day
          </Button>
          <Button variant="ghost" onClick={() => onChange(WEEKEND)}>
            Weekend
          </Button>
          <Button variant="ghost" onClick={() => onChange(WEEKDAYS)}>
            Weekdays
          </Button>
        </div>
        {DAYS.map((day, d) => (
          <Tick key={day} checked={days.includes(d)} onChange={(on) => toggle(d, on)}>
            {day}
          </Tick>
        ))}
      </PopoverContent>
    </Popover>
  );
}
