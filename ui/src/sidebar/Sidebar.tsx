/* The sidebar: an empty head that moves the window (the Mac's window buttons sit in it), the list (List.tsx), or
   while a game's Promos is in front its promos (ui/src/promos/PromoNav.tsx), the foot (Foot.tsx), and its right edge, which is a handle
   (Grip.tsx). The project's menu, the dialog that asks before a project goes and the pairing dialog (ui/src/remote)
   are drawn over the page (SideOver), outside the part of it that goes inert under a window. */
import { useEffect } from "preact/hooks";
import { useStore } from "../store";
import { DeleteProject } from "./DeleteProject";
import { Foot } from "./Foot";
import { Grip } from "./Grip";
import { List } from "./List";
import { ProjectMenu } from "./ProjectMenu";
import { RenameBox } from "./Rename";
import "./sidebar.css";
import { Brand } from "../ui/Brand";
import { Pair } from "../remote/Pair";
import { PromoNav } from "../promos/PromoNav";

export function Sidebar() {
  const busy = useStore((s) => s.chats.some((p) => p.busy)), promos = useStore((s) => s.nav.view === "promos");
  /* body.working: something works (the logo at the top turns) */
  useEffect(() => { document.body.classList.toggle("working", busy); }, [busy]);
  /* body.promos-side: a game's Promos is in front, and the sidebar is its list (its chats step aside) */
  useEffect(() => { document.body.classList.toggle("promos-side", promos); }, [promos]);
  return (
    <>
      <div class="mark" data-drag><Brand /></div>
      <List />
      {promos && <div class="pr-side"><PromoNav /></div>}
      <Foot />
      <RenameBox />
      <Grip />
    </>
  );
}
export function SideOver() {
  return <><ProjectMenu /><DeleteProject /><Pair /></>;
}
