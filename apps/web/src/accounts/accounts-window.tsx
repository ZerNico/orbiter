// The Accounts window: the accounts on the left, the chosen one's form on the right (stacked on a
// phone). Open it from anywhere with `accountsWindow.open({ payload })`, where the payload is the
// account to show, or `NEW` for a blank form.

import {
  createDialogController,
  Dialog,
  DialogBackdrop,
  DialogContent,
} from "@ui-sdk/react/dialog";
import { Input } from "@ui-sdk/react/input";
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@ui-sdk/react/menu";
import {
  SegmentedControl,
  SegmentedControlIndicator,
  SegmentedControlItem,
} from "@ui-sdk/react/segmented-control";
import { SelectValue } from "@ui-sdk/react/select";
import { useNavigate, useParams } from "@tanstack/react-router";
import { ChevronDownIcon, EllipsisIcon, PlugIcon, PlusIcon, UnplugIcon } from "lucide-react";
import { useState, type ComponentProps, type FormEvent, type ReactNode } from "react";
import { call, useClient, useAccounts } from "../client";
import type { AccountOptions } from "../generated/AccountOptions";
import type { AccountView } from "../generated/AccountView";
import type { LoginInput } from "../generated/LoginInput";
import type { ProxyInput } from "../generated/ProxyInput";
import type { ProxyKind } from "../generated/ProxyKind";
import type { Server } from "../generated/Server";
import { Button, buttonClass } from "../ui/button";
import { Checkbox } from "../ui/checkbox";
import { DialogHeader, FormRow as Row, Result } from "../ui/dialog";
import { connectionLabel, StatusDot, statusText } from "../ui/status";
import {
  backdrop,
  input,
  inputBase,
  popup,
  popupItem,
  sectionLabel,
  selectTrigger,
  windowFrame,
} from "../ui/styles";
import { AccountBackupDialog } from "./account-backup";
import { deleteAccount, toggleConnection } from "./actions";
import { formKey, savedFields } from "./form-key";
import { CaptchaSolverDialog } from "./captcha-solver";
import { grouped, serverOf, Swatch } from "./groups";
import { NanaClientDialog } from "./nana-client";
import { SERVERS, serverLabel } from "./servers";
import { errorText } from "../ui/attempt";
import { SearchField } from "../ui/search-field";
import { Picker } from "../ui/select";
import { matches, words } from "../ui/words";

export const NEW = "new";
export const accountsWindow = createDialogController<string>();

/** Rendered once, in the shell. */
export function AccountsWindow() {
  return (
    <Dialog controller={accountsWindow}>
      <DialogBackdrop className={backdrop} />
      <DialogContent<string>
        className={`${windowFrame} h-[min(42rem,calc(100dvh-2rem))] w-[min(52rem,calc(100vw-2rem))] bg-surface`}
      >
        {(state) => <Body key={state.payload} initial={state.payload} />}
      </DialogContent>
    </Dialog>
  );
}

