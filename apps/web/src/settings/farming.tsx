// The farming modules' settings on the Modules page: Quest, Daily Quests, Train Builder, Cubikon,
// Hitac Assault and Palladium.

import type { Company } from "../generated/Company";
import type { CubikonCorner } from "../generated/CubikonCorner";
import type { CubikonCorners } from "../generated/CubikonCorners";
import type { CubikonMap } from "../generated/CubikonMap";
import type { CubikonRotation } from "../generated/CubikonRotation";
import type { CubikonSettings } from "../generated/CubikonSettings";
import type { DailyQuestsSettings } from "../generated/DailyQuestsSettings";
import type { HitacSettings } from "../generated/HitacSettings";
import { useState } from "react";
import { call, useCatalogue, useClient } from "../client";
import { AlertDialog, AlertDialogTrigger } from "@ui-sdk/react/alert-dialog";
import { toast } from "@ui-sdk/react/toast";
import { buttonClass } from "../ui/button";
import { ConfirmBody, ConfirmContent } from "../ui/dialog";
import type { PalladiumSettings } from "../generated/PalladiumSettings";
import type { QuestSettings } from "../generated/QuestSettings";
import type { PushQuestSettings } from "../generated/PushQuestSettings";
import type { TrainBuilderSettings } from "../generated/TrainBuilderSettings";
import type { HangarView } from "../generated/HangarView";
import {
  Checkbox,
  Choice,
  Info,
  NumberField,
  Section,
  type Setter,
  sub,
  SubLabel,
  TextRow,
  Toggles,
} from "./fields";
import type { InfoKey } from "./info";
import { GEARS } from "./pet";
import { QuestPicker } from "./quest-picker";
import { MAPS, mapName } from "./maps";
import { errorText } from "../ui/attempt";
import { withItem } from "../ui/list";

export function Quest({
  q,
  tags,
  set,
  toggle,
}: {
  q: QuestSettings;
  tags: string[];
  set: Setter<QuestSettings>;
  toggle: (id: number, on: boolean) => void;
}) {
  const push = q.push;
  const setPush = sub(set, "push");
  const fields = [
    ["respectWorkingMap", "Respect working map on config", "quest.respectWorkingMap"],
    ["respectNpcTable", "Respect NPC table list", "quest.respectNpcTable"],
    ["showStatus", "Show quest status on bot window", "quest.showStatus"],
    ["onlyTaken", "Only work the quests to take", "quest.onlyTaken"],
    ["takeEvents", "Take event quests", "quest.takeEvents"],
    ["petLocator", "Locate event NPCs with P.E.T.", "quest.petLocator"],
  ] as const;
  return (
    <Section title="Quest Module">
      {fields.map(([key, label, info]) => (
        <Checkbox key={key} checked={q[key]} info={info} onChange={(on) => set({ [key]: on })}>
          {label}
        </Checkbox>
      ))}
      <Toggles
        label="Maps to work on"
        info="quest.maps"
        options={MAPS}
        name={mapName}
        value={q.maps}
        onToggle={(m, on) => set((now) => ({ maps: withItem(now.maps, m, on) }))}
      />
      <SubLabel group>Push quests</SubLabel>
      <Checkbox
        checked={push.enabled}
        info="quest.push.enabled"
        onChange={(enabled) => setPush({ enabled })}
      >
        Enable push quests
      </Checkbox>
      <PushQuests
        push={push}
        tags={tags}
        set={setPush}
        info={{
          playersTag: "quest.push.playersTag",
          useSaturnNpcs: "quest.push.useSaturnNpcs",
          maps: "quest.push.maps",
          rotateAfterMin: "quest.push.rotateAfterMin",
        }}
      />
      <QuestPicker take={q.take} toggle={toggle} />
    </Section>
  );
}

