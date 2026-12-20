import { action, command, definePlugin, group, row, toggle } from "../../sdk";
import manifest from "./plugin.json";

export default definePlugin(manifest, {
  short: "Try a saved preference and a backend command.",
  access: "Stores a greeting count on this computer.",
  before: {title:"Getting started", desc:"No account required."},
  risk: "Your greeting count will stay on this computer.",
  settings: () => [
    group("Greetings",
      row("Welcome", "Each greeting updates your local count."),
      toggle("compact", "Short greeting"),
      action("Try it", "Say hello", command("greet"))
    ),
  ],
});
