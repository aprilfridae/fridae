//! Reproducible offline internal benchmarks for Step 2.0 & Wave 2 (excluded from prod builds).

use std::{
    fs,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use crate::{
    chat_index::{Index, Query},
    memory::{MemoryKind, MemoryStore, search as mem_search},
    paths, server,
    task_queue::{QueueStore, bench_wait_poll_with_lease, notify_queue_changed},
};

fn tmp_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("fridae_bench_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn emit(name: &str, ops: usize, elapsed: Duration) {
    let total_ms = elapsed.as_secs_f64() * 1000.0;
    let us_per_op = (elapsed.as_secs_f64() * 1_000_000.0) / ops.max(1) as f64;
    println!("BENCH_JSON:{{\"name\":\"{name}\",\"ops\":{ops},\"total_ms\":{total_ms:.3},\"us_per_op\":{us_per_op:.3}}}");
}

#[test]
#[ignore]
fn bench_1_memory_search() {
    let root = tmp_dir("mem");
    let mem_dir = root.join("mem");
    let kit_dir = root.join("kit");
    let store = MemoryStore::open(&mem_dir);

    let topics = [
        ("RemoteEvent validation", "Validate client arguments on the server before updating player inventory, coins, or DataStore state with strict rate limiting."),
        ("Heartbeat pooling", "Throttle Heartbeat updates using accumulators and object pools so physics parts avoid per-frame allocations in Roblox Studio."),
        ("DataStore session locking", "Use UpdateAsync with session lock keys, retry backoff, andBindToClose flushing so concurrent server hops never overwrite inventory."),
        ("UI tween batching", "Reuse TweenService instances and CanvasGroup fading sparingly so HUD animations stay under frame budget on mobile devices."),
        ("Spatial query optimization", "Replace legacy Region3 loops with GetPartBoundsInBox and OverlapParams filtering only active hitbox collision groups."),
        ("Replication bandwidth", "Pack projectile transforms into quantized buffers or UnreliableRemoteEvent packets instead of firing per-bullet tables."),
        ("Pathfinding agent stalls", "Recompute ComputeAsync paths only when target Displacement exceeds four studs and handle Blocked connections cleanly."),
        ("Memory leak prevention", "Disconnect RBXScriptConnection handles on PlayerRemoving and clear Weak tables inside combat state machines."),
    ];
    let projects = ["/work/obby", "/work/tycoon", "/work/Arena", "/work/rpg", "/work/sim"];

    for i in 0..200 {
        let (t, body) = topics[i % topics.len()];
        let title = format!("{t} pattern #{i}");
        let content = format!(
            "# {title}\n\n{body}\n\nImplementation note {i}: cache lookups in ReplicatedStorage modules, verify server authority, and profile microprofiler scopes under load section_{}.\n\n- Check edge case {}\n- Benchmark budget {}ms",
            i % 13, i % 7, (i % 5) + 1
        );
        let proj = Some(projects[i % projects.len()]);
        store.upsert(&format!("note/b_{i}"), MemoryKind::Note, &title, &content, proj, vec!["roblox".into(), format!("topic{}", i % 8)], "bench").unwrap();
    }

    let folders = ["Lighting", "Net", "UI", "Data", "Combat", "Physics"];
    for j in 0..180 {
        let sub = kit_dir.join("vault/Roblox").join(folders[j % folders.len()]);
        fs::create_dir_all(&sub).unwrap();
        let (t, body) = topics[(j + 3) % topics.len()];
        let guide = format!(
            "# Guide {j}: {t}\n\n{body}\n\nBest practices for subsystem {}: always debounce client requests, sanitize numeric bounds, measure latency p95, and isolate shared libraries in ServerScriptService.\n",
            folders[j % folders.len()]
        );
        fs::write(sub.join(format!("Guide_{j:03}.md")), guide).unwrap();
    }

    // Warm once so cold vs warm cache behavior is clean and consistent.
    let _ = mem_search::search(&store, Some(&kit_dir), "RemoteEvent validation", Some("/work/obby"), true, 10);

    let queries = [
        "RemoteEvent validation rate limiting",
        "DataStore UpdateAsync session lock",
        "Heartbeat object pools allocations",
        "GetPartBoundsInBox OverlapParams hitbox",
        "UnreliableRemoteEvent quantized buffer",
        "ComputeAsync pathfinding blocked",
        "PlayerRemoving disconnect leak",
        "TweenService CanvasGroup HUD mobile",
        "ReplicatedStorage server authority microprofiler",
        "subsystem debounce sanitize numeric",
    ];
    let ops = 100;
    let start = Instant::now();
    let mut acc = 0usize;
    for i in 0..ops {
        let q = queries[i % queries.len()];
        let proj = if i % 3 == 0 { Some(projects[i % projects.len()]) } else { None };
        let with_guides = i % 2 == 0;
        let hits = mem_search::search(&store, Some(&kit_dir), q, proj, with_guides, 10);
        acc += hits.len();
    }
    let elapsed = start.elapsed();
    assert!(acc > 0);
    emit("memory_search", ops, elapsed);
    let _ = fs::remove_dir_all(&root);
}

#[test]
#[ignore]
fn bench_2_chat_index_search() {
    let root = tmp_dir("chatidx");
    let chats_dir = root.join("chats");
    let cache_dir = root.join("chat-index");
    fs::create_dir_all(&chats_dir).unwrap();
    fs::create_dir_all(&cache_dir).unwrap();

    let snippets = [
        ("Refactor inventory DataStore retries", "Let's inspect ServerScriptService/Inventory.lua for UpdateAsync retry jitter and session locking."),
        ("Optimize Heartbeat combat loop", "We profiled RunService.Heartbeat and found BoxcastOverlap allocations spiking frame time above 16ms."),
        ("Fix RemoteEvent validation schema", "Added finite number guards, string length clamps, and per-player token bucket rate limits."),
        ("Audit UI tween memory usage", "Replaced temporary TweenInfo allocations with prebuilt tween tables and explicit cleanup on unmount."),
        ("Profile UnreliableRemoteEvent packets", "Reduced snapshot bandwidth by delta-encoding CFrame orientation into quantized 16-bit integers."),
    ];

    for i in 0..250 {
        let (title, body) = snippets[i % snippets.len()];
        let mut events = Vec::new();
        for turn in 0..10 {
            let ts = 1_700_000_000.0 + (i * 60 + turn * 5) as f64;
            events.push(json!({"kind": "user", "t": ts, "text": format!("Turn {turn} question about {title} module_{} edge cases and benchmarks.", i % 17)}));
            events.push(json!({"kind": "text", "t": ts + 1.0, "text": format!("{body} Step {turn}: verify latency regression, inspect cache hit ratio, and keep backward compatibility across API routes #{i}.") }));
            events.push(json!({"kind": "tool", "t": ts + 2.0, "label": "read_file", "detail": format!("src/module_{}.lua", i % 25)}));
        }
        let doc = json!({
            "name": format!("{title} #{i}"),
            "project": format!("/work/game_{}", i % 5),
            "updated": 1_700_000_000.0 + i as f64,
            "events": events,
        });
        fs::write(chats_dir.join(format!("c1700000{i:05}.json")), serde_json::to_vec(&doc).unwrap()).unwrap();
    }

    let mut ix = Index::new(chats_dir, cache_dir);
    ix.refresh(); // Warm build

    let queries = [
        "UpdateAsync session locking",
        "Heartbeat BoxcastOverlap frame time",
        "RemoteEvent token bucket",
        "TweenInfo allocations cleanup",
        "UnreliableRemoteEvent quantized integers",
        "module_7 benchmark edge",
        "ServerScriptService Inventory",
        "compatibility API routes",
    ];
    let ops = 120;
    let start = Instant::now();
    let mut acc = 0usize;
    for i in 0..ops {
        ix.refresh();
        let q = Query::new(queries[i % queries.len()]);
        let (hits, truncated) = ix.find(&q);
        acc += hits.len() + usize::from(truncated);
    }
    let elapsed = start.elapsed();
    assert!(acc > 0);
    emit("chat_index_search", ops, elapsed);
    let _ = fs::remove_dir_all(&root);
}

struct ConfigGuard {
    path: PathBuf,
    prev: Option<Vec<u8>>,
}

impl Drop for ConfigGuard {
    fn drop(&mut self) {
        match &self.prev {
            Some(bytes) => { let _ = fs::write(&self.path, bytes); }
            None => { let _ = fs::remove_file(&self.path); }
        }
    }
}

#[test]
#[ignore]
fn bench_3_http_status_and_config() {
    let cfg_path = paths::config_file();
    if let Some(parent) = cfg_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let prev = fs::read(&cfg_path).ok();
    let _guard = ConfigGuard { path: cfg_path.clone(), prev };

    let projects: Vec<String> = (0..25).map(|i| format!("/work/roblox/project_{i:02}")).collect();
    let mut experts = serde_json::Map::new();
    for i in 0..16 {
        experts.insert(format!("expert_{i}"), json!({"ai": "claude", "model": "opus", "effort": "high"}));
    }
    let realistic_cfg = json!({
        "ai": "claude",
        "use_env_keys": false,
        "gemini_use_api": false,
        "gemini_images": true,
        "strong_lead": true,
        "compact_idle": true,
        "compact_after": 120,
        "swarm_ceiling": 4,
        "allowed_commands": ["cargo", "python3", "git", "npm", "esbuild", "rustc"],
        "projects": projects,
        "expert_ai": experts,
        "autonomous_agents": true,
        "background_mode": false,
        "learning": true,
        "learning_save": true,
        "rag_mode": "auto",
    });
    fs::write(&cfg_path, serde_json::to_vec_pretty(&realistic_cfg).unwrap()).unwrap();

    // Warm one-time background probes so repeatable status snapshots stay offline & deterministic.
    let _ = server::status();
    let _ = paths::load_config();

    let cfg_calls = 2000usize;
    let status_calls = 200usize;
    let ops = cfg_calls + status_calls;
    let start = Instant::now();
    let mut acc = 0usize;
    for _ in 0..cfg_calls {
        acc += paths::load_config().len() + 1;
    }
    for _ in 0..status_calls {
        let s = server::status();
        acc += usize::from(s["version"].is_string());
    }
    let elapsed = start.elapsed();
    assert!(acc > 0);
    emit("http_status_and_config", ops, elapsed);
}

#[test]
#[ignore]
fn bench_4_store_crud_throughput() {
    let root = tmp_dir("storecrud");
    let path = root.join("task-queue.json");
    let mut seed_ids = Vec::new();
    {
        let mut st = QueueStore::open(path.clone());
        for i in 0..150 {
            let item = st
                .enqueue(
                    &json!({
                        "title": format!("Benchmark job #{i}: verify module_{}", i % 12),
                        "prompt": format!("Inspect src/part_{}.rs, check edge cases, run offline tests, and summarize diffs cleanly #{i}.", i % 15),
                        "priority": match i % 4 { 0 => "low", 1 => "normal", 2 => "high", _ => "urgent" },
                        "project": format!("/work/proj_{}", i % 4),
                    }),
                    1_700_000_000 + i as i64,
                )
                .unwrap();
            seed_ids.push(item.id);
        }
        st.save().unwrap();
    }

    let ops = 250usize;
    let start = Instant::now();
    let mut acc = 0usize;
    for i in 0..ops {
        if i % 5 != 0 {
            let st = QueueStore::open(path.clone());
            let target = &seed_ids[i % seed_ids.len()];
            acc += usize::from(st.get(target).is_some());
            acc += st.list_json(None, None, None)["counts"]["total"].as_u64().unwrap_or(0) as usize;
        } else {
            let mut st = QueueStore::open(path.clone());
            let target = &seed_ids[(i / 5) % seed_ids.len()];
            let _ = st.update(&json!({"id": target, "title": format!("Updated job #{i}")}), 1_700_001_000 + i as i64);
            st.save().unwrap();
            acc += 1;
        }
    }
    let elapsed = start.elapsed();
    assert!(acc > 0);
    emit("store_crud_throughput", ops, elapsed);
    let _ = fs::remove_dir_all(&root);
}

#[test]
#[ignore]
fn bench_5_wake_latency_and_idle() {
    let ops = 8usize;
    let mut sum_dur = Duration::ZERO;
    for _ in 0..ops {
        let ready = Arc::new(AtomicBool::new(false));
        let ready_bg = ready.clone();
        let bg = thread::spawn(move || {
            thread::sleep(Duration::from_millis(2));
            ready_bg.store(true, Ordering::Release);
            notify_queue_changed();
        });
        let t0 = Instant::now();
        let got = bench_wait_poll_with_lease(
            || false,
            || ready.load(Ordering::Acquire).then_some(1u32),
        );
        sum_dur += t0.elapsed();
        assert_eq!(got, Some(1));
        let _ = bg.join();
    }
    emit("wake_latency_and_idle", ops, sum_dur);
}
