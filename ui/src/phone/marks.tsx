/* What stands at the head of a phone's drop-downs beside its name. */
import { stroke } from "../ui/icons";

const mark = (d: string) => stroke(24, 24, 1.6, d);
export const ChatMark = mark("M5 4h14q2 0 2 2v10q0 2-2 2h-9l-6 4v-4q-2 0-2-2V6q0-2 3-2z");
export const AddMark = mark("M12 5v14M5 12h14");
export const OptionsMark = mark("M3 7h9m5 0h4M3 17h3m5 0h10M14.5 4.8a2.2 2.2 0 1 0 0 4.4 2.2 2.2 0 1 0 0-4.4M8.5 14.8a2.2 2.2 0 1 0 0 4.4 2.2 2.2 0 1 0 0-4.4");
export const ComputerMark = mark("M4 5h16v11H4zM9 20h6M12 16v4");
export const TreeMark = mark("M7 3.8a2.2 2.2 0 1 0 0 4.4 2.2 2.2 0 1 0 0-4.4M7 15.8a2.2 2.2 0 1 0 0 4.4 2.2 2.2 0 1 0 0-4.4M17 5.8a2.2 2.2 0 1 0 0 4.4 2.2 2.2 0 1 0 0-4.4M7 8.2v7.6M17 10.2c0 4-10 1.8-10 5.6");
export const VoiceMark = mark("M4 10v4M8 6.5v11M12 4v16M16 7.5v9M20 10.5v3");
export const StyleMark = mark("M4 20l4-1L20 7l-3-3L5 16zM14.5 6.5l3 3");
