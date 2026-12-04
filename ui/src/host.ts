/* What the new screens ask of the old page (ui/index.html) while both exist: the old page hands these over once with
   fridae.setHost({...}). Each is a function the old page already had; a screen never reaches into the old page any
   other way. */
export type Host = {
  refresh(): Promise<void>;                       /* ask the app's status again (and put it in the store) */
  panelOpened(first: Element | null): void;       /* a window opened over the page: the keyboard goes to `first` */
  panelClosed(): void;                            /* and closed: the keyboard goes back, unless another is still open */
  closePops(): void; closeProject(): void;        /* the message box's menus, and the project's panel */
  loadProjects(): Promise<void>;                  /* the list of projects is asked for again (and put in the store) */
  /* what the sidebar and Overview press */
  showAll(): void; showNewProject(): void; setView(view: string): void;
  showProject(path: string, tab?: string): void;  /* a project comes to the front, on its last tab ("" is No project) */
  newChat(path: string): void;                    /* a new chat in that project: its empty page and the message box */
  openChat(id: string): void;                     /* an open chat comes to the front */
  openChatById(id: string): void;                 /* the same for any chat: a saved one is opened first */
  openSaved(id: string, tab?: string): Promise<void>; /* open a saved chat by id onto the sidebar/chat stage */
  hydrateSnapshot(id: string, snapshot: any[]): void; /* populate a chat pane immediately from an RPC snapshot */
  chatMoved(id: string, project: any): void;      /* a chat was moved to another project (`project` as its "project" event) */
  openWaiting(path: string, id?: string): void;   /* to what waits for the user on a project, at the end of its chat */
  projectRenamed(path: string, name: string): Promise<void>;
  ink(): string;                                  /* the text colour as "r,g,b", for what is drawn on a canvas */
  projectDeleted(path: string): Promise<void>;    /* it left the list: the page goes elsewhere if it was in front */
  say(text: string): void;                        /* one line over the message box */
  anyBusy(): boolean;                             /* some chat is working */
  example(text: string): void;                    /* a Guide row: close Settings and put its example in the message box (or open its page) */
  allowCommands(names: string[], allow: boolean): Promise<boolean>;
  reloadSaved(): Promise<void>;
  setScale(v: number): void; setTheme(next: { id: string; mode: string }): void;
  themes(): { THEMES: any; ORDER: string[]; colors(id: string, appearance: string): any };
  swarmCeiling(n: number): void;                  /* Most experts at once was changed */
  remoteEvents(list: any[]): void;                /* events from another computer, already in the page's names (ui/src/remote) */
};
const missing = new Proxy({}, { get: () => () => undefined }) as Host;
export let host: Host = missing;
export function setHost(h: Host) { host = h; }
