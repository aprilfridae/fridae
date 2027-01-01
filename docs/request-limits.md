# Bot usage and request limits

Stats is the one place that shows what was used: **Stats → AI usage**, with its estimated API value. The Jobs panel and the chat’s context ring do not show amounts. Fridae still counts each request’s usage in the background for the limits below. Records start with the first usage reported after this count was added. Existing chat history is never charged retroactively.

- **Reported** means the provider supplied a value. **Estimated** uses Fridae’s existing model prices. The combined number is API-equivalent value in US dollars. Subscription charges and quota windows stay separate.
- **Unpriced** counts usage records without a price and external work the Bot tracks itself. A missing report leaves the amount unknown. It cannot show how much the provider actually billed.
- A new message to the lead starts a request. Its worker jobs keep that request through retries. Lead turns, helpers, critics and scheduled runs can contribute. Shared lead feedback is counted once against the first reporting job’s request. Request totals can exceed the visible job list because the lead also uses tokens and released jobs keep their contribution.
- A paired worker sends cumulative totals with its existing numbered reports. Checking the same report twice adds nothing. Older peers without usage support may have missing totals.

## Limits

Under **Settings → Bots → Request limits**, choose the project Bot. Leave any field blank or zero for no limit. Save an API value, number of worker attempts or elapsed minutes per request. Once a limit is reached, newly dispatched jobs wait. Raising or clearing the limit lets the queue run again. Failed repairs that escalated to the lead need a new instruction.

This is a dispatch limit. Active work continues, and direct user messages remain available. Parallel work may already have started before the next usage report arrives. A paired computer checks the allowance sent at dispatch plus its own usage for local CI retries. It may have older limits and cannot see another computer’s latest charges while offline. Keep provider billing controls in place when an absolute maximum is required.
