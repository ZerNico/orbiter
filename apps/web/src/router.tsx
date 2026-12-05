// The routes: the fleet at `/`, an account's page at `/accounts/$id`, in the shell's layout.

import { createRootRoute, createRoute, createRouter } from "@tanstack/react-router";
import { AccountPage } from "./pages/account";
import { FleetPage } from "./pages/fleet";
import { Layout } from "./shell/layout";
import { FLEET_FILTERS, type FleetFilter } from "./ui/status";

const root = createRootRoute({ component: Layout });

const routeTree = root.addChildren([
  createRoute({
    getParentRoute: () => root,
    path: "/",
    component: FleetPage,
    // `?status=running`: Fleet filtered as that chip does (the status bar's counts link here).
    validateSearch: (search: Record<string, unknown>): { status?: FleetFilter } => {
      const status = FLEET_FILTERS.find((f) => f.key === search.status)?.key;
      return status ? { status } : {};
    },
  }),
  createRoute({ getParentRoute: () => root, path: "/accounts/$id", component: AccountPage }),
]);

export const router = createRouter({ routeTree });

declare module "@tanstack/react-router" {
  interface Register {
    router: typeof router;
  }
}
