/* The way back at the left of a phone's top bar, before the breadcrumb. */
import { stroke } from "../ui/icons";
import { back } from "./nav";

export const BackButton = () => <button type="button" class="icon ph-back" aria-label="Back" onClick={back}>{stroke(18, 18, 1.8, "M11.2 3.6 5.8 9l5.4 5.4")}</button>;
