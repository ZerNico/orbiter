// The bar over a library of named things (rotation plans, schedules): the one in use picked from
// the list, New, and Duplicate, Rename and Delete behind ⋯; naming one is an inline form.

import { Input } from "@ui-sdk/react/input";
import { Popover, PopoverContent, PopoverTrigger } from "@ui-sdk/react/popover";
import { EllipsisIcon } from "lucide-react";
import { useState, type FormEvent, type ReactNode } from "react";
import { confirmDelete } from "../accounts/actions";
import { attempt } from "../ui/attempt";
import { Button, buttonClass } from "../ui/button";
import { inputBase, popup } from "../ui/styles";
import { Choice } from "./fields";

/** `name`, or `name 2`, `name 3`…: the first that isn't `taken`. */
export function freeName(taken: readonly string[], name: string) {
  let n = 1;
  const at = (i: number) => (i === 1 ? name : `${name} ${i}`);
  while (taken.includes(at(n))) n++;
  return at(n);
}

type Naming = { kind: "new" | "copy" | "rename"; value: string };

export function LibraryBar({
  noun,
  label,
  names,
  active,
  none,
  use,
  create,
  rename,
  remove,
  removeDetail,
  first,
  beside,
  children,
}: {
  /** What one is: "plan". */
  noun: string;
  /** Before the picker: "Plan". */
  label: string;
  names: string[];
  active: string | null;
  /** The label of "none in use", if that's a choice. */
  none?: string;
  use: (name: string | null) => void;
  /** Saves a new one, or a copy of the active one. */
  create: (name: string, copy: boolean) => Promise<void>;
  rename: (from: string, to: string) => Promise<unknown>;
  remove: (name: string) => Promise<unknown>;
  /** What a delete means, under the question. */
  removeDetail: string;
  /** With none yet: the heading over the button that names the first. */
  first?: string;
  /** Right after the picker. */
  beside?: ReactNode;
  /** After the bar's own controls. */
  children?: ReactNode;
}) {
  const [naming, setNaming] = useState<Naming | null>(null);
  const fresh = () => setNaming({ kind: "new", value: freeName(names, noun) });

  async function submit(e: FormEvent) {
    e.preventDefault();
    if (!naming) return;
    const to = naming.value.trim();
    let done = false;
    await attempt(`Couldn't save the ${noun}`, async () => {
      if (names.includes(to)) throw new Error(`A ${noun} named '${to}' already exists`);
      if (naming.kind === "rename" && active) await rename(active, to);
      else await create(to, naming.kind === "copy");
      done = true;
    });
    if (done) setNaming(null);
  }

  async function onRemove() {
    if (!active) return;
    if (!(await confirmDelete({ name: active, detail: removeDetail }))) return;
    await attempt(`Couldn't delete ${active}`, () => remove(active));
  }

  if (naming) {
    return (
      <form onSubmit={(e) => void submit(e)} className="flex min-h-8 flex-wrap items-center gap-2">
        <span className="text-muted">
          {{ new: `New ${noun}`, copy: "Duplicate as", rename: "Rename to" }[naming.kind]}
        </span>
        <div className="w-56 max-w-full">
          <Input
            aria-label="Name"
            value={naming.value}
            onValueChange={(value) => setNaming({ ...naming, value })}
            autoFocus
            className={`${inputBase} h-7 w-full`}
          />
        </div>
        <Button type="submit" variant="primary" disabled={naming.value.trim() === ""}>
          {naming.kind === "rename" ? "Rename" : "Create"}
        </Button>
        <Button onClick={() => setNaming(null)}>Cancel</Button>
      </form>
    );
  }

  if (first && names.length === 0) {
    return (
      <div className="flex flex-col items-start gap-2">
        <p className="font-medium">{first}</p>
        <Button variant="primary" onClick={fresh}>
          New {noun}
        </Button>
      </div>
    );
  }

  return (
    <div className="flex min-h-8 flex-wrap items-center gap-2">
      <span className="text-muted">{label}</span>
      <Choice
        compact
        label={label}
        value={active}
        options={names}
        name={(n) => n}
        none={none}
        width="w-44"
        onChange={use}
      />
      {beside}
      <Button onClick={fresh}>New</Button>
      {active && names.includes(active) && (
        <Popover>
          <PopoverTrigger aria-label="More" className={buttonClass("default", "icon")}>
            <EllipsisIcon aria-hidden="true" />
          </PopoverTrigger>
          <PopoverContent className={`${popup} flex flex-col p-1`}>
            <Button
              variant="ghost"
              className="justify-start"
              onClick={() => setNaming({ kind: "copy", value: freeName(names, `${active} copy`) })}
            >
              Duplicate
            </Button>
            <Button
              variant="ghost"
              className="justify-start"
              onClick={() => setNaming({ kind: "rename", value: active })}
            >
              Rename
            </Button>
            <Button
              variant="ghost"
              className="justify-start text-danger"
              onClick={() => void onRemove()}
            >
              Delete
            </Button>
          </PopoverContent>
        </Popover>
      )}
      {children}
    </div>
  );
}
