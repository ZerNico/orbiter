// The Modules page (Bot settings › Modules): every module, grouped, and the picked one's settings.
// Follow's, Spaceball's and ???-Traveller's are here; the gates' in gates.tsx, the farming modules'
// in farming.tsx, Blacklight's in blacklight.tsx, Galaxy Trek's in galaxy-trek.tsx, the rest on
// pages of their own (pvp.tsx, bases.tsx…).

import type { FollowSettings } from "../generated/FollowSettings";
import type { SpaceballSettings } from "../generated/SpaceballSettings";
import type { OnArrival } from "../generated/OnArrival";
import type { UnknownMapSettings } from "../generated/UnknownMapSettings";
import type { ModuleKind } from "../generated/ModuleKind";
import type { ReactNode } from "react";
import { useClient, useAccounts } from "../client";
import { Dot, SideList, useKept } from "./side-list";
import type { GameDetails } from "../generated/GameDetails";
import type { GateRow } from "../generated/GateRow";
import type { HangarView } from "../generated/HangarView";
import type { Profile } from "../generated/Profile";
import {
  Checkbox,
  Choice,
  NumberField,
  type Save,
  Section,
  section,
  type Setter,
  sub,
} from "./fields";
import type { InfoKey } from "./info";
import { MODULES } from "./scheduler";
import { FIXED } from "./auto-rotation";
import { EbgHagel } from "./ebg-hagel";
import { PvpShared, Trainwreck } from "./pvp";
import { BaseBuilder, BaseDefend, BaseDestroyer, Build } from "./bases";
import { Blacklight } from "./blacklight";
import { Cubikon, DailyQuests, Hitac, Palladium, Quest, TrainBuilder } from "./farming";
import { GalaxyTrekDailies } from "./galaxy-trek";
import {
  DeepSpaceEchoes,
  EternalBlacklight,
  FiestaGate,
  GalaxyGate,
  GauntletOfPlutus,
  Hades,
  KristallonApotheosis,
  Labyrinth,
  LowGate,
  MimesisMutiny,
  Quarantine,
  TreacherousDomain,
  TrinityTrials,
  VortexOfGreed,
  VortexOfTerror,
  VoyagersAscent,
} from "./gates";
import { withItem } from "../ui/list";

type Ctx = {
  /** The profile's name. */
  name: string;
  profile: Profile;
  /** What the settings show of the account's game, while it's in it. */
  details: GameDetails | undefined;
  hangars: HangarView[] | undefined;
  save: Save;
};

