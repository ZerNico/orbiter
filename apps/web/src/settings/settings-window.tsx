// The Bot settings window: pages on the left, the chosen page's settings on the right, the profile
// in the header. Profiles are shared: an account runs with one, and a change reaches every account
// using it, saved as it's made. Open it with `settingsWindow.open({ payload })`, the payload the
// account whose profile to show, if any; picking another profile there gives that account the other
// profile.

import {
  createDialogController,
  Dialog,
  DialogBackdrop,
  DialogClose,
  DialogContent,
  DialogTitle,
} from "@ui-sdk/react/dialog";
import { Button as BaseButton } from "@ui-sdk/react/button";
import { Field, FieldLabel } from "@ui-sdk/react/field";
import { Input } from "@ui-sdk/react/input";
import { Menu, MenuContent, MenuItem, MenuSeparator, MenuTrigger } from "@ui-sdk/react/menu";
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectGroupLabel,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@ui-sdk/react/select";
import { ChevronDownIcon, EllipsisIcon } from "lucide-react";
import { Fragment, useRef, useState, type FormEvent } from "react";
import { confirmDelete } from "../accounts/actions";
import { call, useAccounts, useClient, useDetails, useGame } from "../client";
import { dataSource } from "./data-source";
import { useKeptScroll } from "./side-list";
import type { AccountView } from "../generated/AccountView";
import type { Profile } from "../generated/Profile";
import type { ProfileSet } from "../generated/ProfileSet";
import { profileChanges } from "./profile-changes";
import { Button, buttonClass } from "../ui/button";
import {
  backdrop,
  confirmDialog,
  input,
  inputBase,
  popup,
  popupItem,
  sectionLabel,
  selectPopup,
  selectTrigger,
  windowFrame,
} from "../ui/styles";
import { type Save } from "./fields";
import { BehavioursPage } from "./behaviours";
import { TasksPage } from "./tasks";
import { ModulesPage } from "./modules";
import { GroupPage } from "./group";
import { LoadoutsPage } from "./loadouts";
import { AutoLoadoutPage } from "./loadout";
import { MapZones } from "./map-zones";
import { SchedulerPage } from "./scheduler";
import { AutoRotationPage } from "./auto-rotation";
import { NpcKillerPage } from "./npc-killer";
import { PetPage } from "./pet";
import { PlayersPage } from "./players";
import { SettingsSearch } from "./settings-search";
import { attempt, errorText } from "../ui/attempt";
import { CloseButton, dialogHeader, dialogTitle } from "../ui/dialog";
import { GeneralPage } from "./general";
import { CollectPage } from "./collect";
import { MiscPage } from "./misc";

export const settingsWindow = createDialogController<string>();

/** Rendered once, in the shell. */
export function SettingsWindow() {
  return (
    <Dialog controller={settingsWindow}>
      <DialogBackdrop className={backdrop} />
      <DialogContent<string>
        className={`${windowFrame} h-[min(48rem,calc(100dvh-1rem))] w-[min(72rem,calc(100vw-1rem))] bg-surface`}
      >
        {(state) => <Body key={state.payload} accountId={state.payload} />}
      </DialogContent>
    </Dialog>
  );
}

/** The pages: the main pages, then "Bot settings" and Group & Social. */
const PAGES = [
  { id: "general", label: "General", group: "Main" },
  { id: "npcKiller", label: "NPC Killer", group: "Main" },
  { id: "collect", label: "Collect", group: "Main" },
  { id: "pet", label: "P.E.T.", group: "Main" },
  { id: "misc", label: "Miscellaneous", group: "Main" },
  { id: "modules", label: "Modules", group: "Bot settings" },
  { id: "behaviours", label: "Behaviours", group: "Bot settings" },
  { id: "tasks", label: "Tasks", group: "Bot settings" },
  { id: "scheduler", label: "Scheduler", group: "Bot settings" },
  { id: "autoLoadout", label: "Auto Loadout", group: "Bot settings" },
  { id: "autoRotation", label: "Auto Rotation", group: "Bot settings" },
  { id: "mapZones", label: "Map Zones", group: "Bot settings" },
  { id: "loadouts", label: "Loadouts", group: "Bot settings" },
  { id: "group", label: "Group", group: "Group & Social" },
  { id: "players", label: "Players", group: "Group & Social" },
] as const;
type Page = (typeof PAGES)[number]["id"];
const GROUPS = [...new Set(PAGES.map((p) => p.group))];

