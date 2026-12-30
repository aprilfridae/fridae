//! Built-in offline model pricing table and cost-mode calculation for `work/usage.jsonl`.
//!
//! Cost modes (`Auto`, `Calculate`, `Display`), vendor cache rules, model-ID normalization, and
//! offline API list prices are adapted from ccusage (https://github.com/ccusage/ccusage, MIT;
//! https://ccusage.com/guide/cost-modes — see `THIRD_PARTY.md` and `licenses/ccusage-LICENSE.txt`).
//! Updated with each Fridae release; never fetches prices online.

use crate::usage::Turn;

/// How a turn's USD API value is obtained (after ccusage's cost modes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CostMode {
    /// Keep the AI's own reported cost when present (any reported value for Claude, including 0;
    /// positive reported cost for OpenCode and other AIs); otherwise estimate from tokens + model.
    Auto,
    /// Ignore reported cost and estimate purely from tokens + model.
    Calculate,
    /// Use reported cost only; never estimate from tokens.
    Display,
}

/// Optional long-context pricing tier (USD per 1M tokens).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LongContext {
    pub threshold: u64,
    /// True when exceeding `threshold` bills the whole request at the tier rates (Claude, Gemini, Grok);
    /// false when only tokens above `threshold` use the tier rates (marginal billing).
    pub whole_request: bool,
    pub input: f64,
    pub output: f64,
    pub cache_write: f64,
    pub cache_read: f64,
}

/// Per-1M-token USD API rates for one model.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelRates {
    pub input: f64,
    pub output: f64,
    pub cache_write: f64,
    pub cache_read: f64,
    pub long_context: Option<LongContext>,
}

const fn flat(input: f64, output: f64, cache_write: f64, cache_read: f64) -> ModelRates {
    ModelRates { input, output, cache_write, cache_read, long_context: None }
}

const fn tiered(
    input: f64,
    output: f64,
    cache_write: f64,
    cache_read: f64,
    threshold: u64,
    whole_request: bool,
    hi_in: f64,
    hi_out: f64,
    hi_cw: f64,
    hi_cr: f64,
) -> ModelRates {
    ModelRates {
        input,
        output,
        cache_write,
        cache_read,
        long_context: Some(LongContext {
            threshold,
            whole_request,
            input: hi_in,
            output: hi_out,
            cache_write: hi_cw,
            cache_read: hi_cr,
        }),
    }
}

struct PriceEntry {
    /// Canonical lowercase key with `.` normalized to `-` and no provider prefix.
    id: &'static str,
    rates: ModelRates,
}

const fn entry(id: &'static str, rates: ModelRates) -> PriceEntry {
    PriceEntry { id, rates }
}

