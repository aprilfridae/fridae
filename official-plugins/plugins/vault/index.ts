import { action, definePlugin, group, navigate, panel, toggle } from "../../sdk";
import manifest from "./plugin.json";

export default definePlugin(manifest, {
  short: "Give your agents a shared library of reviewed guides and skills.",
  access: "Adds and updates managed guides and skills. Your notes and custom skills stay separate.",
  risk: "Your personal notes, rules and custom skills will stay in place.",
  before: {title:"Optional reference library", desc:"Only managed guides and skills are added. Your own notes stay private."},
  settings: ({ready}) => [
    ...ready ? [group("Shared library",
      toggle("guides", "Reference guides", "Let agents search the curated guides alongside your own notes."),
      toggle("skills", "Shared skills", "Make reviewed skills available to every agent.")
    )] : [],
    panel("library"),
    group("Your data",
      action("Personal notes and rules", "Open Memory", navigate("memory","st-memories"),
        "Your notes stay separate from Fridae Vault. Updating or removing this plugin leaves them in place."),
      action("Your own skills", "Open Skills", navigate("skills","set-your-skills"),
        "Manage the skills you create or import.")
    ),
  ],
});