/** Daily Quests: the missions it works, of which kinds and rewards; locator, rerolls. */
export function DailyQuests({
  d,
  set,
}: {
  d: DailyQuestsSettings;
  set: Setter<DailyQuestsSettings>;
}) {
  const setTasks = sub(set, "tasks");
  const setRewards = sub(setTasks, "rewards");
  const sources = [
    ["seasonPass", "Season Pass", "dailyQuests.seasonPass"],
    ["returnBattlePass", "Return Battle Pass", "dailyQuests.returnBattlePass"],
    ["missionControl", "Mission Control", "dailyQuests.missionControl"],
    ["daily", "Daily missions", undefined],
    ["weekly", "Weekly missions", undefined],
    ["season", "Season / one-off missions", "dailyQuests.season"],
  ] as const;
  const kinds = [
    ["npcKills", "Destroy NPCs", undefined],
    ["collecting", "Collect ore and boxes", undefined],
    ["sellingOre", "Sell ore", "dailyQuests.tasks.sellingOre"],
    ["usingMines", "Use mines", "dailyQuests.tasks.usingMines"],
    ["saturnNpcs", "Kill players: use Saturn NPCs", "dailyQuests.tasks.saturnNpcs"],
  ] as const;
  const rewards = [
    ["armoryTokens", "Only if it pays Armory tokens", "dailyQuests.tasks.rewards.armoryTokens"],
    ["echoKeys", "Only if it pays Echo keys", "dailyQuests.tasks.rewards.echoKeys"],
  ] as const;
  const notDone = [
    "Finish galaxy gates",
    "Build items in the Assembly",
    "Spend items (permits, battle pass keys...)",
    "Collect special resources (Chromin, Agate splinters...)",
    "Damage players",
    "Upgrade lasers with ore",
  ];
  const rest = [
    [
      "usePetLocator",
      "Find mission NPCs with the P.E.T. Enemy Locator",
      "dailyQuests.usePetLocator",
    ],
    ["rerollUnworkable", "Reroll missions it cannot do", "dailyQuests.rerollUnworkable"],
  ] as const;
  return (
    <Section title="Daily Quests">
      {sources.map(([key, label, info]) => (
        <Checkbox key={key} checked={d[key]} info={info} onChange={(on) => set({ [key]: on })}>
          {label}
        </Checkbox>
      ))}
      <SubLabel group info="dailyQuests.tasks">
        Mission kinds
      </SubLabel>
      {kinds.map(([key, label, info]) => (
        <Checkbox
          key={key}
          checked={d.tasks[key]}
          info={info}
          onChange={(on) => setTasks({ [key]: on })}
        >
          {label}
        </Checkbox>
      ))}
      <SubLabel info="dailyQuests.tasks.rewards">
        Mission Control: only missions that pay...
      </SubLabel>
      {rewards.map(([key, label, info]) => (
        <Checkbox
          key={key}
          checked={d.tasks.rewards[key]}
          info={info}
          onChange={(on) => setRewards({ [key]: on })}
        >
          {label}
        </Checkbox>
      ))}
      <SubLabel info="dailyQuests.tasks.notDone">Not done by the bot</SubLabel>
      <ul className="text-sm text-muted">
        {notDone.map((label) => (
          <li key={label}>{label}</li>
        ))}
      </ul>
      {rest.map(([key, label, info]) => (
        <Checkbox key={key} checked={d[key]} info={info} onChange={(on) => set({ [key]: on })}>
          {label}
        </Checkbox>
      ))}
      <NumberField
        label="Season Pass rerolls for uridium, per day"
        info="dailyQuests.uridiumRerollsADay"
        value={d.uridiumRerollsADay}
        min={0}
        max={20}
        onCommit={(uridiumRerollsADay) => set({ uridiumRerollsADay })}
      />
    </Section>
  );
}

/** Push quests: who to shoot, Saturn NPCs meanwhile, the maps and their rotation. */
function PushQuests({
  push,
  tags,
  set,
  info,
}: {
  push: PushQuestSettings;
  tags: string[];
  set: Setter<PushQuestSettings>;
  /** Each field's text. */
  info: Record<Exclude<keyof PushQuestSettings, "enabled">, InfoKey>;
}) {
  return (
    <>
      <Choice
        label="Players to kill"
        info={info.playersTag}
        width="w-48"
        value={push.playersTag}
        options={tags}
        name={(t) => t}
        none="(everyone)"
        onChange={(playersTag) => set({ playersTag })}
      />
      <Checkbox
        checked={push.useSaturnNpcs}
        info={info.useSaturnNpcs}
        onChange={(useSaturnNpcs) => set({ useSaturnNpcs })}
      >
        Use Saturn NPCs for push quests
      </Checkbox>
      <Toggles
        label="Maps to visit"
        info={info.maps}
        options={MAPS}
        name={mapName}
        value={push.maps}
        onToggle={(m, on) => set((now) => ({ maps: withItem(now.maps, m, on) }))}
      />
      <NumberField
        label="Rotate maps if nothing shot for (minutes)"
        info={info.rotateAfterMin}
        value={push.rotateAfterMin}
        min={0}
        max={180}
        onCommit={(rotateAfterMin) => set({ rotateAfterMin })}
      />
    </>
  );
}

