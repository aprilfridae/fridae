/* The sidebar: an empty head that moves the window (the Mac's window buttons sit in it), the list (List.tsx), or
   while a game's Promos is in front its promos (ui/src/promos/PromoNav.tsx), while Overview is in front its maps
   (ui/src/overview/OvNav.tsx), the foot (Foot.tsx, the control center), and its right edge, which is a handle
   (Grip.tsx). The right-click menu, the dialogs that ask before a project or a chat goes and the pairing dialog (ui/src/remote)
   are drawn over the page (SideOver), outside the part of it that goes inert under a window. */
import { useEffect, useLayoutEffect } from "preact/hooks";
import { useStore } from "../store";
import { DeleteChat } from "./DeleteChat";
import { DeleteProject } from "./DeleteProject";
import { DirectorRow } from "./DirectorRow";
import { Foot } from "./Foot";
import { Grip } from "./Grip";
import { List } from "./List";
import { ProjectMenu } from "./ProjectMenu";
import { RenameBox } from "./Rename";
import "./sidebar.css";
import { Brand } from "../ui/Brand";
import { PromoNav } from "../promos/PromoNav";
import { OvNav } from "../overview/OvNav";

export function Sidebar() {
  const busy = useStore((s) => s.chats.some((p) => p.busy)), promos = useStore((s) => s.nav.view === "promos"), ov = useStore((s) => s.nav.view === "all");
  const modalOpen = useStore((s) => s.routinesOpen || s.settings.open || s.usageOpen);
  /* body.working: something works (the logo at the top turns) */
  useEffect(() => { document.body.classList.toggle("working", busy); }, [busy]);
  /* body.promos-side: a game's Promos or Overview is in front, and the sidebar is its list (the chats step aside);
     set as soon as it is drawn, so a change of screen slides to it (screen.ts) */
  useLayoutEffect(() => { document.body.classList.toggle("promos-side", promos || ov); }, [promos, ov]);
  return (
    <>
      <div class="mark" data-drag><Brand /></div>
      {!promos && !ov && !modalOpen && <DirectorRow />}
      <List />
      {promos && <div class="pr-side"><PromoNav /></div>}
      {ov && <div class="pr-side"><OvNav /></div>}
      <Foot />
      <RenameBox />
      <Grip />
    </>
  );
}
export function SideOver() {
  return <><ProjectMenu /><DeleteProject /><DeleteChat /></>;
}
