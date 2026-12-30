//! Fridae: a chat window that runs an AI agent with the rbxkit and
//! Roblox Studio tools attached.
//!
//! The window is a local web page (ui/index.html) shown in a native WebView2
//! window. It talks to this process over 127.0.0.1 with a per-run secret
//! token. The tools themselves (Blender, textures, the MCP server) are the
//! Python programs beside this one: `fridae-cli.exe --mcp` and `--rbx`.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
// the slim build for servers (no `window` feature) leaves out what only the window uses
#![cfg_attr(any(test, not(feature = "window")), allow(dead_code, unused_imports, unused_variables))]

mod acp;
mod ai_install;
mod agents;
mod agy_fast;
mod alerts;
mod app_mcp;
mod antigravity;
mod agy_helpers;
mod attach;
mod board;
mod caps;
mod carry;
mod catalog;
mod categories;
mod chat_db;
mod chat_import;
mod chat_index;
mod chat_relay;
mod chat_title;
mod chat_tree;
mod civil;
mod cleanup;
mod claude_helpers;
mod claude_live;
mod codemap;
mod codex;
mod codex_live;
mod cron_parse;
mod cursor;
mod db;
mod expert_ai;
mod github;
mod issues;
mod worktree_cleanup;
mod handoff;
mod headless;
mod helper_mirror;
mod fridae_lock;
mod jobs;
mod librarian;
mod knowledge_graph;
mod learning;
mod limits;
mod live;
mod media;
mod bots;
mod manager;
mod memory;
mod memory_files;
mod multi_send;
mod notes;
mod accounts;
mod compact;
mod ed25519_verify;
mod night_undo;
mod opencode;
mod orchestrator;
mod signin;
mod skills;
mod skill_usage;
mod paths;
mod pricing;
mod prelude;
mod plugin;
mod extensions;
#[path = "../../official-plugins/registry.rs"]
mod plugin_registry;
mod jj;
mod procs;
mod project_copy;
mod project_delete;
mod project_scripts;
mod projects;
mod promo;
mod promo_tab;
mod pulls;
mod shorts_guides;
mod shorts_publish;
mod shorts_login;
mod rag;
mod stt;
mod tool_child;
mod trash;
mod tts;
mod remote_client;
mod remote_common;
mod remote_host;
#[cfg(all(test, any(windows, unix)))]
mod remote_e2e_tests;
mod routines;
mod search;
mod server;
mod server_agents;
mod server_hooks;
mod shared_env;
mod skill_marketplace;
#[cfg(feature = "window")]
mod splash;
mod steer;
mod store_util;
mod task_queue;
mod textures;
mod turns;
mod ui_sync;
mod update;
mod user_theme;
mod usage;
mod vault_sync;
#[cfg(test)]
mod bench_internal;
mod webhook_routines;
mod web_ui;
// Fridae-Setup.exe's entry in Settings → Apps (only Windows has one)
#[cfg_attr(not(windows), allow(dead_code))]
mod win_setup;
#[cfg(feature = "window")]
mod tray;
#[cfg(feature = "window")]
mod window;

use crate::prelude::*;

use paths::{APP, PATHS, VERSION};

/// Developer aid: send one message with no window, write the events to a file, and quit.
fn self_test(message: &str) {
    let var = |k: &str| env::var(k).ok().nonempty();
    let who = var("RBXKIT_OPEN").and_then(|id| agents::open_chat(&id)).or_else(|| agents::agents().first().cloned());
    let Some(who) = who else { return };
    if let Some(p) = var("RBXKIT_PROJECT") {
        who.set_project(&p);
    }
    let mut atts = Vec::new();
    if let Some(path) = var("RBXKIT_ATTACH") {
        use base64::Engine;
        let data = base64::engine::general_purpose::STANDARD.encode(fs::read(&path).unwrap_or_default());
        if let Some(got) = attach::save_attachment(&data, Some(&path)) {
            atts.push(got.text("name").to_string());
        }
    }
    let ask = agents::Ask { selftest: var("RBXKIT_SELFTEST_MODE").is_some(), model: var("RBXKIT_MODEL"), attachments: atts, kickoff: var("RBXKIT_KICKOFF"), ..Default::default() };
    who.send(message, &ask);
    sleep(secs(2));
    while who.busy() {
        sleep(millis(500));
    }
    sleep(secs(1));
    let out = paths::work("selftest");
    let _ = fs::create_dir_all(&out);
    let _ = fs::write(out.join("events.json"), serde_json::to_string_pretty(&agents::BUS.after(0, 0.0)).unwrap_or_default());
    agents::shut_down();
}

