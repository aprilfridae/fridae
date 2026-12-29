/* One of the user's computers, as a small mark: the monitor of the computer menu, and in a list its name beside it. */
import { stroke } from "../ui/icons";

export const MONITOR = stroke(13, 13, 1.3, <><rect x="1.5" y="2" width="10" height="7" rx="1.2" /><path d="M4.5 11.5h4M6.5 9v2.5" /></>, "mc-icon");

export const Computer = ({ name }: { name: string }) => <span class="mg-on" title={"On " + name}>{MONITOR}<span>{name}</span></span>;