/** The page's modules, grouped: a new module is one entry here. */
const ENTRIES: {
  kind: ModuleKind;
  group: "Farming" | "Gates" | "Other";
  render: (c: Ctx) => ReactNode;
}[] = [
  {
    kind: "palladium",
    group: "Farming",
    render: ({ profile, hangars, save }) => (
      <Palladium p={profile.palladium} hangars={hangars} set={section(save, "palladium")} />
    ),
  },
  {
    kind: "quest",
    group: "Farming",
    render: ({ profile, save }) => (
      <Quest
        q={profile.quest}
        tags={profile.playerTags.map((t) => t.name)}
        set={section(save, "quest")}
        toggle={(id, on) => section(save, "quest")((now) => ({ take: withItem(now.take, id, on) }))}
      />
    ),
  },
  {
    kind: "dailyQuests",
    group: "Farming",
    render: ({ profile, save }) => (
      <DailyQuests d={profile.dailyQuests} set={section(save, "dailyQuests")} />
    ),
  },
  {
    kind: "trainBuilder",
    group: "Farming",
    render: ({ name, profile, save }) => (
      <TrainBuilder
        profile={name}
        a={profile.trainBuilder}
        tags={profile.playerTags.map((t) => t.name)}
        set={section(save, "trainBuilder")}
      />
    ),
  },
  {
    kind: "cubikon",
    group: "Farming",
    render: ({ profile, save }) => <Cubikon c={profile.cubikon} set={section(save, "cubikon")} />,
  },
  {
    kind: "hitac",
    group: "Farming",
    render: ({ profile, save }) => <Hitac h={profile.hitac} set={section(save, "hitac")} />,
  },
  {
    kind: "behemoth",
    group: "Farming",
    render: ({ profile, save }) => (
      <Blacklight
        b={profile.blacklight}
        tags={profile.playerTags.map((t) => t.name)}
        set={section(save, "blacklight")}
      />
    ),
  },
  {
    kind: "invoke",
    group: "Farming",
    render: ({ profile, save }) => (
      <Blacklight
        b={profile.blacklight}
        tags={profile.playerTags.map((t) => t.name)}
        set={section(save, "blacklight")}
      />
    ),
  },
  {
    kind: "strokelight",
    group: "Farming",
    render: ({ profile, save }) => (
      <Blacklight
        b={profile.blacklight}
        tags={profile.playerTags.map((t) => t.name)}
        set={section(save, "blacklight")}
      />
    ),
  },
  {
    kind: "galaxyGate",
    group: "Gates",
    render: ({ profile, details, hangars, save }) => (
      <GalaxyGatePane profile={profile} details={details} hangars={hangars} save={save} />
    ),
  },
  {
    kind: "vortexOfTerror",
    group: "Gates",
    render: ({ profile, save }) => (
      <VortexOfTerror v={profile.vortexOfTerror} set={section(save, "vortexOfTerror")} />
    ),
  },
  {
    kind: "vortexOfGreed",
    group: "Gates",
    render: ({ profile, save }) => (
      <VortexOfGreed v={profile.vortexOfGreed} set={section(save, "vortexOfGreed")} />
    ),
  },
  {
    kind: "labyrinth",
    group: "Gates",
    render: ({ profile, save }) => (
      <Labyrinth l={profile.labyrinth} set={section(save, "labyrinth")} />
    ),
  },
  {
    kind: "voyagersAscent",
    group: "Gates",
    render: ({ profile, save }) => (
      <VoyagersAscent v={profile.voyagersAscent} set={section(save, "voyagersAscent")} />
    ),
  },
  {
    kind: "trinityTrials",
    group: "Gates",
    render: ({ profile, save }) => (
      <TrinityTrials t={profile.trinityTrials} set={section(save, "trinityTrials")} />
    ),
  },
  {
    kind: "gauntletOfPlutus",
    group: "Gates",
    render: ({ profile, save }) => (
      <GauntletOfPlutus v={profile.gauntletOfPlutus} set={section(save, "gauntletOfPlutus")} />
    ),
  },
  {
    kind: "mimesisMutiny",
    group: "Gates",
    render: ({ profile, save }) => (
      <MimesisMutiny m={profile.mimesisMutiny} set={section(save, "mimesisMutiny")} />
    ),
  },
  {
    kind: "kristallonApotheosis",
    group: "Gates",
    render: ({ profile, save }) => (
      <KristallonApotheosis
        k={profile.kristallonApotheosis}
        set={section(save, "kristallonApotheosis")}
      />
    ),
  },
  {
    kind: "fiestaGate",
    group: "Gates",
    render: ({ profile, save }) => (
      <FiestaGate v={profile.fiestaGate} set={section(save, "fiestaGate")} />
    ),
  },
  {
    kind: "treacherousDomain",
    group: "Gates",
    render: ({ profile, save }) => (
      <TreacherousDomain t={profile.treacherousDomain} set={section(save, "treacherousDomain")} />
    ),
  },
  {
    kind: "hades",
    group: "Gates",
    render: ({ profile, details, save }) => (
      <Hades h={profile.hades} set={section(save, "hades")} details={details} />
    ),
  },
  {
    kind: "lowGate",
    group: "Gates",
    render: ({ profile, save }) => <LowGate l={profile.lowGate} set={section(save, "lowGate")} />,
  },
  {
    kind: "quarantine",
    group: "Gates",
    render: ({ profile, save }) => (
      <Quarantine q={profile.quarantine} set={section(save, "quarantine")} />
    ),
  },
  {
    kind: "eternalBlacklight",
    group: "Gates",
    render: ({ profile, save }) => (
      <EternalBlacklight e={profile.eternalBlacklight} set={section(save, "eternalBlacklight")} />
    ),
  },
  {
    kind: "eternalBlacklightHagel",
    group: "Gates",
    render: ({ profile, save }) => (
      <EbgHagel
        h={profile.eternalBlacklightHagel}
        npcs={profile.npcKiller.npcs}
        set={section(save, "eternalBlacklightHagel")}
      />
    ),
  },
  {
    kind: "galaxyTrekDailies",
    group: "Gates",
    render: ({ profile, details, save }) => (
      <GalaxyTrekDailies
        g={profile.galaxyTrekDailies}
        details={details}
        set={section(save, "galaxyTrekDailies")}
      />
    ),
  },
  {
    kind: "deepSpaceEchoes",
    group: "Gates",
    render: ({ profile, hangars, save }) => (
      <DeepSpaceEchoes
        d={profile.deepSpaceEchoes}
        hangars={hangars}
        set={section(save, "deepSpaceEchoes")}
      />
    ),
  },
  {
    kind: "follow",
    group: "Other",
    render: ({ profile, save }) => <Follow f={profile.follow} set={section(save, "follow")} />,
  },
  {
    kind: "pvp",
    group: "Other",
    render: ({ profile, save }) => (
      <PvpShared
        p={profile.pvp}
        tags={profile.playerTags.map((t) => t.name)}
        roam
        set={section(save, "pvp")}
      />
    ),
  },
  {
    kind: "pvpHelper",
    group: "Other",
    render: ({ profile, save }) => (
      <Checkbox
        checked={profile.behaviours.pvpHelper.enabled}
        onChange={(enabled) => sub(section(save, "behaviours"), "pvpHelper")({ enabled })}
      >
        PvP Helper
      </Checkbox>
    ),
  },
  {
    kind: "trainwreck",
    group: "Other",
    render: ({ profile, save }) => (
      <>
        <Trainwreck
          t={profile.trainwreck}
          p={profile.pvp}
          tags={profile.playerTags.map((t) => t.name)}
          set={section(save, "trainwreck")}
          setPvp={section(save, "pvp")}
        />
        <Build
          title="Help the leader build"
          b={profile.trainwreck.stationBuild}
          set={sub(section(save, "trainwreck"), "stationBuild")}
        />
      </>
    ),
  },
  {
    kind: "spaceball",
    group: "Other",
    render: ({ profile, save }) => (
      <Spaceball s={profile.spaceball} set={section(save, "spaceball")} />
    ),
  },
  {
    kind: "unknownMap",
    group: "Other",
    render: ({ profile, save }) => (
      <UnknownMap u={profile.unknownMap} set={section(save, "unknownMap")} />
    ),
  },
  {
    kind: "baseBuilder",
    group: "Other",
    render: ({ profile, save }) => (
      <BaseBuilder b={profile.baseBuilder} set={section(save, "baseBuilder")} />
    ),
  },
  {
    kind: "baseDefend",
    group: "Other",
    render: ({ profile, save }) => (
      <BaseDefend
        d={profile.baseDefend}
        tags={profile.playerTags.map((t) => t.name)}
        set={section(save, "baseDefend")}
      />
    ),
  },
  {
    kind: "baseDestroyer",
    group: "Other",
    render: ({ profile, save }) => (
      <BaseDestroyer
        d={profile.baseDestroyer}
        tags={profile.playerTags.map((t) => t.name)}
        set={section(save, "baseDestroyer")}
      />
    ),
  },
];

