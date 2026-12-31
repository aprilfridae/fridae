import { NewBot } from "../manager/NewBot";
import { CompactNav, desk } from "./CompactNav";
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
import { botsPage } from "../bots/page";
import { Roster } from "../bots/Roster";

const PromoNav = later(() => import("../promos/PromoNav").then((m) => m.PromoNav));
const SetupWizard = laterWhen(() => useStore((s) => !!s.status.first_run || s.wizardPreview), () => import("../setup/SetupWizard").then((m) => m.SetupWizard));

export function Sidebar() {
  const busy = useStore((s) => s.chats.some((p) => p.busy));
  const promos = useStore((s) => s.nav.view === "promos");
  const bots = botsPage.use() && !promos;
  const foot = <Foot key="foot" />, first = desk.use(); // navigation first where layout.css lays the page out, at the thumb elsewhere
  useEffect(() => { document.body.classList.toggle("working", busy); }, [busy]);
  useLayoutEffect(() => { document.body.classList.toggle("promos-side", promos); }, [promos]);
  useLayoutEffect(() => { document.body.classList.toggle("bots-side", bots); }, [bots]);
  return (
    <>
      <div class="mark" data-drag><SideHead /></div>
      {first && foot}
      <div class="side-body-wrap">
        <ProjectBar />
        <List />
        <SettleNotice />
      </div>
      {promos && <div class="pr-side"><PromoNav /></div>}
      {bots && <div class="pr-side bt-side"><Roster /></div>}
      {!first && foot}
      <RenameBox />
      <Grip id="side-grip" />
    </>
  );
}

export function SideOver() {
  return <><CompactNav /><ProjectMenu /><DeleteProject /><DeleteChat /><NewBot /><SetupWizard /></>;
}
