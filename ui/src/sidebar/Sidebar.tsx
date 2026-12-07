/* The sidebar: an empty head that moves the window (the Mac's window buttons sit in it), the list (List.tsx), or
   while a game's Promos is in front its promos (ui/src/promos/PromoNav.tsx), while Overview is in front its maps
   (ui/src/overview/OvNav.tsx), the foot (Foot.tsx, the control center), and its right edge, which is a handle
   (Grip.tsx). The right-click menu, the dialogs that ask before a project or a chat goes and the pairing dialog (ui/src/remote)
   are drawn over the page (SideOver), outside the part of it that goes inert under a window. */
import { useEffect, useLayoutEffect } from "preact/hooks";
import { useStore } from "../store";
import { DeleteChat } from "./DeleteChat";
import { DeleteProject } from "./DeleteProject";
import { Foot } from "./Foot";
import { Grip } from "./Grip";
import { List } from "./List";
import { ProjectBar, ProjectSwitcher } from "./ProjectBar";
import { ProjectMenu } from "./ProjectMenu";
import { RenameBox } from "./Rename";
import "./sidebar.css";
import { Brand } from "../ui/Brand";
import { PromoNav } from "../promos/PromoNav";
import { OvNav } from "../overview/OvNav";
import { useHeadlessServers } from "../agents/servers";
import { WizardPreviewModal } from "../chat/StartCard";

export function Sidebar() {
  useHeadlessServers();
  const busy = useStore((s) => s.chats.some((p) => p.busy));
  const promos = useStore((s) => s.nav.view === "promos");
  const allView = useStore((s) => s.nav.view === "all");
  const sideAlt = promos || allView;
  /* body.working: something works (the logo at the top turns) */
  useEffect(() => { document.body.classList.toggle("working", busy); }, [busy]);
  /* body.promos-side: Promos or 3D Viewer is in front, and the sidebar swaps to its sub-nav */
  useLayoutEffect(() => { document.body.classList.toggle("promos-side", sideAlt); }, [sideAlt]);
  return (
    <>
      <div class="mark" data-drag><Brand /></div>
      <ProjectBar />
      <List />
      {sideAlt && <div class="pr-side">{promos ? <PromoNav /> : <OvNav />}</div>}
      <Foot />
      <RenameBox />
      <Grip id="side-grip" />
    </>
  );
}
export function SideOver() {
  return <><ProjectSwitcher /><ProjectMenu /><DeleteProject /><DeleteChat /><WizardPreviewModal /></>;
}