function Body({ initial }: { initial: string | undefined }) {
  const accounts = useAccounts();
  const groups = useClient((s) => s.groups);
  const navigate = useNavigate();
  const viewing = useParams({ strict: false }).id;
  const [selected, setSelected] = useState(initial ?? accounts[0]?.id ?? NEW);
  const [filter, setFilter] = useState("");
  // Bumped by Revert, to rebuild the form from the saved account.
  const [revision, setRevision] = useState(0);
  // The saved fields the form was built from, while it has unsaved edits.
  const [held, setHeld] = useState<string | null>(null);

  const account = accounts.find((a) => a.id === selected);
  const saved = savedFields(account);
  const typed = words(filter);
  const shown = accounts.filter((a) => matches(`${a.name} ${serverOf(a)}`, typed));
  const sections = grouped(shown, groups);
  const anyGroup = sections.some((s) => s.group);

  function select(id: string) {
    setSelected(id);
    setHeld(null);
  }

  async function remove(target: AccountView) {
    if (!(await deleteAccount(target))) return;
    select(accounts.find((a) => a.id !== target.id)?.id ?? NEW);
    if (viewing === target.id) void navigate({ to: "/" });
  }

  return (
    <>
      <DialogHeader actions={<ToolsMenu />}>Accounts</DialogHeader>

      <div className="flex min-h-0 flex-1 flex-col sm:grid sm:grid-cols-[14rem_1fr]">
        <div className="flex max-h-40 shrink-0 flex-col gap-1.5 border-b border-line bg-panel p-2 sm:max-h-none sm:min-h-0 sm:border-r sm:border-b-0">
          <div className="flex gap-1.5">
            <SearchField
              label="Filter accounts"
              value={filter}
              onValueChange={setFilter}
              className="min-w-0 flex-1"
            />
            <Button aria-label="Add account" size="icon-lg" onClick={() => select(NEW)}>
              <PlusIcon aria-hidden="true" />
            </Button>
          </div>
          <ul className="flex min-h-0 flex-1 flex-col overflow-y-auto">
            {sections.map(({ group, accounts: members }) => (
              <li key={group?.id ?? "none"}>
                {anyGroup && (
                  <div className={`flex h-6 items-center gap-1.5 px-2 pt-1.5 ${sectionLabel}`}>
                    <Swatch colour={group?.colour} />
                    <span className="truncate">{group?.name ?? "Ungrouped"}</span>
                  </div>
                )}
                <ul className="flex flex-col gap-px">
                  {members.map((a) => (
                    <li key={a.id}>
                      <button
                        type="button"
                        aria-current={a.id === selected}
                        onClick={() => select(a.id)}
                        className="flex h-7 w-full items-center gap-2 rounded-md px-2 text-left text-muted hover:bg-hover hover:text-fg aria-[current=true]:bg-active aria-[current=true]:text-fg"
                      >
                        <StatusDot status={a.problem ? "offline" : a.status} />
                        <span className={`truncate ${a.problem ? "text-danger" : ""}`}>
                          {a.name}
                        </span>
                        <span className="ml-auto shrink-0 text-[11px] text-muted/70">
                          {serverOf(a)}
                        </span>
                      </button>
                    </li>
                  ))}
                </ul>
              </li>
            ))}
            {selected === NEW && (
              <li className="mt-1 flex h-7 shrink-0 items-center rounded-md bg-active px-2 text-fg italic">
                New account
              </li>
            )}
          </ul>
        </div>

        <AccountForm
          key={formKey(selected, revision, saved, held)}
          account={account}
          onEdit={() => setHeld(saved)}
          onRevert={() => {
            setRevision((r) => r + 1);
            setHeld(null);
          }}
          onCancel={() => select(accounts[0]?.id ?? NEW)}
          onDelete={(a) => void remove(a)}
          onCreated={(id) => {
            select(id);
            void navigate({ to: "/accounts/$id", params: { id } });
          }}
        />
      </div>
    </>
  );
}

type LoginType = LoginInput["type"];
type ProxyNote = { ok: boolean | null; text: string } | null;

