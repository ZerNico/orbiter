// The Account groups dialog, opened from the Fleet's Groups…: the groups (dragged into order), and
// the chosen one's name and colour.

import { AlertDialog, createConfirm } from "@ui-sdk/react/alert-dialog";
import { Dialog, DialogBackdrop, DialogClose, DialogContent } from "@ui-sdk/react/dialog";
import { Input } from "@ui-sdk/react/input";
import { GripVerticalIcon, PlusIcon } from "lucide-react";
import { useState } from "react";

import { PALETTE, Swatch } from "../accounts/groups";
import { call, useClient, useAccounts } from "../client";
import type { AccountGroup } from "../generated/AccountGroup";
import { Button, buttonClass } from "../ui/button";
import {
  ConfirmBody,
  ConfirmContent,
  DialogHeader,
  dialogBody,
  dialogFooter,
  FormRow,
  formGrid,
} from "../ui/dialog";
import { backdrop, dialog, input } from "../ui/styles";
import { attempt } from "../ui/attempt";
import { lowerHalf, moveBefore } from "../ui/list";

export function AccountGroupsDialog({
  open,
  setOpen,
}: {
  open: boolean;
  setOpen: (open: boolean) => void;
}) {
  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogBackdrop className={backdrop} />
      <DialogContent className={`${dialog} w-[min(28.75rem,calc(100vw-2rem))]`}>
        <DialogHeader>Account groups</DialogHeader>
        <Groups />
      </DialogContent>
      <ConfirmDeleteGroup />
    </Dialog>
  );
}

const confirmDelete = createConfirm<string>();

function ConfirmDeleteGroup() {
  return (
    <AlertDialog controller={confirmDelete.controller}>
      <ConfirmContent<string>>
        {(name) => (
          <ConfirmBody
            title={`Delete "${name}"?`}
            description="Its accounts are not deleted: they move to Ungrouped."
            confirm="Delete group"
            destroys
          />
        )}
      </ConfirmContent>
    </AlertDialog>
  );
}

function Groups() {
  const groups = useClient((s) => s.groups);
  const accounts = useAccounts();
  const [chosen, setChosen] = useState<string | null>(groups[0]?.id ?? null);
  const [dragged, setDragged] = useState<string | null>(null);
  const group = groups.find((g) => g.id === chosen);

  function move(id: string, before: number) {
    const order = moveBefore(
      groups.map((g) => g.id),
      id,
      groups[before]?.id ?? null,
    );
    if (order.join() === groups.map((g) => g.id).join()) return;
    void attempt("Couldn't reorder the groups", () =>
      call({ type: "ReorderAccountGroups", ids: order }),
    );
  }

  async function create() {
    const used = new Set(groups.map((g) => g.colour));
    const colour = PALETTE.find((c) => !used.has(c)) ?? PALETTE[groups.length % PALETTE.length]!;
    await attempt("Couldn't add a group", async () => {
      const { id } = await call({
        type: "CreateAccountGroup",
        name: "New group",
        colour,
      });
      setChosen(id);
    });
  }

  async function remove(target: AccountGroup) {
    if (!(await confirmDelete(target.name))) return;
    await attempt("Couldn't delete the group", () =>
      call({ type: "DeleteAccountGroup", id: target.id }),
    );
    setChosen(groups.find((g) => g.id !== target.id)?.id ?? null);
  }

  return (
    <>
      <div className={dialogBody}>
        {groups.length === 0 ? (
          <p className="py-6 text-center text-muted">No groups yet.</p>
        ) : (
          <ul
            aria-label="Groups"
            className="overflow-hidden rounded-md border border-line bg-bg"
            onDragOver={(e) => e.preventDefault()}
          >
            {groups.map((g, i) => (
              <li
                key={g.id}
                draggable
                onDragStart={(e) => {
                  e.dataTransfer.effectAllowed = "move";
                  setDragged(g.id);
                }}
                onDragEnd={() => setDragged(null)}
                onDrop={(e) => {
                  e.preventDefault();
                  if (dragged) move(dragged, lowerHalf(e) ? i + 1 : i);
                }}
                className={`border-t border-line first:border-t-0 ${dragged === g.id ? "opacity-50" : ""}`}
              >
                <button
                  type="button"
                  aria-current={g.id === chosen}
                  onClick={() => setChosen(g.id)}
                  onKeyDown={(e) => {
                    // Alt+↑/↓ moves it, as dragging does.
                    if (!e.altKey) return;
                    if (e.key === "ArrowUp" && i > 0) move(g.id, i - 1);
                    if (e.key === "ArrowDown" && i < groups.length - 1) move(g.id, i + 2);
                  }}
                  className="flex h-9 w-full cursor-default items-center gap-2.5 px-2.5 text-left hover:bg-hover aria-[current=true]:bg-active"
                >
                  <GripVerticalIcon
                    aria-hidden="true"
                    className="size-3.5 shrink-0 cursor-grab text-muted/60"
                  />
                  <Swatch colour={g.colour} className="size-2.5" />
                  <span className="min-w-0 flex-1 truncate">{g.name}</span>
                  <span className="text-muted tabular-nums">
                    {accounts.filter((a) => a.group === g.id).length}
                  </span>
                </button>
              </li>
            ))}
          </ul>
        )}
        {group && <Editor key={group.id} group={group} />}
      </div>
      <div className={dialogFooter}>
        <Button onClick={() => create()}>
          <PlusIcon aria-hidden="true" />
          New group
        </Button>
        <Button variant="danger" disabled={!group} onClick={() => group && remove(group)}>
          Delete group
        </Button>
        <span className="flex-1" />
        <DialogClose className={buttonClass()}>Close</DialogClose>
      </div>
    </>
  );
}

/** The chosen group's name (saved on Enter or leaving the box) and colour. */
function Editor({ group }: { group: AccountGroup }) {
  const [name, setName] = useState(group.name);
  const save = (change: Partial<AccountGroup>) =>
    attempt("Couldn't change the group", () =>
      call({ type: "UpdateAccountGroup", group: { ...group, ...change } }),
    );
  const saveName = () => {
    if (name.trim() && name.trim() !== group.name) void save({ name });
  };
  return (
    <div className={formGrid}>
      <FormRow label="Name">
        <Input
          className={input}
          value={name}
          onValueChange={setName}
          onBlur={saveName}
          onKeyDown={(e) => {
            if (e.key === "Enter") saveName();
          }}
        />
      </FormRow>
      <FormRow label="Colour">
        <div role="radiogroup" aria-label="Colour" className="flex flex-wrap gap-1.5 py-0.5">
          {PALETTE.map((c) => (
            <button
              key={c}
              type="button"
              role="radio"
              aria-checked={group.colour === c}
              aria-label={c}
              onClick={() => void save({ colour: c })}
              className="size-5 rounded-[5px] outline-offset-1 aria-checked:outline-2 aria-checked:outline-white"
              style={{ background: c }}
            />
          ))}
        </div>
      </FormRow>
    </div>
  );
}