/**
 * The modules the profile may run besides its own: its accounts' Auto Rotation plans' and its
 * schedule's, where they run them on this profile.
 */
function usePlannedModules(name: string, profile: Profile): Set<ModuleKind> {
  const accounts = useAccounts();
  const rotationPlans = useClient((s) => s.rotationPlans);
  const schedules = useClient((s) => s.schedules);
  const out = new Set<ModuleKind>();
  const ours = (other: string | null) => other === null || other === name;
  for (const a of accounts) {
    if (a.profile !== name) continue;
    const plan = rotationPlans.find((p) => p.name === a.rotation.plan)?.plan;
    if (!plan) continue;
    if (plan.defaultModule && ours(plan.defaultProfile)) out.add(plan.defaultModule);
    for (const rule of plan.rules) {
      const module = FIXED[rule.kind] ?? rule.module;
      if (rule.enabled && module && ours(rule.profile)) out.add(module);
    }
  }
  const s = profile.scheduler;
  const schedule = s.enabled ? schedules.find((x) => x.name === s.schedule)?.schedule : undefined;
  for (const b of schedule?.brushes ?? []) {
    if (b.run && b.module && ours(b.profile)) out.add(b.module);
  }
  return out;
}

export function ModulesPage(ctx: Ctx) {
  const name = ctx.name;
  const running = ctx.profile.module;
  const planned = usePlannedModules(name, ctx.profile);
  const [picked, setPicked] = useKept<ModuleKind>("picked:Modules", () =>
    ENTRIES.some((e) => e.kind === running) ? running : (ENTRIES[0]?.kind ?? running),
  );
  const entry = ENTRIES.find((e) => e.kind === picked) ?? ENTRIES[0];
  // The list's marks: the profile's module, and ones its plans or schedule run.
  const dot = (kind: ModuleKind) =>
    kind === running ? (
      <Dot tone="ok" label="Running" />
    ) : planned.has(kind) ? (
      <Dot tone="accent" label="Planned" />
    ) : (
      <Dot tone="none" />
    );
  const items = ENTRIES.map((e) => ({
    id: e.kind,
    label: MODULES[e.kind],
    group: e.group,
    end: dot(e.kind),
    icon: dot(e.kind),
  }));
  return (
    <SideList
      label="Modules"
      items={items}
      picked={entry?.kind ?? picked}
      pick={(k) => setPicked(k as ModuleKind)}
    >
      {entry && (
        <div className="flex max-w-[680px] flex-col gap-3">
          <h3 className="flex items-center gap-2 font-semibold">
            {MODULES[entry.kind]}
            {entry.kind === running && (
              <span className="rounded bg-ok/15 px-1.5 py-0.5 text-[11px] font-medium text-ok">
                running
              </span>
            )}
          </h3>
          {/* The first section's own title is the heading above. */}
          <div className="flex flex-col gap-5 [&>section:first-child>h3]:hidden">
            {entry.render(ctx)}
          </div>
        </div>
      )}
    </SideList>
  );
}