/// Apps opened from Finder, the Dock or a Linux desktop launcher get a bare PATH; hydrate `PATH`, `__MISE_DIFF`, and
/// `JAVA_HOME` from the user's real login shell (merged with `paths::gui_path` as safety net) before any threads spawn.
#[cfg(unix)]
fn widen_path() {
    let mut dirs: Vec<PathBuf> = Vec::new();
    for (k, v) in paths::capture_login_env() {
        if k == "PATH" {
            dirs.extend(env::split_paths(&v));
        } else if env::var_os(&k).is_none() {
            // SAFETY: called first thing in main, before any other thread starts
            unsafe { env::set_var(&k, &v) };
        }
    }
    dirs.extend(env::split_paths(&env::var_os("PATH").unwrap_or_default()));
    if let Ok(p) = env::join_paths(paths::gui_path(&paths::home_dir(), cfg!(target_os = "macos"), &dirs)) {
        // SAFETY: called first thing in main, before any other thread starts
        unsafe { env::set_var("PATH", p) };
    }
}

/// What the app does at launch before anything is shown, the window's and a server's alike. A developer's self-test
/// message when one was asked for (the app then runs only that).
fn app_start() -> Option<String> {
    // what a crash of the app left running (an AI's processes, OpenCode's server and its helper) ends now, before
    // any turn can start (see procs)
    procs::reap_orphans();
    paths::start_settings(); // the guarded settings: the copy outside the AIs' folders wins (paths::GUARDED)
    opencode::reap();
    let testing = env::var("RBXKIT_SELFTEST").ok().nonempty();
    if testing.is_none() { memory_files::prepare_installation(); }
    agents::new_agent(None);
    agents::keep_awake();
    agents::keep_lives();
    agents::purge_saved_helpers_on_startup();
    thread::spawn(usage::tidy);
    if testing.is_some() {
        return testing;
    }
    if let Err(err) = chat_db::ChatDb::shared().release_legacy_chats() { eprintln!("Could not migrate saved chats: {err}"); }
    app_mcp::secrets::start_up();
    agents::restore_open();
    worktree_cleanup::start_watcher();
    cleanup::start_watcher();
    pulls::start_watcher();
    manager::start_up();
    bots::start_up();
    trash::start_up();
    project_delete::start_up();
    memory::migrate::ensure_migrated();
    // the knowledge index chosen in Setup (Off / Light / Heavy): its service starts in the background, and is ended
    // on quit (`agents::shut_down` -> `rag::shut_down`)
    rag::start_on_launch();
    None
}

/// The page's server and what runs beside it: the page's address, and its web side when it has one.
fn app_services(web_cfg: Option<web_ui::WebConfig>) -> Result<(String, Option<Arc<web_ui::WebState>>)> {
    let token = if web_cfg.as_ref().is_some_and(|c| c.enabled) {
        rc::random_hex(32)
    } else {
        paths::random_hex(3)
    };
    let (url, web) = server::start_with_web(token, web_cfg)?;
    thread::spawn(remote_host::start); // network access for the user's other computers, when they left it on
    thread::spawn(memory::sync::watch); // silent background CRDT memory sync across paired computers
    thread::spawn(ui_sync::watch); // instant LAN UI sync from paired always-on server
    thread::spawn(chat_relay::watch); // stream desktop chats to server & poll incoming cross-computer chat commands
    user_theme::start_watcher(); // live-reload ~/.config/fridae/{theme.css,custom.css,themes/*.css} (+ SIGUSR2)
    routines::start_watcher(); // scheduled routines & notepad watcher
    vault_sync::start_watcher(); // background auto-updates for installed Fridae Vault
    task_queue::start_dispatcher();
    server_hooks::start_telegram_poller(); // optional inbound Telegram bot commands (active when configured)
    Ok((url, web))
}

