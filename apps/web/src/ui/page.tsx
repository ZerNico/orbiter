// A page in the main area: header bar and content.

import type { ReactNode } from "react";

/** A page in the main area: a header bar with the title and actions, then the content. */
export function Page({
  title,
  actions,
  children,
}: {
  title: ReactNode;
  actions?: ReactNode;
  children: ReactNode;
}) {
  return (
    <>
      <header className="flex h-12 shrink-0 items-center gap-3 border-b border-line px-5">
        <h1 className="flex min-w-0 flex-1 items-center gap-2 truncate text-sm font-semibold">
          {title}
        </h1>
        {actions}
      </header>
      <div className="min-h-0 flex-1 overflow-y-auto p-5">{children}</div>
    </>
  );
}
