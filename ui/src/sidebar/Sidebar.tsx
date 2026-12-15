import { CompactNav } from "./CompactNav";
import type { ComponentType } from "preact";
import { useEffect, useLayoutEffect, useState } from "preact/hooks";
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
import { SettleNotice } from "./SettleNotice";

let SetupCached: ComponentType | null = null, setupPending: Promise<ComponentType> | null = null;
function LazySetupWizard() {
  const active = useStore((s) => !!s.status.first_run || s.wizardPreview);
  const [Comp, setComp] = useState<ComponentType | null>(() => SetupCached);
  useEffect(() => {
    if (!active || SetupCached) return;
    let alive = true;
    setupPending = setupPending || import("../setup/SetupWizard").then((m) => (SetupCached = m.SetupWizard));
    void setupPending.then((c) => { if (alive) setComp(() => c); }, () => { setupPending = null; });
    return () => { alive = false; };
  }, [active]);
  return Comp && active ? <Comp /> : null;
}

export function Sidebar() {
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
  return <><CompactNav /><ProjectMenu /><DeleteProject /><DeleteChat /><LazySetupWizard /></>;
}
