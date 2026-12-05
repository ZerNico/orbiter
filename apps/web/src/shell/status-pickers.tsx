// The status bar's pickers: the account's profile, and what the map shows.

import {
  Menu,
  MenuCheckboxItem,
  MenuContent,
  MenuGroup,
  MenuGroupLabel,
  MenuItemIndicator,
  MenuRadioGroup,
  MenuRadioItem,
  MenuSeparator,
  MenuSub,
  MenuSubContent,
  MenuSubTrigger,
  MenuTrigger,
} from "@ui-sdk/react/menu";
import { SelectValue } from "@ui-sdk/react/select";
import { CheckIcon, ChevronRightIcon, ChevronUpIcon, LayersIcon } from "lucide-react";
import { Fragment } from "react";
import { call, useClient } from "../client";
import type { AccountView } from "../generated/AccountView";
import { HERO_TRAIL_STEPS, MAP_DISPLAY, setMapDisplay, useMapDisplay } from "../pages/map-display";
import { buttonClass } from "../ui/button";
import { popup, popupItem, sectionLabel } from "../ui/styles";
import { attempt } from "../ui/attempt";
import { Picker } from "../ui/select";

const trigger =
  "flex h-5 min-w-0 items-center gap-1 rounded px-1.5 text-muted outline-none hover:bg-hover hover:text-fg focus-visible:ring-1 focus-visible:ring-accent disabled:pointer-events-none disabled:opacity-40";

/** The profile `account` runs with; picking one gives it that profile. */
export function ProfilePicker({ account }: { account: AccountView }) {
  const profiles = useClient((s) => s.profiles);
  return (
    <Picker
      label="Profile"
      value={account.profile}
      options={profiles.map((p) => p.name)}
      name={(p) => p}
      className={`${trigger} max-w-56`}
      trigger={
        <>
          <span className="max-sm:hidden">Profile</span>
          <SelectValue className="truncate font-medium text-fg" />
          <ChevronUpIcon aria-hidden="true" className="size-3 shrink-0" />
        </>
      }
      onChange={(profile) => {
        if (!profile || profile === account.profile) return;
        void attempt(`Couldn't give ${account.name} that profile`, () =>
          call({ type: "SetAccountProfile", id: account.id, profile }),
        );
      }}
    />
  );
}

/** The Map display menu: what the map shows, for this browser. In a toolbar, as a
 * button with `label` (the replay's Display...). `disabled` greys it while there's no map. */
export function MapDisplayMenu({ label, disabled }: { label?: string; disabled?: boolean }) {
  const display = useMapDisplay();
  return (
    <Menu>
      {label ? (
        <MenuTrigger className={buttonClass()}>{label}</MenuTrigger>
      ) : (
        <MenuTrigger aria-label="Map display" className={trigger} disabled={disabled}>
          <LayersIcon aria-hidden="true" className="size-3.5 shrink-0" />
          <span className="max-sm:hidden">Map</span>
          <ChevronUpIcon aria-hidden="true" className="size-3 shrink-0" />
        </MenuTrigger>
      )}
      <MenuContent
        side={label ? "bottom" : "top"}
        align={label ? "start" : "end"}
        className={`${popup} max-h-(--available-height) overflow-y-auto`}
      >
        {MAP_DISPLAY.map((g, i) => (
          <Fragment key={g.group}>
            {i > 0 && <MenuSeparator className="my-1 h-px bg-line" />}
            <MenuGroup>
              <MenuGroupLabel className={`px-2 py-1 ${sectionLabel}`}>{g.group}</MenuGroupLabel>
              {g.items.map((item) => (
                <MenuCheckboxItem
                  key={item.key}
                  value={item.key}
                  checked={display[item.key]}
                  onCheckedChange={(on) => setMapDisplay(item.key, on)}
                  className={popupItem}
                >
                  <MenuItemIndicator
                    keepMounted
                    className="grid size-3.5 place-items-center data-unchecked:invisible"
                  >
                    <CheckIcon aria-hidden="true" />
                  </MenuItemIndicator>
                  {item.label}
                </MenuCheckboxItem>
              ))}
              {g.group === "Your ship" && (
                <MenuSub>
                  <MenuSubTrigger className={popupItem}>
                    <span className="size-3.5" />
                    Hero trail length
                    <span className="ml-auto pl-3 text-muted tabular-nums">
                      {display.heroTrail} s
                    </span>
                    <ChevronRightIcon aria-hidden="true" className="size-3.5 text-muted" />
                  </MenuSubTrigger>
                  <MenuSubContent className={`${popup} max-h-(--available-height) overflow-y-auto`}>
                    <MenuRadioGroup
                      value={String(display.heroTrail)}
                      onValueChange={(value) => setMapDisplay("heroTrail", Number(value))}
                    >
                      {HERO_TRAIL_STEPS.map((s) => (
                        <MenuRadioItem key={s} value={String(s)} className={popupItem}>
                          <MenuItemIndicator
                            keepMounted
                            className="grid size-3.5 place-items-center data-unchecked:invisible"
                          >
                            <CheckIcon aria-hidden="true" />
                          </MenuItemIndicator>
                          <span className="tabular-nums">{s} s</span>
                        </MenuRadioItem>
                      ))}
                    </MenuRadioGroup>
                  </MenuSubContent>
                </MenuSub>
              )}
            </MenuGroup>
          </Fragment>
        ))}
      </MenuContent>
    </Menu>
  );
}