function AccountForm({
  account,
  onEdit,
  onRevert,
  onCancel,
  onDelete,
  onCreated,
}: {
  account: AccountView | undefined;
  onEdit: () => void;
  onRevert: () => void;
  onCancel: () => void;
  onDelete: (account: AccountView) => void;
  onCreated: (id: string) => void;
}) {
  const accounts = useAccounts();
  const profiles = useClient((s) => s.profiles);
  const groups = useClient((s) => s.groups);
  const saved = account?.login;
  const [profile, setProfile] = useState(account?.profile ?? profiles[0]?.name ?? "default");
  const [group, setGroup] = useState<string | null>(account?.group ?? null);
  const [name, setName] = useState(account?.name ?? "");
  const [type, setType] = useState<LoginType>(saved?.type ?? "Password");
  const [username, setUsername] = useState(saved?.type === "Password" ? saved.username : "");
  const [secret, setSecret] = useState("");
  const [server, setServer] = useState<Server | null>(account?.server ?? null);
  const [options, setOptions] = useState<AccountOptions>(
    account?.options ?? { connectOnLaunch: false, startOnConnect: false, record: false },
  );
  const [proxyOn, setProxyOn] = useState(account?.proxy?.enabled ?? false);
  const [proxyKind, setProxyKind] = useState<ProxyKind>(account?.proxy?.kind ?? "SOCKS5");
  const [proxyHost, setProxyHost] = useState(account?.proxy?.host ?? "");
  const [proxyPort, setProxyPort] = useState(account?.proxy ? String(account.proxy.port) : "");
  const [proxyUser, setProxyUser] = useState(account?.proxy?.username ?? "");
  const [proxyPass, setProxyPass] = useState("");
  const [proxyNote, setProxyNote] = useState<ProxyNote>(null);
  const [dirty, setDirty] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // The server keeps the saved password or sid when none is sent, if the type is unchanged.
  const keepsSecret = saved?.type === type;

  function edit<T>(set: (value: T) => void) {
    return (value: T) => {
      set(value);
      if (!dirty) onEdit();
      setDirty(true);
    };
  }

  // The server keeps the saved proxy password when none is sent, for the same user.
  function proxyInput(): ProxyInput {
    return {
      kind: proxyKind,
      host: proxyHost,
      port: Number(proxyPort) || 0,
      username: proxyUser,
      password: proxyPass === "" ? undefined : proxyPass,
      enabled: proxyOn,
    };
  }

  async function testProxy() {
    setProxyNote({ ok: null, text: "Testing…" });
    try {
      const { ip, ms } = await call({
        type: "TestProxy",
        id: account?.id ?? null,
        proxy: proxyInput(),
      });
      setProxyNote({ ok: true, text: ip ? `${ip} · ${ms} ms` : `OK · ${ms} ms` });
    } catch (err) {
      setProxyNote({ ok: false, text: errorText(err) });
    }
  }

  async function save(e: FormEvent) {
    e.preventDefault();
    const given = secret === "" ? undefined : secret;
    const login: LoginInput =
      type === "Password" ? { type, username, password: given } : { type, sid: given };
    // Off keeps a proxy set up before, for later.
    const proxy = proxyOn || (account?.proxy && proxyHost.trim()) ? proxyInput() : null;
    const fields = { name, server, login, options, proxy, profile, group };
    try {
      if (account) {
        await call({ type: "UpdateAccount", id: account.id, account: fields });
        onRevert();
      } else {
        const { id } = await call({ type: "CreateAccount", account: fields });
        onCreated(id);
      }
    } catch (err) {
      setError(errorText(err));
    }
  }

  const option = (key: keyof AccountOptions, label: string) => (
    <Checkbox checked={options[key]} onChange={(v) => edit(setOptions)({ ...options, [key]: v })}>
      {label}
    </Checkbox>
  );

  return (
    <form onSubmit={(e) => void save(e)} className="flex min-h-0 flex-1 flex-col">
      <div className="min-h-0 flex-1 overflow-y-auto px-4 py-3.5 sm:px-5">
        <div className="grid grid-cols-[5.5rem_minmax(0,1fr)] items-center gap-x-3 gap-y-1.5 sm:grid-cols-[110px_minmax(0,1fr)] sm:gap-x-3.5">
          <SectionHead first>Sign-in</SectionHead>
          <Row label="Name">
            <Input
              value={name}
              onValueChange={edit(setName)}
              required
              autoFocus={!account}
              className={`${input} ${full}`}
            />
          </Row>
          <Row label="Sign in with">
            <SegmentedControl
              aria-label="Sign in with"
              value={type}
              onValueChange={(value) => edit(setType)(value as LoginType)}
              className="relative isolate inline-grid w-fit grid-cols-2 rounded-md border border-line bg-bg p-0.5"
            >
              <SegmentedControlIndicator className="absolute top-(--segmented-control-indicator-top) left-(--segmented-control-indicator-left) -z-10 h-(--segmented-control-indicator-height) w-(--segmented-control-indicator-width) rounded-[5px] bg-active transition-[left,width] duration-150 not-data-visible:hidden data-[activation-direction=none]:transition-none" />
              <SegmentedControlItem value="Password" className={segment}>
                Password
              </SegmentedControlItem>
              <SegmentedControlItem value="Sid" className={segment}>
                Session id
              </SegmentedControlItem>
            </SegmentedControl>
          </Row>
          {type === "Password" && (
            <Row label="Username">
              <Input
                value={username}
                onValueChange={edit(setUsername)}
                autoComplete="off"
                required
                className={`${input} ${full}`}
              />
            </Row>
          )}
          <Row label={type === "Password" ? "Password" : "Session id"}>
            <Secret
              value={secret}
              onValueChange={edit(setSecret)}
              saved={keepsSecret}
              autoComplete={type === "Password" ? "new-password" : "off"}
              className={full}
            />
          </Row>

          <SectionHead>Setup</SectionHead>
          <Row label="Server">
            <ServerSelect value={server} onChange={edit(setServer)} canKeep={type === "Password"} />
          </Row>
          <Row label="Bot profile">
            <Picker
              label="Bot profile"
              value={profile}
              options={profiles.map((p) => p.name)}
              name={(p) => p}
              className={`${selectTrigger} ${full}`}
              onChange={(next) => next && edit(setProfile)(next)}
            />
          </Row>
          <Row label="Group">
            <Picker
              label="Group"
              value={group}
              options={groups.map((g) => g.id)}
              name={(id) => groups.find((g) => g.id === id)?.name ?? id}
              renderIcon={(id) => <Swatch colour={groups.find((g) => g.id === id)?.colour} />}
              none="Ungrouped"
              className={`${selectTrigger} ${full}`}
              trigger={
                <>
                  <Swatch colour={groups.find((g) => g.id === group)?.colour} />
                  <SelectValue className="flex-1 truncate" />
                  <ChevronDownIcon aria-hidden="true" className="size-3.5 shrink-0 text-muted" />
                </>
              }
              onChange={edit(setGroup)}
            />
          </Row>

          <SectionHead>Connection</SectionHead>
          <Row label="Options">
            <div className="flex flex-wrap gap-x-4.5 gap-y-1.5 py-1">
              {option("connectOnLaunch", "Connect on launch")}
              {option("startOnConnect", "Start the bot on connect")}
              {option("record", "Record whole sessions")}
            </div>
          </Row>
          <Row label="Proxy">
            <Checkbox checked={proxyOn} onChange={edit(setProxyOn)}>
              Route via proxy
            </Checkbox>
          </Row>
          {proxyOn && (
            <>
              <Row label="Address">
                <div className="flex flex-wrap gap-1.5">
                  <Picker
                    label="Proxy type"
                    value={proxyKind}
                    options={PROXY_KINDS}
                    name={(k) => k}
                    className={`${selectTrigger} w-24`}
                    onChange={(next) => next && edit(setProxyKind)(next)}
                  />
                  <Input
                    aria-label="Proxy address"
                    value={proxyHost}
                    onValueChange={edit(setProxyHost)}
                    placeholder="0.0.0.0"
                    autoComplete="off"
                    required
                    className={`${inputBase} h-8 w-44 min-w-0 flex-1 sm:flex-none`}
                  />
                  <Input
                    aria-label="Proxy port"
                    value={proxyPort}
                    onValueChange={edit((v: string) => setProxyPort(v.replace(/\D/g, "")))}
                    placeholder="1080"
                    inputMode="numeric"
                    autoComplete="off"
                    required
                    className={`${inputBase} h-8 w-18 text-right tabular-nums`}
                  />
                </div>
              </Row>
              <Row label="User / Pass">
                <div className="flex flex-wrap items-center gap-1.5">
                  <Input
                    aria-label="Proxy user"
                    value={proxyUser}
                    onValueChange={edit(setProxyUser)}
                    placeholder="optional"
                    autoComplete="off"
                    className={`${inputBase} h-8 w-34 min-w-0 flex-1 sm:flex-none`}
                  />
                  <Secret
                    aria-label="Proxy password"
                    value={proxyPass}
                    onValueChange={edit(setProxyPass)}
                    saved={account?.proxy?.hasPassword === true}
                    placeholder="optional"
                    autoComplete="new-password"
                    className="w-34 min-w-0 flex-1 sm:flex-none"
                  />
                  <Button size="lg" onClick={() => testProxy()}>
                    Test
                  </Button>
                </div>
              </Row>
              {proxyNote && <Result ok={proxyNote.ok}>{proxyNote.text}</Result>}
            </>
          )}
        </div>
        {error && <p className="mt-3 text-danger">{error}</p>}
      </div>

      <footer className="flex min-h-12 shrink-0 flex-wrap items-center gap-2 border-t border-line px-4 py-2">
        {account && (
          <>
            <span
              className={`flex min-w-0 items-center gap-2 ${account.problem ? "text-danger" : "text-muted"}`}
            >
              <StatusDot status={account.status} />
              <span className="truncate">
                {account.problem && account.status === "offline"
                  ? account.problem
                  : statusText(account)}
              </span>
            </span>
            <Button className="ml-1" onClick={() => toggleConnection(account)}>
              {account.status === "offline" ? (
                <PlugIcon aria-hidden="true" />
              ) : (
                <UnplugIcon aria-hidden="true" />
              )}
              {connectionLabel(account.status)}
            </Button>
            <Menu>
              <MenuTrigger aria-label="More" className={buttonClass("ghost", "icon")}>
                <EllipsisIcon aria-hidden="true" />
              </MenuTrigger>
              <MenuContent align="start" className={popup}>
                <MenuItem
                  className={`${popupItem} text-danger`}
                  disabled={account.status !== "offline"}
                  onSelect={() => onDelete(account)}
                >
                  Delete account
                </MenuItem>
              </MenuContent>
            </Menu>
          </>
        )}
        <div className="ml-auto flex items-center gap-2">
          {account && dirty && (
            <span className="hidden text-xs text-muted sm:inline">Unsaved changes</span>
          )}
          {account ? (
            <Button disabled={!dirty} onClick={onRevert}>
              Revert
            </Button>
          ) : (
            accounts.length > 0 && <Button onClick={onCancel}>Cancel</Button>
          )}
          <Button type="submit" variant="primary" disabled={account !== undefined && !dirty}>
            {account ? "Save" : "Add account"}
          </Button>
        </div>
      </footer>
    </form>
  );
}