/** Pages with a list of their own, which take the pane's width; the others keep to 680px. */
const LIST_PAGES: readonly Page[] = [
  "modules",
  "behaviours",
  "tasks",
  "scheduler",
  "autoRotation",
  "mapZones",
  "loadouts",
];
/** List pages that fill the pane's height where it's wide, their lists scrolling inside. */
const FULL_HEIGHT: readonly Page[] = ["modules", "behaviours", "tasks"];

/** How the saves of the profile shown are going. */
type SaveState = { saving: number; failed: string | null };

function Body({ accountId }: { accountId: string | undefined }) {
  const accounts = useAccounts();
  const profiles = useClient((s) => s.profiles);
  const account = accounts.find((a) => a.id === accountId);
  const [picked, setPicked] = useState<string | undefined>(undefined);
  const [page, setPage] = useState<Page>("general");
  const [saves, setSaves] = useState<SaveState>({ saving: 0, failed: null });
  // The account's profile, unless another was picked here; the first one otherwise.
  const name = picked ?? account?.profile ?? profiles[0]?.name;
  const profile = profiles.find((p) => p.name === name)?.profile;

  async function choose(next: string) {
    setPicked(next);
    if (account && account.profile !== next) {
      await attempt(`Couldn't give ${account.name} that profile`, () =>
        call({ type: "SetAccountProfile", id: account.id, profile: next }),
      );
    }
  }

  function show(next: string) {
    setPicked(next);
    setSaves({ saving: 0, failed: null });
  }

  // The last profile sent (and its changes) and how many saves are still under way: a change made
  // meanwhile builds on it, not on the server's older copy, so quick edits don't undo each other.
  const sent = useRef<{
    name: string;
    profile: Profile;
    set: ProfileSet[];
    pending: number;
  } | null>(null);

  /** Sends only the settings changed, so this window's copy doesn't undo changes made elsewhere;
   * a failure stays in the header until a later save gets through. */
  function send(to: string, next: Profile, set: ProfileSet[]) {
    setSaves((s) => ({ ...s, saving: s.saving + 1 }));
    call({ type: "PatchProfile", name: to, set }).then(
      () => {
        if (sent.current?.name === to) sent.current.pending -= 1;
        setSaves((s) => ({
          saving: s.saving - 1,
          failed: sent.current?.profile === next ? null : s.failed,
        }));
      },
      (e: unknown) => {
        if (sent.current?.name === to) sent.current.pending -= 1;
        setSaves((s) => ({
          saving: s.saving - 1,
          failed: errorText(e),
        }));
      },
    );
  }

  /** Saves `change` applied to the newest profile there is. */
  function save(change: (profile: Profile) => Profile) {
    if (!name || !profile) return;
    const inFlight = sent.current?.name === name && sent.current.pending > 0;
    const base = inFlight && sent.current ? sent.current.profile : profile;
    const next = change(base);
    const set = profileChanges(base, next);
    if (set.length === 0) return;
    const pending = (inFlight && sent.current ? sent.current.pending : 0) + 1;
    sent.current = { name, profile: next, set, pending };
    send(name, next, set);
  }

  function retry() {
    const last = sent.current;
    if (!last) return;
    last.pending += 1;
    send(last.name, last.profile, last.set);
  }

  const users = accounts.filter((a) => a.profile === name);
  const list = LIST_PAGES.includes(page);
  // A page's scroll position kept while it's rebuilt for another profile.
  const pane = useKeptScroll<HTMLDivElement>(`scroll:page:${page}`);

  return (
    <>
      <header className={dialogHeader}>
        <DialogTitle className={`${dialogTitle} shrink-0 max-sm:sr-only`}>Bot settings</DialogTitle>
        <ProfilePicker name={name} account={account?.name} onChoose={(n) => void choose(n)} />
        {users.length > 0 && (
          <span className="min-w-0 truncate text-xs text-muted max-md:hidden">
            used by{" "}
            {users.map((u, i) => (
              <Fragment key={u.id}>
                {i > 0 && ", "}
                <span className="text-fg/80">{u.name}</span>
              </Fragment>
            ))}
          </span>
        )}
        <ProfileMenu name={name} users={users.length} onShow={show} />
        <span className="flex-1" />
        <SaveStatus state={saves} onRetry={retry} />
        <CloseButton />
      </header>

      <div className="flex min-h-0 flex-1 flex-col sm:grid sm:grid-cols-[13rem_1fr]">
        <nav
          aria-label="Settings pages"
          className="flex shrink-0 flex-col gap-0.5 border-line bg-panel p-2 max-sm:max-h-[60%] max-sm:border-b sm:min-h-0 sm:border-r"
        >
          <SettingsSearch
            pages={PAGES}
            open={(id) => setPage(id as Page)}
            renderPage={
              profile && name
                ? (id) => (
                    <Settings
                      name={name}
                      page={id as Page}
                      profile={profile}
                      account={undefined}
                      save={() => {}}
                    />
                  )
                : null
            }
          >
            {/* A narrow window picks the page in a select. */}
            <div className="sm:hidden">
              <PagePicker page={page} onPick={setPage} />
            </div>
            <div className="flex min-h-0 flex-col gap-0.5 overflow-y-auto max-sm:hidden">
              {PAGES.map((p, i) => (
                <Fragment key={p.id}>
                  {p.group !== PAGES[i - 1]?.group && (
                    <span className={`${i ? "mt-3" : "mt-1"} px-2 pb-1 ${sectionLabel}`}>
                      {p.group}
                    </span>
                  )}
                  <BaseButton
                    aria-current={p.id === page}
                    onClick={() => setPage(p.id)}
                    className="flex h-7 w-full shrink-0 items-center rounded-md px-2 text-left text-fg/75 hover:bg-hover hover:text-fg aria-[current=true]:bg-active aria-[current=true]:text-fg"
                  >
                    {p.label}
                  </BaseButton>
                </Fragment>
              ))}
            </div>
          </SettingsSearch>
        </nav>
        {/* The pane scrolls at the window's edge; a page's sections keep to 680px, a list page
            takes the width. */}
        <div ref={pane} data-settings-pane className="@container min-h-0 flex-1 overflow-y-auto">
          <div
            className={`flex flex-col gap-5 p-3 sm:p-5 ${FULL_HEIGHT.includes(page) ? "@2xl:h-full" : ""} ${
              list ? "" : "[&>section:not(.wide)]:max-w-[680px]"
            }`}
          >
            {profile && name ? (
              // Rebuilt per profile, so the fields show the chosen one's values.
              <Settings
                key={name}
                name={name}
                page={page}
                profile={profile}
                account={account}
                save={save}
              />
            ) : (
              <p className="text-muted">No profile.</p>
            )}
          </div>
        </div>
      </div>
    </>
  );
}

