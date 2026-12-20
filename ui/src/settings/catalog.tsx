import { plugins } from "../../../official-plugins/registry";
import { cell } from "../store";


const PromosIcon = <svg aria-hidden="true" width="16" height="16" viewBox="8.33 8.33 83.34 83.34" fill="currentColor"><path fill-rule="evenodd" d="m63.336 13.543c3.4453 0 6.2227-0.003907 8.4609 0.17969 2.2773 0.18359 4.2773 0.58203 6.1289 1.5234 2.9414 1.5 5.3281 3.8867 6.8281 6.8281 0.94141 1.8516 1.3398 3.8516 1.5234 6.1289 0.18359 2.2383 0.17969 5.0156 0.17969 8.4609v26.672c0 3.4453 0.003907 6.2227-0.17969 8.4609-0.18359 2.2773-0.58203 4.2773-1.5234 6.1289-1.5 2.9414-3.8867 5.3281-6.8281 6.8281-1.8516 0.94141-3.8516 1.3398-6.1289 1.5234-2.2383 0.18359-5.0156 0.17969-8.4609 0.17969h-26.672c-3.4453 0-6.2227 0.003907-8.4609-0.17969-2.2773-0.18359-4.2773-0.58203-6.1289-1.5234-2.9414-1.5-5.3281-3.8867-6.8281-6.8281-0.94141-1.8516-1.3398-3.8516-1.5234-6.1289-0.18359-2.2383-0.17969-5.0156-0.17969-8.4609v-26.672c0-3.4453-0.003907-6.2227 0.17969-8.4609 0.18359-2.2773 0.58203-4.2773 1.5234-6.1289 1.5-2.9414 3.8867-5.3281 6.8281-6.8281 1.8516-0.94141 3.8516-1.3398 6.1289-1.5234 2.2383-0.18359 5.0156-0.17969 8.4609-0.17969zm-19.883 21.184c-1.207 0.085938-2.3164 0.69141-3.0391 1.6602-0.83203 1.1094-0.83203 3.0977-0.83203 7.0742v13.078c0 3.9766 0 5.9648 0.83203 7.0742 0.72266 0.96875 1.832 1.5742 3.0391 1.6602 1.3828 0.10156 3.0547-0.97656 6.3984-3.1289l10.176-6.5391c2.9023-1.8633 4.3555-2.7969 4.8555-3.9805 0.44141-1.0391 0.44141-2.2109 0-3.25-0.5-1.1836-1.9531-2.1172-4.8555-3.9805l-10.176-6.5391c-3.3438-2.1523-5.0156-3.2305-6.3984-3.1289z" /></svg>;
const icons = {
  vault: <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round" aria-hidden="true"><path d="M2 3v10m3-11v11m3-9v9m2-10 3.5 10" stroke-linecap="round"/></svg>,
  roblox: <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round" aria-hidden="true"><path d="m8 1 6 3.5v7L8 15l-6-3.5v-7zM2 4.5 8 8l6-3.5M8 8v7"/></svg>,
  shorts: PromosIcon,
};
export const catalog = plugins.map(plugin => ({
  ...plugin, icon: icons[plugin.id as keyof typeof icons] ?? icons.roblox,
}));
export type Plugin = typeof catalog[number];

export type Mode = "auto"|"git"|"jj";
type State = Record<string, "on"|"off">;
// Older desktop hosts can use the settings they already support until their binary updates.
const legacy: State = {vault:"on",roblox:"on",shorts:"on"};
export const installs = cell<State>(legacy);
export const preferences = cell<Record<string, Record<string, boolean>>>({});
export const options = cell<Record<string, boolean>>({});
export const method = cell<Mode>("auto");
export const pluginHost = cell<{ready:boolean; paused:boolean; sdk?:number; error?:string; feed?:boolean; revision?:number}>({ready:false,paused:false});
export const saving = cell("");
export const problem = cell("");
export function acceptPlugins(result:any) {
  if (!result?.ok) {
    if (!pluginHost.get().ready && result?.error) {
      installs.set({});
      pluginHost.set({ready:false,paused:false,error:result.error});
    }
    return;
  }
  if (result.revision < (pluginHost.get().revision ?? -1)) return;
  if (result.revision===pluginHost.get().revision && pluginHost.get().ready) return;
  installs.set(result.installs);
  options.set(result.options);
  preferences.set(result.preferences ?? {});
  method.set(result.method);
  pluginHost.set({ready:true,sdk:result.sdk,paused:result.paused,feed:result.feed,revision:result.revision});
}