/// Built-in offline API list prices (USD per 1M tokens), adapted from ccusage's MIT-licensed
/// pricing snapshot (models.dev + curated built-in entries). Canonical keys are lowercase with
/// dots replaced by dashes (`4.6` -> `4-6`).
const PRICES: &[PriceEntry] = &[
    // --- Anthropic (Claude) ---
    entry("claude-opus-5-6", flat(4.0, 20.0, 5.0, 0.2)),
    entry("claude-opus-5-5", flat(4.0, 20.0, 5.0, 0.2)),
    entry("claude-opus-5-5-fast", flat(8.0, 40.0, 10.0, 0.4)),
    entry("claude-opus-5", flat(5.0, 25.0, 6.25, 0.5)),
    entry("claude-opus-5-fast", flat(10.0, 50.0, 12.5, 1.0)),
    entry("claude-sonnet-5-6", flat(2.0, 10.0, 2.5, 0.1)),
    entry("claude-sonnet-5-5", flat(2.0, 10.0, 2.5, 0.1)),
    entry("claude-sonnet-5", flat(2.0, 10.0, 2.5, 0.2)),
    entry("claude-haiku-5-5", tiered(0.1, 0.5, 0.125, 0.01, 100_000, true, 0.5, 2.5, 0.625, 0.05)),
    entry("claude-fable-5-2", flat(8.0, 40.0, 10.0, 0.2)),
    entry("claude-fable-5-2-fast", flat(16.0, 80.0, 20.0, 0.4)),
    entry("claude-fable-5-1", flat(10.0, 50.0, 12.5, 0.25)),
    entry("claude-fable-5", flat(10.0, 50.0, 12.5, 1.0)),
    entry("claude-opus-4-8", flat(5.0, 25.0, 6.25, 0.5)),
    entry("claude-opus-4-7", flat(5.0, 25.0, 6.25, 0.5)),
    entry("claude-opus-4-6", flat(5.0, 25.0, 6.25, 0.5)),
    entry("claude-opus-4-5", flat(5.0, 25.0, 6.25, 0.5)),
    entry("claude-opus-4-1", flat(15.0, 75.0, 18.75, 1.5)),
    entry("claude-opus-4", flat(15.0, 75.0, 18.75, 1.5)),
    entry("claude-sonnet-4-6", flat(3.0, 15.0, 3.75, 0.3)),
    entry("claude-sonnet-4-5", tiered(3.0, 15.0, 3.75, 0.3, 200_000, true, 6.0, 22.5, 7.5, 0.6)),
    entry("claude-sonnet-4", flat(3.0, 15.0, 3.75, 0.3)),
    entry("claude-haiku-4-5", flat(1.0, 5.0, 1.25, 0.1)),
    entry("claude-3-7-sonnet", flat(3.0, 15.0, 3.75, 0.3)),
    entry("claude-sonnet-3-7", flat(3.0, 15.0, 3.75, 0.3)),
    entry("claude-3-5-sonnet", flat(3.0, 15.0, 3.75, 0.3)),
    entry("claude-sonnet-3-5", flat(3.0, 15.0, 3.75, 0.3)),
    entry("claude-3-5-haiku", flat(0.8, 4.0, 1.0, 0.08)),
    entry("claude-haiku-3-5", flat(0.8, 4.0, 1.0, 0.08)),
    entry("claude-3-opus", flat(15.0, 75.0, 18.75, 1.5)),
    entry("claude-3-sonnet", flat(3.0, 15.0, 3.75, 0.3)),
    entry("claude-3-haiku", flat(0.25, 1.25, 0.3, 0.03)),
    entry("claude-haiku-3", flat(0.25, 1.25, 0.3, 0.03)),

    // --- OpenAI (Codex / ChatGPT) ---
    entry("gpt-6-3-astra", tiered(8.0, 40.0, 10.0, 0.4, 272_000, false, 16.0, 60.0, 20.0, 0.8)),
    entry("gpt-6-3-astra-fast", tiered(16.0, 80.0, 20.0, 0.8, 272_000, false, 32.0, 120.0, 40.0, 1.6)),
    entry("gpt-6-2-astra", tiered(8.0, 40.0, 10.0, 0.4, 272_000, false, 16.0, 60.0, 20.0, 0.8)),
    entry("gpt-6-2-astra-fast", tiered(16.0, 80.0, 20.0, 0.8, 272_000, false, 32.0, 120.0, 40.0, 1.6)),
    entry("gpt-6-2-astra-pro", tiered(8.0, 40.0, 10.0, 0.4, 272_000, false, 16.0, 60.0, 20.0, 0.8)),
    entry("gpt-6-2-sol", tiered(2.0, 10.0, 2.5, 0.1, 272_000, false, 4.0, 15.0, 5.0, 0.2)),
    entry("gpt-6-2-sol-fast", tiered(4.0, 20.0, 5.0, 0.2, 272_000, false, 8.0, 30.0, 10.0, 0.4)),
    entry("gpt-6-2-sol-pro", tiered(2.0, 10.0, 2.5, 0.1, 272_000, false, 4.0, 15.0, 5.0, 0.2)),
    entry("gpt-6-1-sol", tiered(2.0, 10.0, 2.5, 0.1, 272_000, false, 4.0, 15.0, 5.0, 0.2)),
    entry("gpt-6-1-sol-fast", tiered(4.0, 20.0, 5.0, 0.2, 272_000, false, 8.0, 30.0, 10.0, 0.4)),
    entry("gpt-6-1-sol-pro", tiered(2.0, 10.0, 2.5, 0.1, 272_000, false, 4.0, 15.0, 5.0, 0.2)),
    entry("gpt-6-1-terra", tiered(1.0, 5.0, 1.25, 0.05, 272_000, false, 2.0, 7.5, 2.5, 0.1)),
    entry("gpt-6-1-terra-fast", tiered(2.0, 10.0, 2.5, 0.1, 272_000, false, 4.0, 15.0, 5.0, 0.2)),
    entry("gpt-6-1-terra-pro", tiered(1.0, 5.0, 1.25, 0.05, 272_000, false, 2.0, 7.5, 2.5, 0.1)),
    entry("gpt-6-astra", tiered(10.0, 50.0, 12.5, 1.0, 272_000, false, 20.0, 75.0, 25.0, 2.0)),
    entry("gpt-6-astra-fast", tiered(20.0, 100.0, 25.0, 2.0, 272_000, false, 40.0, 150.0, 50.0, 4.0)),
    entry("gpt-6-astra-pro", tiered(10.0, 50.0, 12.5, 1.0, 272_000, false, 20.0, 75.0, 25.0, 2.0)),
    entry("gpt-6-sol", tiered(2.0, 10.0, 2.5, 0.2, 272_000, false, 4.0, 15.0, 5.0, 0.4)),
    entry("gpt-6-sol-fast", tiered(4.0, 20.0, 5.0, 0.4, 272_000, false, 8.0, 30.0, 10.0, 0.8)),
    entry("gpt-6-sol-pro", tiered(2.0, 10.0, 2.5, 0.2, 272_000, false, 4.0, 15.0, 5.0, 0.4)),
    entry("gpt-6-luna", tiered(0.1, 0.5, 0.125, 0.01, 272_000, false, 0.2, 0.75, 0.25, 0.02)),
    entry("gpt-6-luna-fast", tiered(0.2, 1.0, 0.25, 0.02, 272_000, false, 0.4, 1.5, 0.5, 0.04)),
    entry("gpt-6-luna-pro", tiered(0.1, 0.5, 0.125, 0.01, 272_000, false, 0.2, 0.75, 0.25, 0.02)),
    entry("gpt-5-6-sol", tiered(5.0, 30.0, 6.25, 0.5, 272_000, false, 10.0, 45.0, 12.5, 1.0)),
    entry("gpt-5-6-sol-fast", tiered(10.0, 60.0, 12.5, 1.0, 272_000, false, 20.0, 90.0, 25.0, 2.0)),
    entry("gpt-5-6-sol-pro", tiered(5.0, 30.0, 6.25, 0.5, 272_000, false, 10.0, 45.0, 12.5, 1.0)),
    entry("gpt-5-6-terra", tiered(2.0, 12.0, 2.5, 0.2, 272_000, false, 4.0, 18.0, 5.0, 0.4)),
    entry("gpt-5-6-terra-fast", tiered(4.0, 24.0, 5.0, 0.4, 272_000, false, 8.0, 36.0, 10.0, 0.8)),
    entry("gpt-5-6-terra-pro", tiered(2.0, 12.0, 2.5, 0.2, 272_000, false, 4.0, 18.0, 5.0, 0.4)),
    entry("gpt-5-6-luna", tiered(0.2, 1.2, 0.25, 0.02, 272_000, false, 0.4, 1.8, 0.5, 0.04)),
    entry("gpt-5-6-luna-fast", tiered(0.4, 2.4, 0.5, 0.04, 272_000, false, 0.8, 3.6, 1.0, 0.08)),
    entry("gpt-5-6-luna-pro", tiered(0.2, 1.2, 0.25, 0.02, 272_000, false, 0.4, 1.8, 0.5, 0.04)),
    entry("gpt-5-5", tiered(5.0, 30.0, 5.0, 0.5, 272_000, false, 10.0, 45.0, 10.0, 1.0)),
    entry("gpt-5-5-fast", flat(12.5, 75.0, 12.5, 1.25)),
    entry("gpt-5-5-pro", tiered(30.0, 180.0, 30.0, 30.0, 272_000, false, 60.0, 270.0, 60.0, 60.0)),
    entry("gpt-5-4", tiered(2.5, 15.0, 2.5, 0.25, 272_000, false, 5.0, 22.5, 5.0, 0.5)),
    entry("gpt-5-4-fast", flat(5.0, 30.0, 5.0, 0.5)),
    entry("gpt-5-4-mini", flat(0.75, 4.5, 0.75, 0.075)),
    entry("gpt-5-4-mini-fast", flat(1.5, 9.0, 1.5, 0.15)),
    entry("gpt-5-4-nano", flat(0.2, 1.25, 0.2, 0.02)),
    entry("gpt-5-4-pro", tiered(30.0, 180.0, 30.0, 30.0, 272_000, false, 60.0, 270.0, 60.0, 60.0)),
    entry("gpt-5-3-codex", flat(1.75, 14.0, 1.75, 0.175)),
    entry("gpt-5-3-codex-fast", flat(3.5, 28.0, 3.5, 0.35)),
    entry("gpt-5-3-chat-latest", flat(1.75, 14.0, 1.75, 0.175)),
    entry("gpt-5-2-codex", flat(1.75, 14.0, 1.75, 0.175)),
    entry("gpt-5-2", flat(1.75, 14.0, 1.75, 0.175)),
    entry("gpt-5-2-fast", flat(3.5, 28.0, 3.5, 0.35)),
    entry("gpt-5-1-codex", flat(1.25, 10.0, 1.25, 0.125)),
    entry("gpt-5-1-codex-max", flat(2.5, 20.0, 2.5, 0.25)),
    entry("gpt-5-1-codex-mini", flat(0.25, 2.0, 0.25, 0.025)),
    entry("gpt-5-1", flat(1.25, 10.0, 1.25, 0.125)),
    entry("gpt-5-codex", flat(1.25, 10.0, 1.25, 0.125)),
    entry("gpt-5", flat(1.25, 10.0, 1.25, 0.125)),
    entry("gpt-5-mini", flat(0.25, 2.0, 0.25, 0.025)),
    entry("gpt-5-nano", flat(0.05, 0.4, 0.05, 0.005)),
    entry("gpt-5-pro", flat(15.0, 120.0, 15.0, 1.5)),
    entry("gpt-4-1", flat(2.0, 8.0, 2.0, 0.5)),
    entry("gpt-4-1-fast", flat(3.5, 14.0, 0.0, 0.875)),
    entry("gpt-4-1-mini", flat(0.4, 1.6, 0.4, 0.1)),
    entry("gpt-4-1-nano", flat(0.1, 0.4, 0.1, 0.03)),
    entry("gpt-4o", flat(2.5, 10.0, 2.5, 1.25)),
    entry("gpt-4o-mini", flat(0.15, 0.6, 0.15, 0.075)),
    entry("o1", flat(15.0, 60.0, 15.0, 7.5)),
    entry("o3", flat(2.0, 8.0, 2.0, 0.5)),
    entry("o3-mini", flat(1.1, 4.4, 1.1, 0.55)),
    entry("o4-mini", flat(1.1, 4.4, 1.1, 0.275)),
    entry("gpt-oss-120b", flat(0.33, 0.84, 0.33, 0.066)),
    entry("gpt-oss-20b", flat(0.07935, 0.3174, 0.07935, 0.039675)),

    // --- Google (Gemini / Antigravity) ---
    entry("gemini-4-neon", flat(3.0, 15.0, 0.0, 0.15)),
    entry("gemini-4-neon-fast", flat(6.0, 30.0, 0.0, 0.3)),
    entry("gemini-4-argon", flat(4.0, 20.0, 0.375, 0.2)),
    entry("gemini-4-carbon", flat(4.2, 21.0, 5.25, 0.21)),
    entry("gemini-4-helium", flat(1.5, 7.5, 1.5, 0.075)),
    entry("gemini-4-hydrogen", flat(1.275, 6.375, 1.5937, 0.0637)),
    entry("gemini-3-8-flash", flat(0.75, 3.75, 0.041667, 0.075)),
    entry("gemini-3-7-flash", flat(1.5, 7.5, 0.08334, 0.15)),
    entry("gemini-3-6-flash", flat(0.75, 3.75, 0.041667, 0.075)),
    entry("gemini-3-5-flash", flat(1.5, 9.0, 0.083333, 0.15)),
    entry("gemini-3-5-flash-lite", flat(0.3, 2.5, 0.03, 0.03)),
    entry("gemini-3-1-pro", tiered(2.0, 12.0, 0.375, 0.2, 200_000, true, 4.0, 18.0, 0.375, 0.4)),
    entry("gemini-3-1-flash-lite", flat(0.25, 1.5, 0.083333, 0.03)),
    entry("gemini-3-pro", tiered(2.0, 12.0, 0.375, 0.2, 200_000, true, 4.0, 18.0, 0.375, 0.4)),
    entry("gemini-3-flash", flat(0.5, 3.0, 0.5, 0.05)),
    entry("gemini-2-5-pro", tiered(1.25, 10.0, 1.25, 0.125, 200_000, true, 2.5, 15.0, 2.5, 0.25)),
    entry("gemini-2-5-flash", flat(0.3, 2.5, 1.0, 0.03)),
    entry("gemini-2-5-flash-lite", flat(0.1, 0.4, 0.083333, 0.01)),
    entry("gemini-2-0-flash", flat(0.1, 0.4, 0.1, 0.025)),
    entry("gemini-2-0-flash-lite", flat(0.052, 0.21, 0.052, 0.0052)),

    // --- xAI (Grok) ---
    entry("grok-4-7", tiered(2.0, 6.0, 2.0, 0.5, 200_000, true, 4.0, 12.0, 4.0, 1.0)),
    entry("grok-4-7-fast", tiered(4.0, 12.0, 4.0, 1.0, 200_000, true, 6.0, 18.0, 6.0, 1.5)),
    entry("grok-4-6", tiered(2.0, 6.0, 2.0, 0.5, 200_000, true, 4.0, 12.0, 4.0, 1.0)),
    entry("grok-4-5", tiered(2.0, 6.0, 2.0, 0.3, 200_000, true, 4.0, 12.0, 4.0, 0.6)),
    entry("grok-4-3", flat(1.25, 2.5, 1.25, 0.2)),
    entry("grok-4-20", tiered(1.25, 2.5, 1.25, 0.2, 200_000, true, 2.5, 5.0, 2.5, 0.4)),
    entry("grok-4-20-multi-agent", flat(1.25, 2.5, 1.25, 0.2)),
    entry("grok-4", flat(3.0, 15.0, 3.0, 0.75)),
    entry("grok-4-fast", flat(0.2, 0.5, 0.2, 0.05)),
    entry("grok-code-fast-1", flat(0.2, 1.5, 0.2, 0.02)),
    entry("grok-code-fast", flat(0.2, 1.5, 0.2, 0.02)),
    entry("grok-3", flat(3.0, 15.0, 3.0, 0.75)),
    entry("grok-3-mini", flat(0.3, 0.5, 0.3, 0.075)),

    // --- DeepSeek ---
    entry("deepseek-v4-1-flash", flat(0.3, 1.2, 0.3, 0.006)),
    entry("deepseek-v4-1-flash-1214", flat(0.12, 0.48, 0.12, 0.0024)),
    entry("deepseek-v4-1-flash-1017", flat(0.045, 0.25, 0.0, 0.0025)),
    entry("deepseek-v4-1-flash-fast", flat(0.16, 0.58, 0.16, 0.016)),
    entry("deepseek-v4-flash", flat(0.3, 1.2, 0.1125, 0.006)),
    entry("deepseek-v4-flash-fast", flat(0.28, 0.56, 0.28, 0.07)),
    entry("deepseek-v4-pro", flat(1.35, 4.05, 1.35, 0.045)),
    entry("deepseek-v3-2", flat(0.28, 0.42, 0.28, 0.028)),
    entry("deepseek-v3-1", flat(0.56, 1.68, 0.56, 0.13)),
    entry("deepseek-v3", flat(0.37, 1.025, 0.37, 0.0074)),
    entry("deepseek-chat", flat(0.15, 0.6, 0.15, 0.003)),
    entry("deepseek-flash", flat(0.15, 0.6, 0.15, 0.003)),
    entry("deepseek-reasoner", flat(0.242, 0.726, 0.242, 0.0077)),
    entry("deepseek-r1", flat(1.35, 5.4, 1.35, 0.027)),

    // --- Z.AI (GLM) ---
    entry("glm-5-4", flat(1.4, 4.4, 0.0, 0.26)),
    entry("glm-5-3", flat(1.4, 4.4, 0.0, 0.26)),
    entry("glm-5-3-fast", flat(2.1, 6.6, 0.0, 0.21)),
    entry("glm-5-3-flash", flat(0.15, 0.5, 0.0, 0.03)),
    entry("glm-5-3-flashx", flat(0.37, 1.25, 0.0, 0.075)),
    entry("glm-5-2", flat(1.4, 4.4, 0.0, 0.26)),
    entry("glm-5-2-fast", flat(2.8, 8.8, 0.0, 0.56)),
    entry("glm-5-1", flat(1.4, 4.4, 0.0, 0.26)),
    entry("glm-5-turbo", flat(1.2, 4.0, 0.0, 0.24)),
    entry("glm-5", flat(1.0, 3.2, 0.0, 0.2)),
    entry("glm-4-7", flat(0.6, 2.2, 0.0, 0.11)),
    entry("glm-4-7-flash", flat(0.07, 0.4, 0.0, 0.01)),
    entry("glm-4-6", flat(0.6, 2.2, 0.0, 0.11)),
    entry("glm-4-5", flat(0.6, 2.2, 0.0, 0.11)),
    entry("glm-4-5-air", flat(0.2, 1.1, 0.0, 0.03)),
    entry("glm-4-5-x", flat(2.2, 8.9, 0.0, 0.45)),
    entry("glm-4-5-flash", flat(0.0, 0.0, 0.0, 0.0)),

    // --- Moonshot (Kimi) ---
    entry("kimi-k3-2-flash", flat(0.3, 1.2, 0.3, 0.006)),
    entry("kimi-k3-1-pro", flat(2.0, 10.0, 2.0, 0.2)),
    entry("kimi-k3-1-pro-highspeed", flat(4.0, 20.0, 4.0, 0.2)),
    entry("kimi-k3", flat(3.0, 15.0, 3.0, 0.3)),
    entry("kimi-k2-7-code", flat(0.95, 4.0, 0.95, 0.19)),
    entry("kimi-k2-7-code-highspeed", flat(1.9, 8.0, 1.9, 0.38)),
    entry("kimi-k2-6", flat(0.95, 4.0, 1.1875, 0.16)),
    entry("kimi-k2-5", flat(0.6, 3.0, 0.75, 0.1)),
    entry("kimi-k2-thinking", flat(0.6, 2.5, 0.6, 0.15)),

    // --- MiniMax ---
    entry("minimax-m4", flat(0.8, 3.1, 0.8, 0.05)),
    entry("minimax-m4-highspeed", flat(1.6, 6.2, 1.6, 0.1)),
    entry("minimax-m3", tiered(0.33, 1.32, 0.33, 0.066, 512_000, false, 0.66, 2.63, 0.66, 0.132)),
    entry("m3-1-flash", flat(0.15, 0.6, 0.15, 0.015)),
    entry("minimax-m2-7", flat(0.3, 1.2, 0.375, 0.06)),
    entry("minimax-m2-7-highspeed", flat(0.6, 2.4, 0.375, 0.06)),
    entry("minimax-m2-5", flat(0.3, 1.2, 0.375, 0.03)),
    entry("minimax-m2-5-highspeed", flat(0.6, 2.4, 0.375, 0.03)),
    entry("minimax-m2-1", flat(0.3, 1.2, 0.375, 0.03)),
    entry("minimax-m2", flat(0.3, 1.2, 0.375, 0.03)),

    // --- Alibaba (Qwen) ---
    entry("qwen4-max", flat(1.6, 4.8, 2.0, 0.08)),
    entry("qwen3-8-max", flat(2.0, 6.0, 2.5, 0.25)),
    entry("qwen3-8-flash", flat(0.13, 0.43, 0.2, 0.016)),
    entry("qwen3-6-plus", tiered(0.325, 1.95, 0.40625, 0.0325, 256_000, true, 1.3, 3.9, 1.625, 0.13)),
    entry("qwen3-6-flash", tiered(0.1875, 1.125, 0.234375, 0.01875, 256_000, true, 0.75, 3.0, 0.9375, 0.075)),
    entry("qwen3-5-plus", tiered(0.4, 2.4, 0.5, 0.08, 256_000, true, 0.5, 3.0, 0.625, 0.1)),
    entry("qwen3-coder-plus", flat(1.0, 5.0, 1.0, 0.2)),
    entry("qwen-plus", flat(0.4, 1.2, 0.5, 0.08)),
    entry("qwen-plus-thinking", tiered(0.4, 4.0, 0.5, 0.08, 256_000, true, 1.2, 12.0, 1.5, 0.24)),
    entry("qwen-turbo", flat(0.05, 0.2, 0.0625, 0.005)),
    entry("qwen-turbo-thinking", flat(0.05, 0.5, 0.0625, 0.005)),
    entry("qwen3-30b-a3b-thinking", flat(0.2, 2.4, 0.25, 0.02)),
    entry("qwen3-14b-thinking", flat(0.35, 4.2, 0.4375, 0.035)),
    entry("qwen3-8b-thinking", flat(0.18, 2.1, 0.225, 0.018)),
];