/** The companies. */
const COMPANIES: Record<Company, string> = {
  unset: "Not set",
  mmo: "MMO",
  eic: "EIC",
  vru: "VRU",
};

/** Train Builder: one levelling stage at a time. */
export function TrainBuilder({
  profile,
  a,
  tags,
  set,
}: {
  profile: string;
  a: TrainBuilderSettings;
  tags: string[];
  set: Setter<TrainBuilderSettings>;
}) {
  const l07 = a.levels07;
  const l717 = a.levels717;
  const prom = a.prometheus;
  const after = a.afterwards;
  const set07 = sub(set, "levels07");
  const set717 = sub(set, "levels717");
  const setProm = sub(set, "prometheus");
  const setAfter = sub(set, "afterwards");
  return (
    <Section title="Train Builder">
      <SubLabel group>General</SubLabel>
      <Choice
        label="Company"
        info="trainBuilder.company"
        value={a.company}
        names={COMPANIES}
        onChange={(c) => c && set({ company: c })}
      />
      <Checkbox
        checked={a.showLevel}
        info="trainBuilder.showLevel"
        onChange={(showLevel) => set({ showLevel })}
      >
        Show account level on bot window
      </Checkbox>
      <Checkbox
        checked={a.showQuestStatus}
        info="trainBuilder.showQuestStatus"
        onChange={(showQuestStatus) => set({ showQuestStatus })}
      >
        Show quest status on bot window
      </Checkbox>
      <SubLabel group>0 - 7 levels</SubLabel>
      <Checkbox
        checked={l07.enabled}
        info="trainBuilder.levels07.enabled"
        onChange={(enabled) => set07({ enabled })}
      >
        Enable 0 - 7 levels
      </Checkbox>
      <Checkbox
        checked={l07.stopAtLevel7}
        info="trainBuilder.levels07.stopAtLevel7"
        onChange={(stopAtLevel7) => set07({ stopAtLevel7 })}
      >
        Stop at lvl 7
      </Checkbox>
      <TextRow
        label="Clan name or tag"
        info="trainBuilder.levels07.clanTag"
        value={l07.clanTag}
        onCommit={(clanTag) => set07({ clanTag })}
      />
      <div className="flex items-center gap-1.5">
        <ApplyToClan profile={profile} tag={l07.clanTag} />
        <Info k="trainBuilder.levels07.applyToClan" />
      </div>
      <SubLabel group>7 - 17 levels</SubLabel>
      <Checkbox
        checked={l717.enabled}
        info="trainBuilder.levels717.enabled"
        onChange={(enabled) => set717({ enabled })}
      >
        Enable 7 - 17 levels
      </Checkbox>
      <Checkbox
        checked={l717.respectNpcTable}
        info="trainBuilder.levels717.respectNpcTable"
        onChange={(respectNpcTable) => set717({ respectNpcTable })}
      >
        Respect NPC table list
      </Checkbox>
      <SubLabel group>Push quests</SubLabel>
      <PushQuests
        push={l717.push}
        tags={tags}
        set={sub(set717, "push")}
        info={{
          playersTag: "trainBuilder.levels717.push.playersTag",
          useSaturnNpcs: "trainBuilder.levels717.push.useSaturnNpcs",
          maps: "trainBuilder.levels717.push.maps",
          rotateAfterMin: "trainBuilder.levels717.push.rotateAfterMin",
        }}
      />
      <SubLabel group>Prometheus quests</SubLabel>
      <Checkbox
        checked={prom.enabled}
        info="trainBuilder.prometheus.enabled"
        onChange={(enabled) => setProm({ enabled })}
      >
        Enable Prometheus quests
      </Checkbox>
      <Checkbox
        checked={prom.respectNpcTable}
        info="trainBuilder.prometheus.respectNpcTable"
        onChange={(respectNpcTable) => setProm({ respectNpcTable })}
      >
        Respect NPC table list
      </Checkbox>
      <Checkbox
        checked={prom.safeMode}
        info="trainBuilder.prometheus.safeMode"
        onChange={(safeMode) => setProm({ safeMode })}
      >
        Safe mode
      </Checkbox>
      <SubLabel group>Afterwards</SubLabel>
      <Checkbox
        checked={after.enabled}
        info="trainBuilder.afterwards.enabled"
        onChange={(enabled) => setAfter({ enabled })}
      >
        Enable afterwards
      </Checkbox>
      <Choice
        label="Map"
        info="trainBuilder.afterwards.workingMap"
        width="w-48"
        value={after.workingMap}
        options={MAPS}
        name={mapName}
        none="(none)"
        onChange={(workingMap) => setAfter({ workingMap })}
      />
      <Checkbox
        checked={after.respectNpcTable}
        info="trainBuilder.afterwards.respectNpcTable"
        onChange={(respectNpcTable) => setAfter({ respectNpcTable })}
      >
        Respect NPC table list
      </Checkbox>
      <SubLabel group>Push quests</SubLabel>
      <PushQuests
        push={after.push}
        tags={tags}
        set={sub(setAfter, "push")}
        info={{
          playersTag: "trainBuilder.afterwards.push.playersTag",
          useSaturnNpcs: "trainBuilder.afterwards.push.useSaturnNpcs",
          maps: "trainBuilder.afterwards.push.maps",
          rotateAfterMin: "trainBuilder.afterwards.push.rotateAfterMin",
        }}
      />
    </Section>
  );
}

