import { CompactNav } from "./CompactNav";
import { useEffect, useLayoutEffect } from "preact/hooks";
import { useStore } from "../store";
import { DeleteChat } from "./DeleteChat";
import { DeleteProject } from "./DeleteProject";
import { Foot } from "./Foot";
import { Grip } from "./Grip";
import { List } from "./List";
import { ProjectBar } from "./ProjectBar";
import { ProjectMenu } from "./ProjectMenu";
import { RenameBox } from "./Rename";
import "./sidebar.css";
import { SideHead } from "./SideHead";
import { PromoNav } from "../promos/PromoNav";
import { OvNav } from "../overview/OvNav";
import { useHeadlessServers } from "../agents/servers";
import { WizardPreviewModal } from "../chat/StartCard";
import { SettleNotice } from "./SettleNotice";

export function Sidebar() {
  useHeadlessServers();
  const busy = useStore((s) => s.chats.some((p) => p.busy));
  const promos = useStore((s) => s.nav.view === "promos");
  const sideAlt = useStore((s) => s.nav.view === "promos" || s.nav.view === "all");
  useEffect(() => { document.body.classList.toggle("working", busy); }, [busy]);
  useLayoutEffect(() => { document.body.classList.toggle("promos-side", sideAlt); }, [sideAlt]);
  return (
    <>
      <div class="mark" data-drag><SideHead /></div>
      <div class="side-body-wrap">
        <ProjectBar />
        <List />
        <SettleNotice />
      </div>
      {sideAlt && <div class="pr-side">{promos ? <PromoNav /> : <OvNav />}</div>}
      <Foot />
      <RenameBox />
      <Grip id="side-grip" />
    </>
  );
}

export function SideOver() {
  return <><CompactNav /><ProjectMenu /><DeleteProject /><DeleteChat /><WizardPreviewModal /></>;
}
