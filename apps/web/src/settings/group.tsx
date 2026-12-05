// The Group automation (Group & Social › Group › Automation): invites blocked, accepted from a
// player tag, or sent to one; and beside it the Group manager, also on the Behaviours page.

import { useState } from "react";
import { call, useDetails, useGame } from "../client";
import type { AccountView } from "../generated/AccountView";
import type { BoardEntry } from "../generated/BoardEntry";
import type { BoardGate } from "../generated/BoardGate";
import type { GroupAction } from "../generated/GroupAction";
import type { GroupManagerSettings } from "../generated/GroupManagerSettings";
import type { GroupSettings } from "../generated/GroupSettings";
import type { Profile } from "../generated/Profile";
import { Button } from "../ui/button";
import { inputBase } from "../ui/styles";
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
import { mapName } from "./maps";
import { attempt } from "../ui/attempt";
import { Input } from "@ui-sdk/react/input";

export function GroupPage({ profile, save }: { profile: Profile; save: Save }) {
  const g = profile.group;
  const set = section(save, "group");
  const tags = profile.playerTags.map((t) => t.name);
  const m = profile.behaviours.groupManager;
  const setManager = sub(section(save, "behaviours"), "groupManager");
  return (
    <>
      <Automation g={g} set={set} tags={tags} />
      <Section title="Group manager">
        <Checkbox checked={m.enabled} onChange={(enabled) => setManager({ enabled })}>
          Enabled
        </Checkbox>
        <GroupManagerFields value={m} tags={tags} set={setManager} />
      </Section>
    </>
  );
}

/** The open account's group as it is now: leave it, hand the lead
 * over, kick, invite by name, take or turn down an invite. */
export function GroupLive({ account }: { account: AccountView | undefined }) {
  const [name, setName] = useState("");
  const game = useGame(account?.id);
  const details = useDetails(account?.id);
  if (!account || !game) {
    return <p className="text-xs text-muted">Group actions need the account in the game.</p>;
  }
  const act = (action: GroupAction) =>
    void attempt("Couldn't do that", () => call({ type: "Group", id: account.id, action }));
  const group = game.group;
  const leader =
    group &&
    (group.leading ? "You" : (group.members.find((m) => m.id === group.leader)?.name ?? "–"));
  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center gap-x-6 gap-y-1 text-xs text-muted">
        <span>
          Leader <span className="text-fg">{leader ?? "–"}</span>
        </span>
        <span>
          Size{" "}
          <span className="text-fg">
            {group ? `${group.members.length + 1} / ${group.maxSize}` : "–"}
          </span>
        </span>
        <span>
          Mode{" "}
          <span className="text-fg">
            {group ? (group.open ? "Free for all" : "Boss only") : "–"}
          </span>
        </span>
        {group && (
          <Button className="ml-auto" onClick={() => act({ type: "leave" })}>
            Leave group
          </Button>
        )}
      </div>
      {group && group.members.length > 0 ? (
        // Rows that wrap: the buttons go under the name where the panel is narrow.
        <div className="flex flex-col">
          {group.members.map((m) => (
            <div
              key={m.id}
              className="flex flex-wrap items-center gap-x-2 gap-y-1 border-b border-line/60 py-1.5"
            >
              <span className="w-4 shrink-0">{m.id === group.leader ? "★" : ""}</span>
              <span className="min-w-0 flex-[1_1_8rem] truncate">
                {m.name} <span className="text-muted">{m.id}</span>
              </span>
              <span className="shrink-0 text-muted">
                {m.loggedOut ? "logged out" : m.map || "–"}
              </span>
              {group.leading && (
                <span className="ml-auto inline-flex gap-1.5">
                  <Button onClick={() => act({ type: "lead", member: m.id })}>Make leader</Button>
                  <Button onClick={() => act({ type: "kick", member: m.id })}>Kick</Button>
                </span>
              )}
            </div>
          ))}
        </div>
      ) : (
        <p className="text-xs text-muted">{group ? "No other members yet." : "Not in a group."}</p>
      )}
      <form
        className="flex gap-2"
        onSubmit={(e) => {
          e.preventDefault();
          if (!name.trim()) return;
          act({ type: "invite", name: name.trim() });
          setName("");
        }}
      >
        <Input
          className={`${inputBase} h-8 w-56`}
          placeholder="Player name"
          aria-label="Player name"
          value={name}
          onValueChange={setName}
        />
        <Button type="submit">Invite</Button>
      </form>
      {(details?.invites ?? []).map((i) => (
        <div key={i.from} className="flex items-center gap-2 text-sm">
          <span>
            Invite from <span className="text-fg">{i.name}</span>
          </span>
          <Button onClick={() => act({ type: "accept", inviter: i.from })}>Accept</Button>
          <Button onClick={() => act({ type: "decline", inviter: i.from })}>Decline</Button>
        </div>
      ))}
      <Board board={details?.board ?? []} />
    </div>
  );
}