/** Apply to clan: every account on the profile applies to the clan, after a confirm. */
function ApplyToClan({ profile, tag }: { profile: string; tag: string }) {
  const [busy, setBusy] = useState(false);
  async function apply() {
    setBusy(true);
    const id = toast.loading("Applying to clan…");
    try {
      const { outcomes } = await call({ type: "ApplyToClan", profile });
      const summary = outcomes.map((o) => `${o.account}: ${o.outcome}`).join(", ");
      const description = summary || "No account on this profile";
      toast.update(id, { title: "Apply to clan", description, type: "success" });
    } catch (e) {
      const description = errorText(e);
      toast.update(id, { title: "Apply to clan", description, type: "error" });
    } finally {
      setBusy(false);
    }
  }
  return (
    <AlertDialog
      onOpenChange={(open, details) => {
        if (!open && details.returnValue === "confirm") void apply();
      }}
    >
      <AlertDialogTrigger className={`${buttonClass()} self-start`} disabled={busy}>
        Apply to clan
      </AlertDialogTrigger>
      <ConfirmContent>
        {() => (
          <ConfirmBody
            title="Clan"
            description={`Apply every account on this profile to “${tag.trim()}”?`}
            confirm="Apply to clan"
          />
        )}
      </ConfirmContent>
    </AlertDialog>
  );
}

const CUBIKON_MAPS: Record<CubikonMap, string> = {
  ownFaction: "Own faction (1-6 / 2-6 / 3-6)",
  map1_6: "1-6",
  map2_6: "2-6",
  map3_6: "3-6",
  workingMap: "Working map (no travel)",
};

const CUBIKON_CORNERS: Record<CubikonCorner, string> = {
  topLeft: "Top left",
  topRight: "Top right",
  bottomRight: "Bottom right",
  bottomLeft: "Bottom left",
};

const CUBIKON_ROTATIONS: Record<CubikonRotation, string> = {
  inOrder: "In order",
  longestUnseen: "Longest unseen",
};

