<div align="center">

<img src="ui/fridae-icon.png" width="96" alt="Fridae" />

# Fridae

**Every AI that codes for you, in one place.**

Claude Code, Gemini, Cursor, Codex and OpenCode in one place: projects, chats, a team of helpers working at
the same time, your notes and skills, and a map of everything you know. You say what you want in plain words,
and it shows you what it did.

A clean-room Rust + Preact fork of [T3 Code](https://github.com/pingdotgg/t3code) (not affiliated with T3 Tools Inc.; see [`THIRD_PARTY.md`](THIRD_PARTY.md)).

[![Latest release](https://img.shields.io/github/v/release/aprilfridae/fridae?style=flat-square&label=release&color=111112)](../../releases/latest)
![Windows](https://img.shields.io/badge/Windows-10%20%7C%2011-111112?style=flat-square)
![macOS](https://img.shields.io/badge/macOS-Apple%20Silicon-111112?style=flat-square)
![Linux](https://img.shields.io/badge/Linux-x86__64-111112?style=flat-square)
![Made with Rust](https://img.shields.io/badge/made%20with-Rust-111112?style=flat-square)

</div>

## Build a plugin

[Plugin SDK and quickstart](official-plugins/README.md) · [TypeScript controls](official-plugins/sdk/index.ts) · [Rust backend](official-plugins/sdk/backend.rs)

Create a working plugin with `python3 official-plugins/plugin.py new field-notes`. The generator gives you a manifest, a Settings page and a native command handler. Vault, Roblox and Shorts use the same SDK.

## Pull request follow-up

Settings → Workspaces → Finished work controls whether a chat opens a pull request.
Open its branch menu to see the current status or update the request. The chat does
not poll GitHub or send itself repair instructions. The shared project watcher
refreshes status and handles queued merges. A project Bot can assign follow-up
work to the original chat. Manual PR actions remain available.
