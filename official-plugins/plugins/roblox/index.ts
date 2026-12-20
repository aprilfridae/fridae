import { definePlugin, group, panel, toggle } from "../../sdk";
import manifest from "./plugin.json";

export default definePlugin(manifest, {
  short: "Build and playtest in Studio, with Blender for models and assets.",
  access: "Adds Roblox projects and agent tools for Studio, Blender, asset creation and playtests.",
  risk: "Existing projects and Studio files will stay on disk.",
  before: {title:"Roblox Studio and Blender", desc:"Use the Studio bridge on a Mac or Windows PC. Blender adds 3D asset tools."},
  settings: ({ready}) => [
    panel("studio"),
    ...ready ? [group("Project tools",
      toggle("studioPlay", "Playtest captures", "Ask agents to include screenshots with Studio playtest results."),
      toggle("studioLogs", "Studio output", "Show new errors from the active place in project chats.")
    )] : [],
  ],
});
