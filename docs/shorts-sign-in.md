# Sign in to Shorts

In **Settings → Plugins → Shorts**, select the computer that runs your Shorts jobs. Choose **Add account** next to YouTube, Instagram Reels or TikTok. The provider opens in a browser. Choose the account, grant access and return to Fridae. Open the account name to reconnect or add another profile. Removing an account gives you eight seconds to undo.

Under **ElevenLabs**, choose **Sign in**. Switch on **Music**, **Sound effects** or both. These options permit requests that can spend ElevenLabs credits. Turning them on generates nothing. The connected ElevenCreative workspace must offer the requested audio node. If it doesn't, sign out and use **Voices and API access** with a restricted ElevenLabs API key instead. The existing narration and chat voices still need API access.

You can ask for “an instrumental beat under the narration and a soft click when the answer appears.” Saved audio can be reused. If an interrupted request might have spent credits, check your ElevenLabs history before requesting another take.

## One-time server setup

This is for the person running Fridae. People connecting their accounts do not copy access tokens. No company-wide app credentials ship with Fridae.

1. Choose a public HTTPS origin you control. Proxy **only** the following two GET paths to Fridae on loopback. Preserve the query string, set the upstream Host to its approved local host, disable caching and omit query strings from logs. Keep the Fridae dashboard, files and API private.
   - `/shorts/callback`
   - `/.well-known/fridae-elevenlabs.json`
2. Use the exact redirect URI `https://YOUR-HOST/shorts/callback` in each social provider's developer console. No trailing slash. Configure only the services you need.
3. Save the server configuration in **~/.config/Fridae Studios/shorts-login.json** on the Linux server, under the service user, readable only by that user (mode 0600). If XDG_CONFIG_HOME is set, use that directory instead of ~/.config. Keep this file outside projects, chat, shared agent environments and source control. Replace the example origin and fill in the registered app values locally. Omit unused providers.

```json
{
  "origin": "https://YOUR-HOST",
  "youtube": {"client_id": "", "client_secret": ""},
  "instagram": {"client_id": "", "client_secret": "", "config_id": ""},
  "tiktok": {"client_id": "", "client_secret": ""}
}
```

4. Reopen Settings after saving. Verify the public metadata URL serves the correct client ID and redirect URI. A callback without an active sign-in should be rejected. Complete one browser sign-in at a time and confirm the profile name. Review scheduled posts before enabling publishing.

## Provider requirements

- [Google Cloud](https://developers.google.com/identity/protocols/oauth2/web-server) needs a web application client, the YouTube Data API v3 and the YouTube read-only and upload permissions. Add test users if the consent screen is in testing.
- [Instagram via Meta](https://developers.facebook.com/documentation/instagram-platform/instagram-api-with-unified-login/get-started) requires professional accounts and a Unified Login configuration. Use the Meta app ID and secret, configuration ID, and enable instagram_basic, instagram_content_publish and instagram_manage_insights. Grant access only to the professional profiles you intend to connect.
- [TikTok Login Kit for Web](https://developers.tiktok.com/doc/login-kit-web/) uses the client key in the client_id field. Configure user.info.basic, video.upload, video.publish and video.list. Publishing and public visibility depend on the provider's app review.
- [ElevenCreative](https://elevenlabs.io/docs/eleven-creative/mcp) uses the public metadata URL as its client ID. Set only the origin for this option. The direct [music](https://elevenlabs.io/docs/api-reference/music/compose) and [sound effects](https://elevenlabs.io/docs/api-reference/text-to-sound-effects/convert) APIs can also work through the saved key without a public callback.

## For agents and developers

When audio was requested and spending is authorized, use rbx_promo action music (3–180 seconds) or sound_effect (0.5–30 seconds), with prompt and duration_seconds. Poll action job if a job ID is returned. Put the resulting file paths in the clip recipe or original storyboard, using seconds for start and 0–1 for volume.

```json
{
  "audio": {
    "music": "<returned music path>",
    "effects": [{"path": "<returned sound_effect path>", "start": 1.2, "volume": 0.35}]
  }
}
```

Browser generation requests one take and expresses duration in the prompt. Actual length and downloadable formats depend on the workspace. The direct APIs receive numeric durations. Original explainers accept Fridae-generated audio only, keep silent storyboards and mix the tracks into the narrated preview and export.