/// Generic labels emitted as display placeholders rather than real priced model IDs.
pub fn is_placeholder_model(raw: &str) -> bool {
    let s = raw.trim().to_ascii_lowercase();
    s.is_empty()
        || s.starts_with('<')
        || matches!(
            s.as_str(),
            "auto" | "default" | "claude" | "chatgpt" | "gemini" | "cursor" | "cursor (auto)" | "opencode" | "unknown"
        )
}

fn find_exact(key: &str) -> Option<&'static ModelRates> {
    PRICES.iter().find(|e| e.id == key).map(|e| &e.rates)
}

fn normalize_raw(raw: &str) -> Option<String> {
    if is_placeholder_model(raw) {
        return None;
    }
    let mut s = raw.trim().to_ascii_lowercase();
    // OpenCode `#variant` suffix (e.g. `opencode-go/glm-5.3-flash#low`)
    if let Some((head, _)) = s.split_once('#') {
        s = head.trim().to_string();
    }
    // Bracketed context note (e.g. `claude-opus-4-6[1m]`)
    if let Some((head, _)) = s.split_once('[') {
        s = head.trim().to_string();
    }
    // Display-style parenthesized suffix (e.g. `Gemini 4 Neon (High)`)
    if let Some(open) = s.find('(')
        && s.ends_with(')')
    {
        s = s[..open].trim().to_string();
    }
    if is_placeholder_model(&s) {
        return None;
    }
    // Provider path prefix (e.g. `opencode-go/`, `openrouter/anthropic/`, `models/`, `vertex_ai/`)
    if let Some((_, tail)) = s.rsplit_once('/') {
        s = tail.trim().to_string();
    }
    // Bedrock dotted regional/vendor prefixes (e.g. `us.anthropic.claude-...`, `moonshotai.kimi-...`)
    loop {
        let stripped = [
            "us.", "eu.", "apac.", "global.", "au.", "ca.", "in.", "jp.",
            "anthropic.", "openai.", "google.", "deepseek.", "moonshot.", "moonshotai.", "xai.", "zai.", "qwen.", "minimax.", "mistral.",
        ]
        .iter()
        .find_map(|p| s.strip_prefix(p));
        match stripped {
            Some(rest) if !rest.is_empty() => s = rest.to_string(),
            _ => break,
        }
    }
    // Bedrock revision suffix (`-v1:0`, `-v2:0`)
    if let Some(idx) = s.rfind("-v") {
        let tail = &s[idx + 2..];
        if let Some((maj, min)) = tail.split_once(':')
            && !maj.is_empty()
            && !min.is_empty()
            && maj.bytes().all(|b| b.is_ascii_digit())
            && min.bytes().all(|b| b.is_ascii_digit())
        {
            s.truncate(idx);
        }
    }
    // Colon thinking qualifiers (`:thinking`, `:thinking:low`, `:thinking:max`, etc.) — never strip `:free`.
    if let Some(idx) = s.find(":thinking") {
        s.truncate(idx);
    }
    // Spaces and dots become dashes (`4.6` == `4-6`, `gemini 4 neon` == `gemini-4-neon`).
    let mut out = String::with_capacity(s.len());
    let mut prev_dash = false;
    for ch in s.chars() {
        let c = match ch {
            '.' | ' ' | '_' => '-',
            other => other,
        };
        if c == '-' {
            if !prev_dash && !out.is_empty() {
                out.push('-');
                prev_dash = true;
            }
        } else {
            out.push(c);
            prev_dash = false;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    (!out.is_empty()).then_some(out)
}

fn canonical_alias(id: &str) -> Option<&'static str> {
    Some(match id {
        // Antigravity & Google shorthand
        "gemini-neon" => "gemini-4-neon",
        "gemini-argon" => "gemini-4-argon",
        "gemini-carbon" => "gemini-4-carbon",
        "gemini-helium" => "gemini-4-helium",
        "gemini-hydrogen" => "gemini-4-hydrogen",
        "gemini-pro-default" | "gemini-pro-agent" => "gemini-3-1-pro",
        "gemini-3-1-pro-preview-customtools" => "gemini-3-1-pro",
        "gemini-3-flash-agent" | "gemini-3-flash-agent-a" | "gemini-3-flash-agent-b" | "gemini-3-flash-a" | "gemini-3-flash-b" => "gemini-3-5-flash",
        "gemini-3-flash-c" => "gemini-3-flash",
        // Cursor / Antigravity Anthropic version-first order (`claude-4.5-sonnet` -> `claude-sonnet-4-5`)
        "claude-4-5-sonnet" => "claude-sonnet-4-5",
        "claude-4-6-sonnet" => "claude-sonnet-4-6",
        "claude-4-5-opus" => "claude-opus-4-5",
        "claude-4-6-opus" => "claude-opus-4-6",
        "claude-4-7-opus" => "claude-opus-4-7",
        "claude-4-8-opus" => "claude-opus-4-8",
        "claude-4-5-haiku" => "claude-haiku-4-5",
        "claude-5-5-opus" => "claude-opus-5-5",
        "claude-5-6-opus" => "claude-opus-5-6",
        "claude-5-5-sonnet" => "claude-sonnet-5-5",
        "claude-5-6-sonnet" => "claude-sonnet-5-6",
        "claude-5-5-haiku" => "claude-haiku-5-5",
        "claude-5-2-fable" => "claude-fable-5-2",
        // Cursor short Anthropic slugs (`sonnet-4.6` -> `claude-sonnet-4-6`)
        "opus-4-5" => "claude-opus-4-5",
        "opus-4-6" => "claude-opus-4-6",
        "opus-4-7" => "claude-opus-4-7",
        "opus-4-8" => "claude-opus-4-8",
        "opus-5" => "claude-opus-5",
        "opus-5-5" => "claude-opus-5-5",
        "opus-5-6" => "claude-opus-5-6",
        "sonnet-4" => "claude-sonnet-4",
        "sonnet-4-5" => "claude-sonnet-4-5",
        "sonnet-4-6" => "claude-sonnet-4-6",
        "sonnet-5" => "claude-sonnet-5",
        "sonnet-5-5" => "claude-sonnet-5-5",
        "sonnet-5-6" => "claude-sonnet-5-6",
        "haiku-4-5" => "claude-haiku-4-5",
        "haiku-5-5" => "claude-haiku-5-5",
        "fable-5" => "claude-fable-5",
        "fable-5-1" => "claude-fable-5-1",
        "fable-5-2" => "claude-fable-5-2",
        // MiniMax shorthand
        "m4" => "minimax-m4",
        // OpenAI / Grok aliases
        "grok-4-20-beta-0309" => "grok-4-20",
        "grok-4-20-0309" => "grok-4-20",
        "claude-fable-latest" => "claude-fable-5-2",
        "claude-opus-latest" => "claude-opus-5-6",
        "claude-sonnet-latest" => "claude-sonnet-5-6",
        "claude-haiku-latest" => "claude-haiku-5-5",
        _ => return None,
    })
}

fn thinking_is_price_neutral(base: &str) -> bool {
    base.starts_with("claude-")
        || base.starts_with("gemini-")
        || base.starts_with("deepseek-")
        || base.starts_with("glm-")
        || base.starts_with("kimi-")
        || base.starts_with("mistral-")
        || matches!(
            base,
            "qwen4-max" | "qwen3-8-max" | "qwen3-7-max" | "qwen3-6-max" | "qwen3-max"
                | "qwen3-7-plus" | "qwen3-6-plus" | "qwen3-5-plus"
                | "qwen3-8-flash" | "qwen3-7-flash" | "qwen3-6-flash" | "qwen3-5-flash" | "qwen-flash"
        )
}

fn strip_date_suffix(s: &str) -> Option<&str> {
    // `-YYYY-MM-DD` (11 bytes)
    if s.len() > 11 {
        let tail = &s[s.len() - 11..];
        let b = tail.as_bytes();
        if b[0] == b'-'
            && b[5] == b'-'
            && b[8] == b'-'
            && b[1..5].iter().all(u8::is_ascii_digit)
            && b[6..8].iter().all(u8::is_ascii_digit)
            && b[9..11].iter().all(u8::is_ascii_digit)
        {
            return Some(&s[..s.len() - 11]);
        }
    }
    // `-YYYYMMDD` (9 bytes)
    if s.len() > 9 {
        let tail = &s[s.len() - 9..];
        if tail.starts_with('-') && tail.as_bytes()[1..].iter().all(u8::is_ascii_digit) {
            return Some(&s[..s.len() - 9]);
        }
    }
    None
}

fn strip_neutral_suffix(s: &str) -> Option<&str> {
    if let Some(base) = strip_date_suffix(s) {
        return Some(base);
    }
    for suffix in ["-extra-low", "-extra-high", "-minimal", "-low", "-medium", "-high", "-xhigh", "-max", "-latest", "-default", "-beta", "-preview"] {
        if let Some(base) = s.strip_suffix(suffix)
            && !base.is_empty()
        {
            return Some(base);
        }
    }
    if let Some(base) = s.strip_suffix("-thinking")
        && thinking_is_price_neutral(base)
    {
        return Some(base);
    }
    if s.starts_with("grok-") {
        for suffix in ["-non-reasoning", "-reasoning"] {
            if let Some(base) = s.strip_suffix(suffix)
                && !base.is_empty()
            {
                return Some(base);
            }
        }
    }
    None
}

/// Look up offline API pricing for `model`. Returns `None` for unknown or placeholder models so
/// Fridae never fabricates a wrong estimate.
pub fn lookup(model: &str) -> Option<&'static ModelRates> {
    let normalized = normalize_raw(model)?;
    let mut cur = normalized.as_str();
    for _ in 0..5 {
        if let Some(r) = find_exact(cur) {
            return Some(r);
        }
        if let Some(alias) = canonical_alias(cur)
            && let Some(r) = find_exact(alias)
        {
            return Some(r);
        }
        let Some(next) = strip_neutral_suffix(cur) else { break };
        cur = next;
    }
    None
}

