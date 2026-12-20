import { action, command, definePlugin, fold, group, panel } from "../../sdk";
import manifest from "./plugin.json";

export default definePlugin(manifest, {
  short: "Edit, narrate and schedule short videos. Track views in Stats.",
  access: "Adds Shorts projects, the video library, guides, voices, publishing and social stats.",
  risk: "Local posting will pause. Posts already sent to a platform may still go live. Videos and accounts stay on this computer.",
  before: {title:"Video and publishing tools", desc:"Connect a publishing account when you are ready. Nothing posts automatically."},
  settings: ({paused}) => [
    ...paused ? [group("Posting paused",
      action("Resume local posting?", "Resume posting", command("resume"),
        "Review the schedule first. Overdue posts can publish immediately when you resume.", "resume-posting")
    )] : [],
    panel("panel"), panel("accounts"),
    group("Production", fold("Renderer and voice", panel("renderer"))),
  ],
});
