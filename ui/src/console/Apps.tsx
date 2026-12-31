/* The server's page, Integrations: the apps, GitHub and the tools chats here can use (Settings' own parts). */
import { IntegrationsTab } from "../agents/IntegrationsTab";
import { Tools } from "../settings/Tools";
import { Group } from "../ui/Group";

export const Apps = () => <>
  <Tools bots={false} />
  <Group id="set-connections" title="Apps" bare><IntegrationsTab machine="" /></Group>
</>;
