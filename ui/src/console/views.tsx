/* What draws each page of a server's own page: Settings' own components where it has them. */
import { lazyPage, VIEWS, type Views } from "../settings/Settings";
import { Access } from "./Access";
import { Bots } from "./Bots";
import { Logs } from "./Logs";
import { Overview } from "./Overview";
import { Updates } from "./Updates";

export const views: Views = {
  ...VIEWS, server: Overview, updates: Updates, logs: Logs, access: Access, bots: Bots,
  github: lazyPage(() => import("../settings/Tools").then((m) => m.ServerTools)),
  computers: lazyPage(() => import("../settings/Remote").then((m) => m.ServerComputers), true),
};
