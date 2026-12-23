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
import { SettleNotice } from "./SettleNotice";

let PromoNavCached: ComponentType | null = null, promoNavPending: Promise<ComponentType> | null = null;
function LazyPromoNav() {
  const [Comp, setComp] = useState<ComponentType | null>(() => PromoNavCached);
  useEffect(() => {
    if (PromoNavCached) return;
    let alive = true;
    promoNavPending = promoNavPending || import("../promos/PromoNav").then((m) => (PromoNavCached = m.PromoNav));
    void promoNavPending.then((c) => { if (alive) setComp(() => c); }, () => { promoNavPending = null; });
    return () => { alive = false; };
  }, []);
  return Comp ? <Comp /> : null;
}

let OvNavCached: ComponentType | null = null, ovNavPending: Promise<ComponentType> | null = null;
function LazyOvNav() {
  const [Comp, setComp] = useState<ComponentType | null>(() => OvNavCached);
  useEffect(() => {
    if (OvNavCached) return;
    let alive = true;
    ovNavPending = ovNavPending || import("../overview/OvNav").then((m) => (OvNavCached = m.OvNav));
    void ovNavPending.then((c) => { if (alive) setComp(() => c); }, () => { ovNavPending = null; });
    return () => { alive = false; };
  }, []);
  return Comp ? <Comp /> : null;
}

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
      <Foot />
      <div class="side-body-wrap">
        <ProjectBar />
        <List />
        <SettleNotice />
      </div>
      {sideAlt && <div class="pr-side">{promos ? <LazyPromoNav /> : <LazyOvNav />}</div>}
      <RenameBox />
      <Grip id="side-grip" />
    </>
  );
}

export function SideOver() {
  return <><CompactNav /><ProjectMenu /><DeleteProject /><DeleteChat /><LazySetupWizard /></>;
}