const PROXY_KINDS: ProxyKind[] = ["SOCKS5", "HTTP"];
/** A full-width field: as wide as the column, at most 260px. */
const full = "w-full sm:w-65";

function SectionHead({ first, children }: { first?: boolean; children: ReactNode }) {
  return (
    <h3 className={`col-span-2 ${sectionLabel} ${first ? "" : "mt-2 border-t border-line pt-2.5"}`}>
      {children}
    </h3>
  );
}

/** A password box; with one `saved`, empty keeps it and says so. */
function Secret({
  saved,
  className,
  placeholder,
  ...props
}: Omit<ComponentProps<typeof Input>, "className" | "type"> & {
  saved: boolean;
  className: string;
}) {
  return (
    <span className={`relative inline-flex ${className}`}>
      <Input
        type="password"
        required={!saved && placeholder === undefined}
        placeholder={saved ? "••••••••" : placeholder}
        className={`${input} ${saved && props.value === "" ? "pr-12" : ""}`}
        {...props}
      />
      {saved && props.value === "" && (
        <span className="pointer-events-none absolute top-1/2 right-2.5 -translate-y-1/2 text-[11px] text-muted/70">
          saved
        </span>
      )}
    </span>
  );
}

/** The server dropdown. A session id belongs to one server, so it can't keep the current one. */
function ServerSelect({
  value,
  onChange,
  canKeep,
}: {
  value: Server | null;
  onChange: (server: Server | null) => void;
  canKeep: boolean;
}) {
  return (
    <Picker
      label="Server"
      value={value}
      options={SERVERS}
      name={serverLabel}
      none={canKeep ? "Keep current server" : undefined}
      placeholder="Choose a server"
      className={`${selectTrigger} ${full}`}
      onChange={onChange}
    />
  );
}