function PagePicker({ page, onPick }: { page: Page; onPick: (page: Page) => void }) {
  return (
    <Select value={page} onValueChange={(next) => next && onPick(next)}>
      <SelectTrigger
        aria-label="Page"
        className={`${selectTrigger} flex h-8 w-full items-center gap-2 text-left`}
      >
        <SelectValue className="flex-1 truncate" />
        <ChevronDownIcon aria-hidden="true" className="size-3.5 text-muted" />
      </SelectTrigger>
      <SelectContent className={selectPopup}>
        {GROUPS.map((group) => (
          <SelectGroup key={group}>
            <SelectGroupLabel className={`px-2 pt-2 pb-1 ${sectionLabel}`}>
              {group}
            </SelectGroupLabel>
            {PAGES.filter((p) => p.group === group).map((p) => (
              <SelectItem key={p.id} value={p.id} className={popupItem}>
                {p.label}
              </SelectItem>
            ))}
          </SelectGroup>
        ))}
      </SelectContent>
    </Select>
  );
}

/** Saved, Saving… or Not saved with a Retry: what the server has. */
function SaveStatus({ state, onRetry }: { state: SaveState; onRetry: () => void }) {
  const dot = "size-1.5 shrink-0 rounded-full";
  if (state.failed !== null) {
    return (
      <span
        role="status"
        title={state.failed}
        className="flex shrink-0 items-center gap-1.5 text-xs text-danger"
      >
        <span className={`${dot} bg-danger`} />
        Not saved ·
        <BaseButton onClick={onRetry} className="underline underline-offset-2 hover:text-fg">
          Retry
        </BaseButton>
      </span>
    );
  }
  const saving = state.saving > 0;
  return (
    <span role="status" className="flex shrink-0 items-center gap-1.5 text-xs text-muted">
      <span className={`${dot} ${saving ? "bg-warn" : "bg-ok"}`} />
      {saving ? "Saving…" : "Saved"}
    </span>
  );
}

