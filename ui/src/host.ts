/* Host bridge handed over by the app shell via window.fridae.setHost. */
export type Host = {
  refresh(): Promise<void>;
  panelOpened(first: Element | null): void;
  panelClosed(): void;
  closePops(): void;
  closeProject(): void;
  loadProjects(): Promise<void>;
  showAll(): void;
  showNewProject(): void;
  setView(view: string): void;
  showProject(path: string, tab?: string): void;
  newChat(path: string): void;
  openChat(id: string): void;
  openChatById(id: string): void | Promise<void>;
  openSaved(id: string, tab?: string): Promise<void>;
  hydrateSnapshot(id: string, snapshot: any[]): void;
  chatMoved(id: string, project: any): void;
  openWaiting(path: string, id?: string): void;
  projectRenamed(path: string, name: string): Promise<void>;
  ink(): string;
  projectDeleted(path: string): Promise<void>;
  say(text: string): void;
  sayTop(text: string, more?: HTMLElement): void;
  anyBusy(): boolean;
  example(text: string): void;
  allowCommands(names: string[], allow: boolean): Promise<boolean>;
  reloadSaved(): Promise<void>;
  setScale(v: number): void;
  setTheme(next: { id: string; mode: string }): void;
  themes(): { THEMES: any; ORDER: string[]; colors(id: string, appearance: string): any };
  remoteEvents(list: any[]): void;
};
export let host: Host = new Proxy({}, { get: () => () => undefined }) as Host;
export function setHost(h: Host) { host = h; }