fn marginal_cost(tokens: u64, base: f64, above: f64, threshold: u64) -> f64 {
    if tokens == 0 {
        return 0.0;
    }
    let regular = tokens.min(threshold);
    let excess = tokens.saturating_sub(threshold);
    (regular as f64 * base + excess as f64 * above) / 1_000_000.0
}

/// Estimate USD API value for raw token counts under `model`, or `None` if `model` is unknown.
pub fn estimate_tokens(model: &str, input: u64, output: u64, cache_read: u64, cache_write: u64) -> Option<f64> {
    let rates = lookup(model)?;
    if input == 0 && output == 0 && cache_read == 0 && cache_write == 0 {
        return Some(0.0);
    }
    let cost = match rates.long_context {
        Some(lc) if lc.whole_request => {
            let prompt = input.saturating_add(cache_read).saturating_add(cache_write);
            if prompt > lc.threshold {
                (input as f64 * lc.input
                    + output as f64 * lc.output
                    + cache_write as f64 * lc.cache_write
                    + cache_read as f64 * lc.cache_read)
                    / 1_000_000.0
            } else {
                (input as f64 * rates.input
                    + output as f64 * rates.output
                    + cache_write as f64 * rates.cache_write
                    + cache_read as f64 * rates.cache_read)
                    / 1_000_000.0
            }
        }
        Some(lc) => {
            marginal_cost(input, rates.input, lc.input, lc.threshold)
                + marginal_cost(output, rates.output, lc.output, lc.threshold)
                + marginal_cost(cache_write, rates.cache_write, lc.cache_write, lc.threshold)
                + marginal_cost(cache_read, rates.cache_read, lc.cache_read, lc.threshold)
        }
        None => {
            (input as f64 * rates.input
                + output as f64 * rates.output
                + cache_write as f64 * rates.cache_write
                + cache_read as f64 * rates.cache_read)
                / 1_000_000.0
        }
    };
    Some(cost)
}