fn main() {
    paths::tune_allocator();
    // started by git as its askpass helper for a GitHub push the user pressed (github.rs): answer and end
    if let Some(code) = github::askpass_main() {
        process::exit(code);
    }
    // run by an AI before its next step: what the user wrote to it while it worked (steer.rs). First, so it starts fast
    let args: Vec<String> = env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--board-hook") {
        process::exit(steer::hook_main(&args[i + 1..]));
    }
    // run by an AI as its stdio tool server: Fridae's toolbox over stdio (app_mcp/bridge.rs). Before any startup work
    if args.iter().any(|a| a == "--mcp-bridge") {
        process::exit(app_mcp::bridge::main());
    }
    // installing an update: this copy is the new version, run from the download folder (see splash.rs)
    #[cfg(feature = "window")]
    if let Some(i) = args.iter().position(|a| a == "--apply-update") {
        #[cfg(unix)]
        widen_path();
        return splash::run(&args[i + 1..]);
    }
    // a server's Fridae, with no window (headless.rs): `--pair` asks the running one for a pairing code
    // headless: forget every paired computer; the next pairs with a code (only while Fridae is not running here)
    if args.iter().any(|a| a == "--unpair-all") {
        if headless::Lock::held(&paths::private_dir()) {
            eprintln!("Stop Fridae first (it is running for this user), then run --unpair-all again.");
            process::exit(1);
        }
        let n = remote_host::unpair_all();
        println!("Removed {n} paired computer{}. Pair the next one with the code Fridae prints when it starts.", if n == 1 { "" } else { "s" });
        process::exit(0);
    }
    if args.iter().any(|a| a == "--pair") {
        process::exit(headless::pair_main());
    }
    if web_ui::ENABLED_ON_THIS_BUILD && args.iter().any(|a| a == "--web-url") {
        process::exit(headless::web_url_main());
    }
    if args.iter().any(|a| a == "--enqueue") {
        process::exit(headless::enqueue_main(&args[1..]));
    }
    let _ = fs::create_dir_all(&PATHS.work);
    if args.iter().any(|a| a == "--cleanup-dry-run") {
        process::exit(cleanup::cli_dry_run(&args[1..]));
    }
    if args.iter().any(|a| a == "--version") {
        let _ = fs::write(paths::work("version.txt"), VERSION);
        // (and said, for a terminal: a server's headless copy is run from one; Windows' app has no console to say it in)
        println!("Fridae {VERSION}");
        return;
    }
    #[cfg(unix)]
    widen_path();
    let _ = shared_env::ensure();
    if !cfg!(feature = "window") || args.iter().any(|a| a == "--headless") {
        process::exit(headless::run(VERSION, &args[1..]));
    }
    // one Fridae per user, the window's or a server's (headless.rs): a second would end the first one's agents
    // as a crash's leftovers just below
    let _lock = match headless::Lock::take(&paths::private_dir()) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("{e}");
            process::exit(headless::EXIT_CODE_STATE_DIR_OWNED);
        }
    };
    // an update that finished downloading last time goes in before anything starts: no agent, knowledge index or
    // server is left running behind it
    let mut clear_stage = false;
    if paths::packaged() {
        match update::staged_version() {
            Some(_) if update::should_apply_on_startup() && update::state()["auto"] == true => {
                if update::apply(true) {
                    return;
                }
            }
            Some(_) => clear_stage = true,
            None => {}
        }
    }
    if let Some(message) = app_start() {
        return self_test(&message);
    }
    if paths::packaged() {
        if clear_stage {
            update::clear_stage_later();
        }
        thread::spawn(update::run_forever);
        // an installed copy updates itself behind the installer's back: Settings → Apps names the version that runs
        #[cfg(windows)]
        win_setup::note_version(&PATHS.install, VERSION);
    }
    let (url, _) = app_services(None).expect("could not open a local port");

    #[cfg(feature = "window")]
    window::run(url);
    #[cfg(not(feature = "window"))]
    let _ = url;
}
