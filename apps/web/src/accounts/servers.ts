// DarkOrbit's servers, their names and order.

import type { Server } from "../generated/Server";
import type { Assert } from "../ui/assert";

/** Every server. */
export const SERVERS = [
  "gbl1",
  "gbl2",
  "gbl3",
  "gbl4",
  "gbl5",
  "int1",
  "int2",
  "int5",
  "int6",
  "int7",
  "int11",
  "int14",
  "mx1",
  "us2",
  "de2",
  "de4",
  "es1",
  "fr1",
  "pl3",
  "ru1",
  "ru5",
  "tr3",
  "tr4",
  "tr5",
] as const satisfies readonly Server[];

/** Fails to compile if the Rust `Server` enum has a server this list lacks. */
export type EveryServerListed = Assert<
  [Exclude<Server, (typeof SERVERS)[number]>] extends [never] ? true : false
>;

export const serverLabel = (server: Server) => server.toUpperCase();