const GATES: Record<BoardGate, string> = {
  hades: "Hades",
  quarantine: "Quarantine Zone",
  low: "LoW",
};

/** The fleet's group board: this server's accounts going for a group gate; ★ leads its gate. */
function Board({ board }: { board: BoardEntry[] }) {
  if (board.length === 0) return null;
  return (
    <div className="overflow-x-auto">
      <table className="w-full text-left whitespace-nowrap">
        <caption className="pb-1 text-left text-xs font-medium text-muted">Group board</caption>
        <thead className="text-xs text-muted">
          <tr className="border-b border-line">
            <th className="w-6 py-1.5 font-medium">★</th>
            <th className="py-1.5 font-medium">Account</th>
            <th className="py-1.5 font-medium">Gate</th>
            <th className="py-1.5 font-medium">Stage</th>
            <th className="py-1.5 font-medium">Map</th>
            <th className="py-1.5 font-medium">Group</th>
          </tr>
        </thead>
        <tbody>
          {board.map((e) => (
            <tr key={e.userId} className="border-b border-line/60">
              <td className="py-1">{e.leader ? "★" : ""}</td>
              <td className="py-1 pr-2">{e.account}</td>
              <td className="py-1 pr-2">{GATES[e.gate]}</td>
              <td className="py-1 pr-2 text-muted">{e.stage || "–"}</td>
              <td className="py-1 pr-2 text-muted">{e.map ? mapName(e.map) : "–"}</td>
              <td className="py-1 text-muted">
                {e.groupLeader === 0
                  ? "–"
                  : (board.find((b) => b.userId === e.groupLeader)?.account ?? e.groupLeader)}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/** The Group Manager's settings, on the Behaviours and Group pages. */
export function GroupManagerFields({
  value: m,
  tags,
  set,
}: {
  value: GroupManagerSettings;
  tags: string[];
  set: Setter<GroupManagerSettings>;
}) {
  return (
    <>
      <Checkbox checked={m.kickOffMap} onChange={(kickOffMap) => set({ kickOffMap })}>
        Kick members on another map
      </Checkbox>
      <NumberField
        label="Wrong-map grace time"
        value={m.wrongMapTimeoutS}
        min={5}
        max={600}
        step={5}
        onCommit={(wrongMapTimeoutS) => set({ wrongMapTimeoutS })}
      />
      <Checkbox checked={m.kickNotNearby} onChange={(kickNotNearby) => set({ kickNotNearby })}>
        Kick members who are not nearby
      </Checkbox>
      <Checkbox checked={m.kickNoInvited} onChange={(kickNoInvited) => set({ kickNoInvited })}>
        Kick members without the invite tag
      </Checkbox>
      <Choice
        label="Leader tag"
        value={m.leaderTag}
        options={tags}
        name={(t) => t}
        none="(none)"
        onChange={(leaderTag) => set({ leaderTag })}
      />
    </>
  );
}

function Automation({
  g,
  set,
  tags,
}: {
  g: GroupSettings;
  set: Setter<GroupSettings>;
  tags: string[];
}) {
  return (
    <Section title="Automation">
      <Checkbox checked={g.blockInvites} onChange={(blockInvites) => set({ blockInvites })}>
        Block invites to me
      </Checkbox>
      <Checkbox checked={g.acceptInvites} onChange={(acceptInvites) => set({ acceptInvites })}>
        Auto-accept invites
      </Checkbox>
      {g.acceptInvites && (
        <Choice
          label="Auto-accept only from tag"
          value={g.acceptTag}
          options={tags}
          name={(t) => t}
          none="(any)"
          onChange={(acceptTag) => set({ acceptTag })}
        />
      )}
      {g.acceptTag !== null && (
        <Checkbox checked={g.leaveIfTagGone} onChange={(leaveIfTagGone) => set({ leaveIfTagGone })}>
          Leave if tag gone
        </Checkbox>
      )}
      <Checkbox checked={g.openInvites} onChange={(openInvites) => set({ openInvites })}>
        Members can invite (when I lead)
      </Checkbox>
      <Checkbox checked={g.autoInvite} onChange={(autoInvite) => set({ autoInvite })}>
        Auto invite
      </Checkbox>
      {g.autoInvite && (
        <Choice
          label="Invite tag"
          value={g.inviteTag}
          options={tags}
          name={(t) => t}
          none="(none)"
          onChange={(inviteTag) => set({ inviteTag })}
        />
      )}
    </Section>
  );
}