const segment =
  "h-6.5 rounded-[5px] px-3 text-[13px] text-muted transition-colors data-checked:text-fg";

/** The Tools menu: the settings every account shares (who solves captchas, NaNaClient). */
function ToolsMenu() {
  const [open, setOpen] = useState<"captcha" | "nana" | "backup" | null>(null);
  // NaNaClient opens on the server's computer: only the desktop app's.
  const nana = useClient((s) => s.nana.available);
  return (
    <>
      <Menu>
        <MenuTrigger className={buttonClass("ghost")}>
          Tools
          <ChevronDownIcon aria-hidden="true" className="size-3.5 text-muted" />
        </MenuTrigger>
        <MenuContent align="end" className={popup}>
          <MenuItem className={popupItem} onSelect={() => setOpen("captcha")}>
            Captcha solver
          </MenuItem>
          {nana && (
            <MenuItem className={popupItem} onSelect={() => setOpen("nana")}>
              NaNaClient
            </MenuItem>
          )}
          <MenuItem className={popupItem} onSelect={() => setOpen("backup")}>
            Account backup
          </MenuItem>
        </MenuContent>
      </Menu>
      <CaptchaSolverDialog
        open={open === "captcha"}
        setOpen={(o) => setOpen(o ? "captcha" : null)}
      />
      <NanaClientDialog open={open === "nana"} setOpen={(o) => setOpen(o ? "nana" : null)} />
      <AccountBackupDialog open={open === "backup"} setOpen={(o) => setOpen(o ? "backup" : null)} />
    </>
  );
}
