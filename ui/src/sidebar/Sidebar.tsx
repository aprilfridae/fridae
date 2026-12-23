import { CompactNav } from "./CompactNav";
import { useEffect, useLayoutEffect } from "preact/hooks";
import { useStore } from "../store";
import { later, laterWhen } from "../ui/later";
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
import { SettleNotice } from "./SettleNotice";
import { phone } from "../phone/mode";

const PromoNav = later(() => import("../promos/PromoNav").then((m) => m.PromoNav));
const OvNav = later(() => import("../overview/OvNav").then((m) => m.OvNav));
const SetupWizard = laterWhen(() => useStore((s) => !!s.status.first_run || s.wizardPreview), () => import("../setup/SetupWizard").then((m) => m.SetupWizard));

export function Sidebar() {
  const busy = useStore((s) => s.chats.some((p) => p.busy));
  const promos = useStore((s) => s.nav.view === "promos");
  const sideAlt = useStore((s) => s.nav.view === "promos" || s.nav.view === "all");
  const small = phone.use();
  useEffect(() => { document.body.classList.toggle("working", busy); }, [busy]);
  useLayoutEffect(() => { document.body.classList.toggle("promos-side", sideAlt); }, [sideAlt]);
  if (small) return null; // a phone has its own lists (phone/)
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
  const small = phone.use();
  return <>{!small && <CompactNav />}<ProjectMenu /><DeleteProject /><DeleteChat /><SetupWizard /></>;
}