export function Cubikon({ c, set }: { c: CubikonSettings; set: Setter<CubikonSettings> }) {
  const setCorners = sub(set, "corners");
  const slots = [
    ["firstCorner", "First corner", "cubikon.firstCorner"],
    ["secondCorner", "Second corner", "cubikon.secondCorner"],
    ["thirdCorner", "Third corner", "cubikon.thirdCorner"],
    ["fourthCorner", "Fourth corner", "cubikon.fourthCorner"],
  ] as const;
  // [key, label, min, max, step, info].
  const radii = [
    ["attackRadius", "Attack radius", 100, 1500, 50, "cubikon.attackRadius"],
    ["dropRadius", "Drop radius", 100, 2500, 50, "cubikon.dropRadius"],
  ] as const;
  const corners = (["topLeft", "topRight", "bottomRight", "bottomLeft"] as const).flatMap(
    (corner) =>
      (["X", "Y"] as const).map((axis) => ({
        key: `${corner}${axis}` as keyof CubikonCorners,
        label: `${CUBIKON_CORNERS[corner]} ${axis}`,
        max: axis === "X" ? 21000 : 13500,
      })),
  );
  return (
    <Section title="Cubikon">
      <Choice
        label="Map"
        info="cubikon.map"
        width="w-56"
        value={c.map}
        names={CUBIKON_MAPS}
        onChange={(o) => o && set({ map: o })}
      />
      {slots.map(([key, label, info]) => (
        <Choice
          key={key}
          label={label}
          info={info}
          width="w-40"
          value={c[key]}
          names={CUBIKON_CORNERS}
          none="None"
          onChange={(o) => set({ [key]: o })}
        />
      ))}
      <Choice
        label="Rotation"
        info="cubikon.rotation"
        width="w-40"
        value={c.rotation}
        names={CUBIKON_ROTATIONS}
        onChange={(o) => o && set({ rotation: o })}
      />
      <Checkbox
        checked={c.killNearCorner}
        onChange={(killNearCorner) => set({ killNearCorner })}
        info="cubikon.killNearCorner"
      >
        Kill NPCs near the corner
      </Checkbox>
      {radii.map(([key, label, min, max, step, info]) => (
        <NumberField
          key={key}
          label={label}
          info={info}
          value={c[key]}
          min={min}
          max={max}
          step={step}
          onCommit={(v) => set({ [key]: v })}
        />
      ))}
      <Checkbox
        checked={c.collectBifenon}
        onChange={(collectBifenon) => set({ collectBifenon })}
        info="cubikon.collectBifenon"
      >
        Collect Bifenon
      </Checkbox>
      <Checkbox
        checked={c.collectBoxes}
        onChange={(collectBoxes) => set({ collectBoxes })}
        info="cubikon.collectBoxes"
      >
        Collect other boxes
      </Checkbox>
      <NumberField
        label="Collect radius"
        info="cubikon.collectRadius"
        value={c.collectRadius}
        min={200}
        max={3000}
        step={100}
        onCommit={(collectRadius) => set({ collectRadius })}
      />
      <SubLabel group info="cubikon.corners">
        Corner positions
      </SubLabel>
      {corners.map(({ key, label, max }) => (
        <NumberField
          key={key}
          label={label}
          value={c.corners[key]}
          min={0}
          max={max}
          step={100}
          onCommit={(v) => setCorners({ [key]: v })}
        />
      ))}
    </Section>
  );
}

export function Hitac({ h, set }: { h: HitacSettings; set: Setter<HitacSettings> }) {
  return (
    <Section title="Hitac Assault">
      <NumberField
        label="Dock ring size"
        info="hitac.dockRingScalePercent"
        value={h.dockRingScalePercent}
        min={0}
        max={200}
        step={5}
        onCommit={(dockRingScalePercent) => set({ dockRingScalePercent })}
      />
      <Checkbox checked={h.tagMinions} onChange={(tagMinions) => set({ tagMinions })}>
        Spread Damage Across Escorts
      </Checkbox>
      <NumberField
        label="Hits Per Escort"
        value={h.tagHits}
        min={1}
        max={10}
        onCommit={(tagHits) => set({ tagHits })}
      />
      <Checkbox
        checked={h.farmWhileWaiting}
        onChange={(farmWhileWaiting) => set({ farmWhileWaiting })}
        info="hitac.farmWhileWaiting"
      >
        Farm while waiting
      </Checkbox>
      <Checkbox
        checked={h.enemyMaps}
        onChange={(enemyMaps) => set({ enemyMaps })}
        info="hitac.enemyMaps"
      >
        Include enemy maps
      </Checkbox>
      <Checkbox checked={h.pvpMaps} onChange={(pvpMaps) => set({ pvpMaps })} info="hitac.pvpMaps">
        Include PvP maps
      </Checkbox>
      <NumberField
        label="Arrival slack (s)"
        info="hitac.chaseGraceS"
        value={h.chaseGraceS}
        min={0}
        max={300}
        step={5}
        onCommit={(chaseGraceS) => set({ chaseGraceS })}
      />
    </Section>
  );
}

