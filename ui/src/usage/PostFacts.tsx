/* How posts did, as the rows of a list of facts. */
import { engagement, fmtCount, fmtRate, type Tot } from "./socialStats";

export function PostFacts({ tot }: { tot: Tot }) {
  const facts = { Views: fmtCount(tot.views), Likes: fmtCount(tot.likes), Comments: fmtCount(tot.comments), Shares: fmtCount(tot.shares), Engagement: fmtRate(engagement(tot)) };
  return <>{Object.entries(facts).map(([name, value]) => <div key={name}><dt>{name}</dt><dd>{value}</dd></div>)}</>;
}