/** Which profile: picking one gives it to the account the window is for. */
function ProfilePicker({
  name,
  account,
  onChoose,
}: {
  name: string | undefined;
  account: string | undefined;
  onChoose: (name: string) => void;
}) {
  const profiles = useClient((s) => s.profiles);
  return (
    <Select value={name ?? null} onValueChange={(next) => next && onChoose(next)}>
      <SelectTrigger
        aria-label={account ? `${account}'s profile` : "Profile"}
        className={`${inputBase} h-7 flex max-w-56 min-w-0 shrink items-center gap-1.5 text-left font-medium`}
      >
        <span className="font-normal text-muted max-sm:hidden">Profile</span>
        <SelectValue className="truncate" />
        <ChevronDownIcon aria-hidden="true" className="size-3.5 shrink-0 text-muted" />
      </SelectTrigger>
      <SelectContent className={selectPopup}>
        {profiles.map((p) => (
          <SelectItem key={p.name} value={p.name} className={popupItem}>
            {p.name}
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
  );
}

type Naming = "new" | "clone" | "rename";

/** New, Clone, Rename and Delete; naming in a small dialog. */
function ProfileMenu({
  name,
  users,
  onShow,
}: {
  name: string | undefined;
  /** How many accounts run with it: it can't go while any does. */
  users: number;
  /** Made, renamed or left after a delete: shown, the account keeps its own. */
  onShow: (name: string) => void;
}) {
  const profiles = useClient((s) => s.profiles);
  const [naming] = useState(() => createDialogController<Naming>());

  async function remove() {
    if (!name) return;
    const detail = "Its settings are gone. This can't be undone.";
    if (!(await confirmDelete({ name, detail }))) return;
    await attempt(`Couldn't delete ${name}`, async () => {
      await call({ type: "DeleteProfile", name });
      const next = profiles.find((p) => p.name !== name);
      if (next) onShow(next.name);
    });
  }

  const deleteHint = users > 0 ? `used by ${users}` : profiles.length < 2 ? "the only one" : null;
  return (
    <>
      <Menu>
        <MenuTrigger aria-label="Profile actions" className={buttonClass("ghost", "icon")}>
          <EllipsisIcon aria-hidden="true" />
        </MenuTrigger>
        <MenuContent align="start" className={`${popup} min-w-52`}>
          <MenuItem className={popupItem} onSelect={() => void naming.open({ payload: "new" })}>
            New profile…
          </MenuItem>
          <MenuItem
            className={popupItem}
            disabled={!name}
            onSelect={() => void naming.open({ payload: "clone" })}
          >
            <span className="truncate">Clone {name}…</span>
          </MenuItem>
          <MenuItem
            className={popupItem}
            disabled={!name}
            onSelect={() => void naming.open({ payload: "rename" })}
          >
            Rename…
          </MenuItem>
          <MenuSeparator className="my-1 h-px bg-line" />
          <MenuItem
            className={`${popupItem} text-danger`}
            disabled={!name || deleteHint !== null}
            onSelect={() => void remove()}
          >
            Delete
            {deleteHint && (
              <span className="ml-auto pl-4 text-[11px] text-muted">{deleteHint}</span>
            )}
          </MenuItem>
        </MenuContent>
      </Menu>
      <Dialog controller={naming}>
        <DialogBackdrop className={backdrop} />
        <DialogContent<Naming> className={confirmDialog}>
          {(state) =>
            state.payload && (
              <NameForm kind={state.payload} name={name} onDone={onShow} close={naming.close} />
            )
          }
        </DialogContent>
      </Dialog>
    </>
  );
}

function NameForm({
  kind,
  name,
  onDone,
  close,
}: {
  kind: Naming;
  name: string | undefined;
  onDone: (name: string) => void;
  close: () => void;
}) {
  const profiles = useClient((s) => s.profiles);
  const [value, setValue] = useState(
    kind === "clone" ? `${name} copy` : kind === "rename" ? (name ?? "") : "",
  );
  const [error, setError] = useState<string | null>(null);
  const to = value.trim();
  const taken = to !== name && profiles.some((p) => p.name === to);
  const title = { new: "New profile", clone: `Clone ${name}`, rename: `Rename ${name}` }[kind];

  async function submit(e: FormEvent) {
    e.preventDefault();
    if (!to || taken) return;
    try {
      if (kind === "rename" && name) {
        if (to !== name) await call({ type: "RenameProfile", name, to });
      } else {
        await call({
          type: "CreateProfile",
          name: to,
          from: kind === "clone" ? (name ?? null) : null,
        });
      }
    } catch (err) {
      setError(errorText(err));
      return;
    }
    close();
    onDone(to);
  }

  const problem = taken ? "A profile has that name" : error;
  return (
    <form onSubmit={(e) => void submit(e)}>
      <div className="flex flex-col gap-2.5 px-4.5 pt-4.5 pb-3.5">
        <DialogTitle className="text-sm font-semibold">{title}</DialogTitle>
        <Field className="flex flex-col gap-1.5">
          <FieldLabel className="sr-only">Profile name</FieldLabel>
          <Input
            value={value}
            onValueChange={(v) => {
              setValue(v);
              setError(null);
            }}
            autoFocus
            onFocus={(e) => e.currentTarget.select()}
            className={`${input} ${problem ? "border-danger focus:border-danger" : ""}`}
          />
          {problem && <p className="text-xs text-danger">{problem}</p>}
        </Field>
      </div>
      <div className="flex justify-end gap-2 px-3.5 pt-1 pb-3.5">
        <DialogClose className={buttonClass()}>Cancel</DialogClose>
        <Button type="submit" variant="primary" disabled={!to || taken}>
          {kind === "rename" ? "Rename" : "Create"}
        </Button>
      </div>
    </form>
  );
}

function Settings({
  name,
  page,
  profile,
  account,
  save,
}: {
  name: string;
  page: Page;
  profile: Profile;
  account: AccountView | undefined;
  save: Save;
}) {
  // The account's live game and details, sent while a page that shows them is open; the
  // details (auction lots, recipes, owned items) from a live account that runs this profile.
  const id = account?.id;
  const accounts = useAccounts();
  const game = useGame(
    page === "players" || page === "tasks" || page === "mapZones" ? id : undefined,
  );
  const details = useDetails(
    page === "modules" || page === "behaviours" || page === "tasks"
      ? dataSource(accounts, account, name)?.id
      : undefined,
  );
  switch (page) {
    case "general":
      return <GeneralPage profile={profile} save={save} />;
    case "collect":
      return <CollectPage profile={profile} save={save} />;
    case "npcKiller":
      return <NpcKillerPage profile={profile} save={save} />;
    case "pet":
      return <PetPage profile={profile} save={save} />;
    case "players":
      return <PlayersPage name={name} profile={profile} game={game} save={save} />;
    case "group":
      return <GroupPage profile={profile} save={save} />;
    case "modules":
      return (
        <ModulesPage
          name={name}
          profile={profile}
          details={details}
          hangars={account?.session?.hangars}
          save={save}
        />
      );
    case "behaviours":
      return <BehavioursPage profile={profile} details={details} save={save} />;
    case "tasks":
      return (
        <TasksPage
          profile={profile}
          game={game}
          details={details}
          accountId={account?.id}
          save={save}
        />
      );
    case "loadouts":
      return <LoadoutsPage accountId={account?.id} />;
    case "misc":
      return <MiscPage profile={profile} save={save} />;
    case "mapZones":
      return <MapZones profile={profile} game={game} save={save} />;
    case "scheduler":
      return <SchedulerPage profile={profile} account={account} save={save} />;
    case "autoLoadout":
      return <AutoLoadoutPage profile={profile} save={save} />;
    case "autoRotation":
      return <AutoRotationPage account={account} />;
  }
}