/** A hangar as the dropdown names it: its slot and ship, and whether it's active. */
export function hangarName(hangars: HangarView[] | undefined, id: number) {
  if (id === 0) return "No hangar switch";
  const h = hangars?.find((x) => x.id === id);
  if (!h) return `Hangar ${id}`;
  const ship = h.name || h.ship.replace("ship_", "").replace(/[-_]/g, " ");
  return `Slot ${h.slot} · ${ship}${h.active ? " (active)" : ""}`;
}

export function Palladium({
  p,
  hangars,
  set,
}: {
  p: PalladiumSettings;
  hangars: HangarView[] | undefined;
  set: Setter<PalladiumSettings>;
}) {
  // By account: of the hangars set, each account's is one of its own.
  const own = new Set((hangars ?? []).map((h) => h.id));
  const loadouts = useClient((s) => s.loadouts);
  const catalogue = useCatalogue();
  const names = [...loadouts, ...catalogue.stock].map((t) => t.name);
  // A template gone from the library still shows as picked.
  if (p.sellLoadout !== null && !names.includes(p.sellLoadout)) names.push(p.sellLoadout);
  const hangar = (
    label: string,
    info: InfoKey,
    list: number[],
    change: (list: number[]) => void,
  ) => {
    const value = list.find((id) => own.has(id)) ?? 0;
    const ids = [0, ...(hangars ?? []).map((h) => h.id)];
    return (
      <Choice
        label={label}
        info={info}
        width="w-56"
        value={value}
        options={ids}
        name={(id) => hangarName(hangars, id)}
        onChange={(id) =>
          id !== null && change([...list.filter((h) => !own.has(h)), ...(id === 0 ? [] : [id])])
        }
      />
    );
  };
  return (
    <Section title="Palladium">
      <NumberField
        label="Sell at cargo"
        info="palladium.sellAtCargoPercent"
        value={p.sellAtCargoPercent}
        min={1}
        max={100}
        step={5}
        onCommit={(sellAtCargoPercent) => set({ sellAtCargoPercent })}
      />
      {hangar("Sell ship hangar", "palladium.sellHangars", p.sellHangars, (sellHangars) =>
        set({ sellHangars }),
      )}
      {hangar(
        "Collect ship hangar",
        "palladium.collectHangars",
        p.collectHangars,
        (collectHangars) => set({ collectHangars }),
      )}
      <Checkbox
        checked={p.sellShipLogoutInBase}
        info="palladium.sellShipLogoutInBase"
        onChange={(sellShipLogoutInBase) => set({ sellShipLogoutInBase })}
      >
        Sell ship: log out in the 5-2 base
      </Checkbox>
      <Choice
        label="Sell ship loadout"
        info="palladium.sellLoadout"
        width="w-56"
        value={p.sellLoadout}
        options={names}
        none="Left as it is"
        name={(n) => n}
        onChange={(sellLoadout) => set({ sellLoadout })}
      />
      <Checkbox checked={p.usePet} info="palladium.usePet" onChange={(usePet) => set({ usePet })}>
        Use pet
      </Checkbox>
      {p.usePet && (
        <Choice
          label="Pet gear"
          info="palladium.petGear"
          width="w-48"
          value={p.petGear}
          options={GEARS.map(([id]) => id)}
          name={(id) => GEARS.find(([g]) => g === id)?.[1] ?? String(id)}
          onChange={(petGear) => petGear !== null && set({ petGear })}
        />
      )}
    </Section>
  );
}