/// Reported cost that `Auto` / `Display` keeps for `ai` (after ccusage's cost modes):
/// Claude's reported `total_cost_usd` is always kept (including 0); OpenCode and other AIs keep
/// positive reported costs (OpenCode logs `cost: 0` when unpriced or on OpenCode Go).
pub fn stored_cost(ai: &str, reported: Option<f64>) -> Option<f64> {
    let c = reported.filter(|c| c.is_finite() && *c >= 0.0)?;
    if ai == "claude" || c > 0.0 { Some(c) } else { None }
}

/// Resolve a turn's USD cost and whether it came from the offline price table (`estimated = true`).
pub fn resolve_turn(ai: &str, turn: &Turn, mode: CostMode) -> (Option<f64>, bool) {
    match mode {
        CostMode::Display => (stored_cost(ai, turn.cost), false),
        CostMode::Auto => {
            if let Some(c) = stored_cost(ai, turn.cost) {
                return (Some(c), false);
            }
            let est = turn.model.as_deref().and_then(|m| estimate_tokens(m, turn.input, turn.output, turn.cache_read, turn.cache_write));
            (est, est.is_some())
        }
        CostMode::Calculate => {
            let est = turn.model.as_deref().and_then(|m| estimate_tokens(m, turn.input, turn.output, turn.cache_read, turn.cache_write));
            (est, est.is_some())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-9, "expected {b}, got {a}");
    }

    #[test]
    fn maps_every_major_ai_family_and_normalizes_spellings() {
        // Claude (dated, bracketed, provider-prefixed, Cursor short slug)
        assert_eq!(lookup("claude-opus-4-6"), lookup("anthropic/claude-opus-4.6"));
        assert_eq!(lookup("claude-opus-4-6"), lookup("claude-opus-4-6[1m]"));
        assert_eq!(lookup("claude-opus-4-6"), lookup("us.anthropic.claude-opus-4-6-v1:0"));
        assert_eq!(lookup("claude-opus-4-6"), lookup("opus-4.6"));
        assert_eq!(lookup("claude-sonnet-4-5"), lookup("claude-4.5-sonnet"));
        assert_eq!(lookup("claude-haiku-4-5"), lookup("claude-haiku-4-5-20251001"));
        assert_eq!(lookup("claude-opus-5-6"), lookup("anthropic/claude-opus-5.6"));

        // Codex / ChatGPT
        assert!(lookup("gpt-5.4").is_some());
        assert!(lookup("gpt-5.3-codex").is_some());
        assert!(lookup("gpt-5.3-codex-low").is_some());
        assert_eq!(lookup("gpt-5.3-codex-low"), lookup("gpt-5.3-codex"));
        assert!(lookup("gpt-6.2-astra").is_some());
        assert!(lookup("openai/gpt-5.1-codex-max").is_some());
        assert_ne!(
            lookup("gpt-5.1-codex-max").unwrap().input,
            lookup("gpt-5.1-codex").unwrap().input,
            "-max is part of gpt-5.1-codex-max, never stripped before exact match"
        );

        // Gemini / Antigravity (effort suffixes, display names)
        assert_eq!(lookup("gemini-4-neon-high"), lookup("google/gemini-4-neon"));
        assert_eq!(lookup("Gemini 4 Neon (High)"), lookup("gemini-4-neon"));
        assert_eq!(lookup("Gemini Neon (High)"), lookup("gemini-4-neon"));
        assert_eq!(lookup("gemini-4-carbon-medium"), lookup("gemini-4-carbon"));
        assert_eq!(lookup("gemini-3.8-flash-low"), lookup("gemini-3.8-flash"));
        assert_eq!(lookup("models/gemini-3.5-flash-lite[1m]"), lookup("gemini-3.5-flash-lite"));
        assert_ne!(
            lookup("gemini-3.5-flash-lite").unwrap().input,
            lookup("gemini-3.5-flash").unwrap().input
        );

        // Cursor (Grok & multi-vendor models)
        assert!(lookup("grok-4.7-fast").is_some());
        assert_eq!(lookup("xai/grok-4-fast-reasoning"), lookup("grok-4-fast"));

        // OpenCode (`opencode-go/` & `opencode/` prefixes, `#variant` suffix)
        assert_eq!(lookup("opencode-go/deepseek-v4.1-flash"), lookup("deepseek/deepseek-v4.1-flash"));
        assert_eq!(lookup("opencode-go/glm-5.3-flash#low"), lookup("zai/glm-5.3-flash"));
        assert_eq!(lookup("opencode-go/kimi-k3#high"), lookup("moonshot/kimi-k3"));
        assert_eq!(lookup("opencode/claude-opus-5-5"), lookup("claude-opus-5-5"));
        assert!(lookup("opencode-go/minimax-m3").is_some());
        assert!(lookup("opencode-go/qwen4-max").is_some());
    }

    #[test]
    fn unknown_and_placeholder_models_return_none_never_a_wrong_price() {
        for bad in [
            "",
            "auto",
            "Auto",
            "Cursor (Auto)",
            "ChatGPT",
            "Claude",
            "Gemini",
            "<synthetic>",
            "gpt-5.4-codex",
            "gpt-6.2-unknown",
            "claude-opus-9-9",
            "gemini-9-unknown",
            "opencode/big-pickle",
            "opencode/beam-free",
            "opencode/deepseek-v4.1-flash-free",
            "openrouter/deepseek/deepseek-v4.1-flash:free",
            "my-local-llama-70b",
            "Orchestrator (Neon)",
        ] {
            assert!(lookup(bad).is_none(), "expected no price for {bad:?}");
            assert!(estimate_tokens(bad, 100_000, 10_000, 50_000, 0).is_none(), "expected None estimate for {bad:?}");
        }
    }

    #[test]
    fn calculates_flat_and_long_context_costs_accurately() {
        // gpt-5.3-codex: $1.75/1M in, $14/1M out, $0.175/1M cache read, $1.75/1M cache write
        let c = estimate_tokens("gpt-5.3-codex", 1_000_000, 500_000, 2_000_000, 0).unwrap();
        approx(c, 1.75 + 7.0 + 0.35);

        // gemini-4-neon-high: $3/1M in, $15/1M out, $0.15/1M cache read, $0 cache write
        let g = estimate_tokens("gemini-4-neon-high", 200_000, 50_000, 1_000_000, 100_000).unwrap();
        approx(g, 0.60 + 0.75 + 0.15);

        // opencode-go/deepseek-v4.1-flash: $0.30/1M in, $1.20/1M out, $0.006/1M cache read
        let oc = estimate_tokens("opencode-go/deepseek-v4.1-flash", 500_000, 100_000, 1_000_000, 0).unwrap();
        approx(oc, 0.15 + 0.12 + 0.006);

        // Whole-request long context: gemini-2.5-pro (>200K total input bills whole request at $2.50 in / $15 out / $0.25 cache read)
        let small = estimate_tokens("gemini-2.5-pro", 100_000, 10_000, 50_000, 0).unwrap();
        approx(small, 0.125 + 0.10 + 0.00625);
        let big = estimate_tokens("gemini-2.5-pro", 150_000, 10_000, 100_000, 0).unwrap();
        approx(big, 0.375 + 0.15 + 0.025);

        // Marginal long context: gpt-5.4 (>272K input splits at 272K: $2.50 below, $5.00 above)
        let marginal = estimate_tokens("gpt-5.4", 372_000, 10_000, 0, 0).unwrap();
        approx(marginal, (272_000.0 * 2.5 + 100_000.0 * 5.0 + 10_000.0 * 15.0) / 1_000_000.0);

        // Separate thinking output price on qwen-plus-thinking vs qwen-plus
        let qp = estimate_tokens("qwen-plus", 0, 1_000_000, 0, 0).unwrap();
        let qpt = estimate_tokens("qwen-plus-thinking", 0, 1_000_000, 0, 0).unwrap();
        approx(qp, 1.2);
        approx(qpt, 4.0);
    }

    #[test]
    fn cost_modes_preserve_claude_reported_cost_and_estimate_others() {
        let claude_reported = Turn {
            input: 100_000,
            output: 10_000,
            cost: Some(0.1234),
            model: Some("claude-opus-4-6".into()),
            ..Default::default()
        };
        // Auto keeps Claude's reported cost even when tokens would calculate differently.
        let (c_auto, est_auto) = resolve_turn("claude", &claude_reported, CostMode::Auto);
        approx(c_auto.unwrap(), 0.1234);
        assert!(!est_auto);

        // Auto also keeps Claude's reported zero cost.
        let claude_zero = Turn { cost: Some(0.0), ..claude_reported.clone() };
        assert_eq!(resolve_turn("claude", &claude_zero, CostMode::Auto), (Some(0.0), false));

        // Calculate ignores reported cost and computes from tokens + model.
        let (c_calc, est_calc) = resolve_turn("claude", &claude_reported, CostMode::Calculate);
        approx(c_calc.unwrap(), 0.50 + 0.25);
        assert!(est_calc);

        // Display returns stored cost only, never estimates.
        let codex_turn = Turn {
            input: 1_000_000,
            output: 100_000,
            model: Some("gpt-5.3-codex".into()),
            ..Default::default()
        };
        assert_eq!(resolve_turn("chatgpt", &codex_turn, CostMode::Display), (None, false));
        let (codex_auto, codex_est) = resolve_turn("chatgpt", &codex_turn, CostMode::Auto);
        approx(codex_auto.unwrap(), 1.75 + 1.40);
        assert!(codex_est);

        // OpenCode: positive reported cost is kept; zero or absent cost falls back to token estimate.
        let oc_paid = Turn {
            input: 1_000_000,
            output: 100_000,
            cost: Some(0.09),
            model: Some("opencode-go/glm-5.3".into()),
            ..Default::default()
        };
        assert_eq!(resolve_turn("opencode", &oc_paid, CostMode::Auto), (Some(0.09), false));
        let oc_plan = Turn { cost: Some(0.0), ..oc_paid };
        let (oc_est_cost, oc_est) = resolve_turn("opencode", &oc_plan, CostMode::Auto);
        approx(oc_est_cost.unwrap(), 1.4 + 0.44);
        assert!(oc_est);
    }
}
