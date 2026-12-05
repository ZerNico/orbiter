// The account's game chat as a tab of its side panel: Reconnect, a tab per room and one of
// whispers, the picked one's lines and the line to send. Read from the game's Chat window each
// second while it shows.

import { useState } from "react";

import { call } from "../client";
import type { AccountView } from "../generated/AccountView";
import { useWindowView } from "../windows/game-windows";
import { ActButton, ChatLines, Segments, type Runner } from "../windows/window-page";
import { attempt } from "../ui/attempt";

export function ChatPanel({ account }: { account: AccountView }) {
  const { read, refresh } = useWindowView(account.id, "chat");
  const [tab, setTab] = useState<string | null>(null);
  const view = read?.view;
  const page = view?.page;
  const section = page?.sections[0];
  const runner: Runner = {
    off: () => (view?.onMap ? null : account.status === "offline" ? "Offline" : "Not on a map"),
    run: (act, values) =>
      attempt("Chat: couldn't do it", async () => {
        if (act.run.type !== "window") return;
        await call({
          type: "WindowAction",
          id: account.id,
          action: { ...act.run.action, ...values } as never,
        });
        refresh();
      }),
  };
  const room = tab ?? section?.tabs.find((t) => t.on)?.id ?? section?.tabs[0]?.id ?? "";
  const layout = section?.layout;
  return (
    <>
      <div className="flex items-center gap-2">
        <h2 className="flex-1 text-xs font-semibold">Chat</h2>
        {page?.actions.map((a) => (
          <ActButton key={a.label} act={a} runner={runner} />
        ))}
      </div>
      {page?.notice && <p className="text-xs text-danger">{page.notice}</p>}
      {!section || layout?.type !== "chat" ? (
        <p className="text-xs text-muted">Loading…</p>
      ) : (
        <>
          {section.tabs.length > 0 && (
            <div className="-mb-1 overflow-x-auto [scrollbar-width:none]">
              <Segments tabs={section.tabs} value={room} pick={setTab} label="Room" />
            </div>
          )}
          <ChatLines
            items={section.items.filter((i) => i.group === room)}
            room={room}
            send={layout.send}
            retry={layout.retry}
            runner={runner}
          />
        </>
      )}
    </>
  );
}