function GalaxyGatePane({ profile, details, hangars, save }: Omit<Ctx, "name">) {
  const g = profile.galaxyGate;
  const set = section(save, "galaxyGate");
  const row = (key: string, priority: number): GateRow =>
    g.gates[key] ?? { enabled: false, priority, minLives: 0, jumpOutWave: 0 };
  const setRow = (key: string, priority: number, change: Partial<GateRow>) =>
    save((p) => {
      const gates = p.galaxyGate.gates;
      const was = gates[key] ?? { enabled: false, priority, minLives: 0, jumpOutWave: 0 };
      return {
        ...p,
        galaxyGate: { ...p.galaxyGate, gates: { ...gates, [key]: { ...was, ...change } } },
      };
    });
  return (
    <GalaxyGate g={g} set={set} row={row} setRow={setRow} details={details} hangars={hangars} />
  );
}

function Follow({ f, set }: { f: FollowSettings; set: Setter<FollowSettings> }) {
  // A number is [key, label, min, max, step], a switch [key, label].
  const fields = [
    ["masterId", "Master id", 0, 2000000000, 1],
    ["followGroupLeader", "Follow group leader"],
    ["followRadius", "Follow radius", 50, 2000, 50],
    ["followOffset", "Follow offset", 0, 1000, 50],
    ["helpAttack", "Help attack"],
    ["defendGroup", "Defend group"],
    ["collectWhileIdle", "Collect while idle"],
    ["collectRadius", "Collect radius", 100, 2000, 50],
    ["copyFormation", "Copy formation"],
    ["keepAtDeadLocation", "Hold master's last position"],
    ["useIshAtHpPercent", "Use ISH at HP", 0, 100, 5],
    ["useEmpAtHpPercent", "Use EMP at HP", 0, 100, 5],
    ["travelToMasterMap", "Travel to master's map"],
    ["acceptGroupInvites", "Accept group invites"],
    ["reloadIfMasterMissing", "Reload if master not visible"],
    ["locateForMaster", "Locate the master's mission NPCs with the P.E.T."],
  ] as const;
  const info = {
    masterId: "follow.masterId",
    followGroupLeader: "follow.followGroupLeader",
    followRadius: "follow.followRadius",
    followOffset: "follow.followOffset",
    helpAttack: "follow.helpAttack",
    defendGroup: "follow.defendGroup",
    collectWhileIdle: "follow.collectWhileIdle",
    collectRadius: "follow.collectRadius",
    copyFormation: "follow.copyFormation",
    keepAtDeadLocation: "follow.keepAtDeadLocation",
    useIshAtHpPercent: "follow.useIshAtHpPercent",
    useEmpAtHpPercent: "follow.useEmpAtHpPercent",
    travelToMasterMap: "follow.travelToMasterMap",
    acceptGroupInvites: "follow.acceptGroupInvites",
    reloadIfMasterMissing: "follow.reloadIfMasterMissing",
    locateForMaster: "follow.locateForMaster",
  } as const satisfies Record<(typeof fields)[number][0], InfoKey>;
  return (
    <Section title="Follow">
      {fields.map((field) => {
        if (field.length === 2) {
          const [key, label] = field;
          return (
            <Checkbox
              key={key}
              checked={f[key]}
              info={info[key]}
              onChange={(on) => set({ [key]: on })}
            >
              {label}
            </Checkbox>
          );
        }
        const [key, label, min, max, step] = field;
        return (
          <NumberField
            key={key}
            label={label}
            info={info[key]}
            value={f[key]}
            min={min}
            max={max}
            step={step}
            onCommit={(v) => set({ [key]: v })}
          />
        );
      })}
    </Section>
  );
}

