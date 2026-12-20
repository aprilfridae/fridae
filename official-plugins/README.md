# Fridae Plugin SDK · API 1

Build a plugin in three files. Fridae supplies the marketplace, Settings layout, command routing, lifecycle events and storage. The official [Vault](plugins/vault), [Roblox](plugins/roblox) and [Shorts](plugins/shorts) plugins are working examples.

## Run your first plugin

Use a development checkout of [Fridae](https://github.com/aprilfridae/fridae). In the app repository this directory is `official-plugins/`. In the standalone plugin repository it is the root. Work on a development profile so the experimental catalog stays separate from your regular installation.

Run these commands from the **app root** with Python 3.10+, Rust and esbuild 0.28.1 on PATH. The [build guide](https://github.com/aprilfridae/fridae/blob/main/DEVELOPING.md) covers platform dependencies.

```sh
python3 official-plugins/plugin.py new field-notes
python3 official-plugins/plugin.py build
python3 official-plugins/plugin.py check
python3 ui/build.py
cargo run --manifest-path app-rs/Cargo.toml
```

Open **Settings → Plugins → Marketplace → Field Notes → Install**. Choose **Say hello**, turn on **Short greeting**, then choose **Say hello** again. You should see “Hi #2”. Relaunch to check that the next greeting is #3.

If you started in the standalone repository, run `python3 plugin.py new field-notes` there. Copy only your new folder into the app's `official-plugins/plugins/` and continue from the build step. Restart the native app after changing Rust or the catalog.

## What to edit

| File | Purpose |
| --- | --- |
| [plugin.json](starter/plugin.json) | Stable lowercase ID matching the folder, display name, positive integer version, host API, capabilities, settings and jobs. See the [schema](plugin.schema.json). |
| [index.ts](starter/index.ts) | Describe marketplace copy and the Settings page with [SDK components](sdk/index.ts). |
| [backend.rs](starter/backend.rs) | Implement commands and lifecycle events using the [Rust SDK](sdk/backend.rs). |

To update a published plugin, keep the ID stable and increase its version. The build command regenerates `catalog.json`, `registry.ts` and `registry.rs`. The check command validates manifests and rejects stale outputs without running plugin code.

## Connect a button to Rust

In the TypeScript entry point, the starter uses this control inside a group.

```ts
action("Try it", "Say hello", command("greet"))
```

The host supplies the current plugin ID. A matching arm in the Rust handler gets the plugin's storage context.

```rust
Event::Command { name: "greet", .. } => {
    let count = ctx.get("count").as_u64().unwrap_or(0).saturating_add(1);
    ctx.put("count", json!(count))?;
    Ok(json!(format!("Hello #{count}")))
}
```

A returned string appears under the button. Pass a second JSON argument to `command` to send input and validate it in the handler. Return `Err("...".into())` to show a failure and discard changes. Replies go to the caller. The status event contains shared preferences, never a plugin's stored data.

## Component reference

| Call | Effect |
| --- | --- |
| `group(title, ...controls)` | A titled group in Settings |
| `row(title, description?)` | Informational text |
| `toggle(key, title, description?)` | A switch for a declared setting. Handle the `configure` command with `ctx.configure(input)`. |
| `action(title, label, intent, description?, id?)` | A button for a command or navigation |
| `navigate("memory" / "skills", target?)` | Open an existing Settings page, optionally at a row |
| `panel(name)` | Embed a host component with its required capability. See the table below. |
| `fold(title, panel(...))` | Place a host panel inside a collapsible row |

| Panel | Capability | Example |
| --- | --- | --- |
| library | vault-sync | Managed Vault library |
| studio | studio | Studio and Blender |
| panel | library | Shorts library preferences |
| accounts | publish | Publishing connections |
| renderer | render | Renderer and voice |

The host renders these with Fridae's existing Preact controls. Use the `ready` and `paused` state supplied to `settings` for conditional layout. The SDK checks switch keys and panel capabilities. New integrations with native services still require a reviewed host adapter.

## Backend contract

- The host sends `Installed`, `Enabled`, `Disabled`, `Removed` and `Command { name, input }`. Disabled and removed plugins cannot receive commands. Removing a plugin retains its data for reinstallation.
- Use `ctx.id()`, `ctx.has(capability)`, `ctx.preference(key)`, `ctx.get(key)` and `ctx.put(key, value)`. Command input and stored plugin data each have a 64 KiB limit. Storage keys accept letters, digits, underscores and hyphens up to 64 bytes. Missing keys read as JSON null.
- Handlers run under the registry lock. Keep them short, avoid re-entering the registry and leave network calls and long work to the host. The host persists a successful change atomically. Use the host credential manager for secrets.
- Jobs name existing host workers. The host checks the active plugin's job declarations before running them. Declaring a name alone cannot launch code. Shorts pauses publishing on removal or disable. Restoring it requires explicit resume.

## Test and distribute

Run `python3 official-plugins/plugin.py check`, `tsc -p ui`, `node ui/tests/run.mjs` and `cargo test --manifest-path app-rs/Cargo.toml --no-default-features`. Check installation, disabled behavior, restart and reinstall on a disposable profile.

API 1 compiles reviewed TypeScript and Rust into the app. **Native plugins run with the app's privileges.** Review their source before building. The marketplace activates bundled implementations and never runs downloaded code. Introducing a new plugin or changing executable behavior requires rebuilding the app. A compatible update catalog must match the bundled catalog or carry a trusted signature. Private repository checks require GitHub access. Bundled installs work offline.