function Spaceball({ s, set }: { s: SpaceballSettings; set: Setter<SpaceballSettings> }) {
  return (
    <Section title="Spaceball">
      <NumberField
        label="Follow distance"
        info="spaceball.followDistance"
        value={s.followDistance}
        min={200}
        max={600}
        step={50}
        onCommit={(followDistance) => set({ followDistance })}
      />
      <Checkbox
        checked={s.collectCargo}
        info="spaceball.collectCargo"
        onChange={(collectCargo) => set({ collectCargo })}
      >
        Collect ship cargo
      </Checkbox>
      <NumberField
        label="Cargo radius"
        info="spaceball.collectRadius"
        value={s.collectRadius}
        min={300}
        max={4000}
        step={100}
        onCommit={(collectRadius) => set({ collectRadius })}
      />
      <Checkbox
        checked={s.travelToMap}
        info="spaceball.travelToMap"
        onChange={(travelToMap) => set({ travelToMap })}
      >
        Travel to 4-4
      </Checkbox>
    </Section>
  );
}

const ON_ARRIVAL: Record<OnArrival, string> = {
  border: "Wait at the nearest border",
  corners: "Run corner to corner",
  kill: "Kill NPCs",
};

function UnknownMap({ u, set }: { u: UnknownMapSettings; set: Setter<UnknownMapSettings> }) {
  return (
    <Section title="???-Traveller">
      <Choice
        label="On the ??? map"
        info="unknownMap.onArrival"
        width="w-56"
        value={u.onArrival}
        names={ON_ARRIVAL}
        onChange={(o) => o && set({ onArrival: o })}
      />
      <Checkbox
        checked={u.autoBuy}
        info="unknownMap.autoBuy"
        onChange={(autoBuy) => set({ autoBuy })}
      >
        Buy Jump CPUs
      </Checkbox>
      <Checkbox
        checked={u.keepTravelling}
        info="unknownMap.keepTravelling"
        onChange={(keepTravelling) => set({ keepTravelling })}
      >
        Keep travelling after death
      </Checkbox>
    </Section>
  );
}
