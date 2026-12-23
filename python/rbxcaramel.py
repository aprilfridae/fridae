"""Caramel-2 local text-to-speech engine for Fridae (MLX on Apple Silicon / CUDA + PyTorch fallback).

Adapted from Caramel-2 by Cloudy Softwares Inc. (https://cloudy.so), Apache License 2.0
(see licenses/caramel-2-NOTICE.txt). Distilled from VoxCPM2 by OpenBMB (Apache License 2.0).
"""
from __future__ import annotations

import argparse
import json
import math
import os
import platform
import re
import shutil
import subprocess
import sys
import time
import wave
from pathlib import Path
from typing import Dict, Iterator, List, Optional, Tuple

try:
    import numpy as np
except ImportError:  # outer rbx CLI may run without numpy before the Caramel-2 venv is created
    np = None  # type: ignore[assignment]

REPO_ID = "naklecha/caramel-2"
WEIGHT_FILES = (
    "config.json",
    "tokenizer.json",
    "model.safetensors",
    "vocoder.safetensors",
    "voices.safetensors",
)
VOICES = ("caramel-2-female", "caramel-2-male")
VOICE_INFO = {
    "caramel-2-female": {"id": "caramel-2-female", "label": "Caramel-2 Female", "engine": "caramel-2", "sample_rate": 48000},
    "caramel-2-male": {"id": "caramel-2-male", "label": "Caramel-2 Male", "engine": "caramel-2", "sample_rate": 48000},
}
STYLES = {
    "normal": "",
    "thinking": "thoughtful and warm, speaking clearly with little pauses",
    "happy": "warm, smiling, cheerful tone",
    "excited": "joyful, warm and animated, speaking clearly at an easy pace",
    "serious": "serious, lower pitched, slow and restrained",
    "shout": "shouting loudly, projecting the voice over a long distance",
}
SCHEDULES = {
    "cosine125_180": ("cosine", 1.25, 1.80),
    "cosine130_185": ("cosine", 1.30, 1.85),
    "linear120_185": ("linear", 1.20, 1.85),
    "flat125": ("flat", 1.25, 1.25),
}
SAMPLE_RATE = 48000
BOS_ID = 1
AUDIO_START_ID = 101
PAUSE_TOKENS = {"<p:200>": 73442, "<p:500>": 73443, "<p:900>": 73444}
PAUSE_RE = re.compile("(" + "|".join(map(re.escape, PAUSE_TOKENS)) + ")")
_SENTENCE_RE = re.compile(r"[^.!?]+[.!?]*[\"'”’)\]]*\s*")


# ---------------------------------------------------------------------------
# Text helpers & Tokenizer
# ---------------------------------------------------------------------------

def strip_pause_tokens(text: str) -> str:
    """Remove <p:200>/<p:500>/<p:900> markers for ASR alignment or display."""
    return re.sub(r"\s+", " ", PAUSE_RE.sub(" ", str(text or ""))).strip()


def chunk_script(text: str, max_words: int = 28) -> List[str]:
    """Split long scripts into short 1-3 sentence chunks without breaking <p:NNN> tokens.

    Caramel-2 achieves markedly lower WER on short exchanges (<= ~28 words) than on long passages.
    """
    clean = re.sub(r"\s+", " ", str(text or "").strip())
    if not clean:
        return []
    words = clean.split()
    if len(words) <= max_words:
        return [clean]

    sentences = [m.group(0).strip() for m in _SENTENCE_RE.finditer(clean) if m.group(0).strip()]
    if not sentences:
        sentences = [clean]

    pieces: List[str] = []
    for sent in sentences:
        sw = sent.split()
        if len(sw) <= max_words:
            pieces.append(sent)
            continue
        # Split overly long sentences at commas/semicolons first, else word boundary
        sub_parts = [p.strip() for p in re.split(r"(?<=[,;:])\s+", sent) if p.strip()]
        cur: List[str] = []
        for sub in sub_parts:
            sub_words = sub.split()
            if len(sub_words) > max_words:
                if cur:
                    pieces.append(" ".join(cur))
                    cur = []
                for i in range(0, len(sub_words), max_words):
                    pieces.append(" ".join(sub_words[i:i + max_words]))
            elif len(cur) + len(sub_words) > max_words and cur:
                pieces.append(" ".join(cur))
                cur = sub_words
            else:
                cur.extend(sub_words)
        if cur:
            pieces.append(" ".join(cur))

    chunks: List[str] = []
    for piece in pieces:
        if chunks and len(chunks[-1].split()) + len(piece.split()) <= max_words:
            chunks[-1] = chunks[-1] + " " + piece
        else:
            chunks.append(piece)
    return chunks


class CaramelTokenizer:
    def __init__(self, path: Path):
        from tokenizers import Tokenizer
        self._tok = Tokenizer.from_file(str(path))

    def encode(self, text: str) -> List[int]:
        text = re.sub(r"\s+", " ", text.strip())
        if not text:
            raise ValueError("Input text cannot be empty.")
        ids = [BOS_ID]
        for chunk in PAUSE_RE.split(text):
            if chunk in PAUSE_TOKENS:
                ids.append(PAUSE_TOKENS[chunk])
            elif chunk.strip():
                ids.extend(self._tok.encode(chunk.strip(), add_special_tokens=False).ids)
        return ids


# ---------------------------------------------------------------------------
# Shared DSP: guidance schedule, candidate scoring, loudness mastering, WAV I/O
# ---------------------------------------------------------------------------

def _guidance_schedule(n_steps: int, name: str = "cosine125_180") -> Tuple[np.ndarray, np.ndarray, int]:
    kind, lo, hi = SCHEDULES[name]
    t = np.linspace(1.0, 0.0, n_steps + 1, dtype=np.float32)
    t = t + (np.cos(math.pi / 2.0 * t) - 1.0 + t)
    zero = max(1, int((n_steps + 1) * 0.04))
    w = [0.0] * zero
    for i in range(n_steps - zero):
        u = i / max(1, n_steps - zero - 1)
        if kind == "cosine":
            u = (1.0 - math.cos(math.pi * u)) / 2.0
        elif kind == "flat":
            u = 0.0
        w.append(lo + (hi - lo) * u)
    return t, np.array(w, dtype=np.float32), zero


def gated_loudness(power, block: int, hop: int) -> float:
    """ITU-R BS.1770-4: the mean of the K-weighted power over blocks, without the silent and the quiet ones."""
    csum = np.concatenate([[0.0], np.cumsum(power)])
    starts = np.arange(0, len(power) - block + 1, hop)
    z = (csum[starts + block] - csum[starts]) / block
    with np.errstate(divide="ignore", invalid="ignore"):
        lk = -0.691 + 10.0 * np.log10(z)
    z = z[lk > -70.0]
    if not len(z):
        return float("-inf")
    rel = -0.691 + 10.0 * np.log10(z.mean()) - 10.0
    z = z[-0.691 + 10.0 * np.log10(z) > rel]
    return float(-0.691 + 10.0 * np.log10(z.mean())) if len(z) else float("-inf")


def _integrated_lufs(samples: np.ndarray, rate: int = SAMPLE_RATE) -> float:
    padded = np.pad(samples, (0, max(0, round(rate * 0.4) - len(samples))))
    try:
        import pyloudnorm as pyln
        with np.errstate(divide="ignore", invalid="ignore"):
            return float(pyln.Meter(rate).integrated_loudness(padded))
    except ImportError:
        # Pure-NumPy ITU-R BS.1770-4 fallback when pyloudnorm is not installed
        from scipy import signal
        b1 = np.array([1.53512485958697, -2.69169618940638, 1.19839281085285])
        a1 = np.array([1.0, -1.69065929318241, 0.73248077421585])
        b2 = np.array([1.0, -2.0, 1.0])
        a2 = np.array([1.0, -1.99004745483398, 0.99007225036621])
        kw = signal.lfilter(b2, a2, signal.lfilter(b1, a1, padded.astype(np.float64)))
        block, hop = int(0.4 * rate), int(0.1 * rate)
        if len(kw) < block:
            kw = np.pad(kw, (0, block - len(kw)))
        return gated_loudness(kw * kw, block, hop)


def _find_ffmpeg() -> Optional[str]:
    env_ff = os.environ.get("FRIDAE_FFMPEG")
    if env_ff and os.path.isfile(env_ff):
        return env_ff
    found = shutil.which("ffmpeg")
    if found:
        return found
    for cand in ("/opt/homebrew/bin/ffmpeg", "/usr/local/bin/ffmpeg", "/usr/bin/ffmpeg"):
        if os.path.isfile(cand):
            return cand
    return None


def _master_audio(audio: np.ndarray, rate: int = SAMPLE_RATE, target_lufs: float = -16.0,
                  ffmpeg_path: Optional[str] = None) -> np.ndarray:
    from scipy import ndimage, signal

    x = np.asarray(audio, dtype=np.float64)
    if len(x) == 0 or np.max(np.abs(x)) < 0.001:
        return x.astype(np.float32)

    # Clean voice high-pass at 72 Hz + subtle +1 dB presence at 2.7 kHz (Q = 0.8)
    sos = signal.butter(2, 72, btype="highpass", fs=rate, output="sos")
    y = signal.sosfilt(sos, x)
    w = 2.0 * math.pi * 2700.0 / rate
    a = 10.0 ** (1.0 / 40.0)
    alpha = math.sin(w) / 1.6
    mid = -2.0 * math.cos(w)
    y = signal.lfilter(
        [1.0 + alpha * a, mid, 1.0 - alpha * a],
        [1.0 + alpha / a, mid, 1.0 - alpha / a],
        y,
    )

    # Output voice conditioning via ffmpeg libopus when available
    ffmpeg = ffmpeg_path or _find_ffmpeg()
    if ffmpeg:
        try:
            scale = min(1.0, 0.80 / max(float(np.max(np.abs(y))), 1e-9))
            fmt = ["-f", "f32le", "-ar", str(rate), "-ac", "1"]
            ff = [ffmpeg, "-nostdin", "-hide_banner", "-loglevel", "error"]
            enc = subprocess.run(
                ff + fmt + ["-i", "-", "-c:a", "libopus", "-application", "voip", "-b:a", "48k",
                            "-frame_duration", "20", "-vbr", "on", "-f", "ogg", "-"],
                input=(y * scale).astype("<f4").tobytes(),
                stdout=subprocess.PIPE, stderr=subprocess.PIPE, check=True, timeout=60,
            ).stdout
            dec = subprocess.run(
                ff + ["-f", "ogg", "-c:a", "libopus", "-i", "-"] + fmt + ["-"],
                input=enc, stdout=subprocess.PIPE, stderr=subprocess.PIPE, check=True, timeout=60,
            ).stdout
            decoded = np.frombuffer(dec, "<f4").astype(np.float64)
            if len(decoded) > 0:
                y = decoded[:len(y)] / scale
        except (OSError, subprocess.SubprocessError):
            pass

    # Single-gain -16 LUFS normalization with smooth transient true-peak limiter
    before = _integrated_lufs(y, rate)
    gain = min(24.0, target_lufs - before) if (np.isfinite(before) and before > -55.0) else 0.0
    size = max(1, rate // 1000)
    peaks = np.maximum.reduceat(np.abs(y), np.arange(0, len(y), size))
    ceiling = 10.0 ** (-1.35 / 20.0)
    out = y
    for _ in range(3):
        factor = 10.0 ** (gain / 20.0)
        trim = np.minimum(0.0, 20.0 * np.log10(ceiling / np.maximum(peaks * factor, 1e-9)))
        if trim.min() < 0.0:
            held = ndimage.minimum_filter1d(trim, 45, origin=10, mode="nearest")
            smooth = ndimage.gaussian_filter1d(held, 4, truncate=2.5, mode="nearest")
            env = np.interp(np.arange(len(y)) / size, np.arange(len(smooth)), smooth)
            out = y * (10.0 ** ((gain + env) / 20.0))
        else:
            out = y * factor
        after = _integrated_lufs(out, rate)
        if not np.isfinite(after) or not np.isfinite(before) or before <= -55.0 or gain >= 24.0 or (target_lufs - after) < 0.06:
            break
        gain = min(24.0, gain + target_lufs - after)
    peak = float(np.max(np.abs(out)))
    if peak > ceiling:
        out = out * (ceiling / peak)
    return out.astype(np.float32)


def _score_candidates(candidates: list, ref_feat: np.ndarray, sr: int = SAMPLE_RATE) -> int:
    """Rank batched candidates by single-voice clarity, clean pauses, speaker match, and pace consensus."""
    if len(candidates) <= 1:
        return 0
    from scipy import signal

    if ref_feat.ndim == 1:
        ref_vec = ref_feat.astype(np.float32)
    else:
        ref_flat = ref_feat.reshape(-1, ref_feat.shape[-1]).astype(np.float32)
        ref_norms = np.linalg.norm(ref_flat, axis=1)
        ref_vec = ref_flat[ref_norms >= np.percentile(ref_norms, 25)].mean(axis=0)
    ref_vec = ref_vec / (np.linalg.norm(ref_vec) + 1e-8)

    sos_voice = signal.butter(3, [80.0, 3400.0], btype="bandpass", fs=sr, output="sos")
    sos_mid = signal.butter(3, [150.0, 3400.0], btype="bandpass", fs=sr, output="sos")
    win, hop, nfft = int(0.030 * sr), int(0.010 * sr), 4096
    lag_lo, lag_hi, fry_lag = int(sr / 400), int(sr / 65), int(sr / 79)

    clean_durs = [len(w) / sr for _, w, stopped in candidates if stopped]
    all_durs = [len(w) / sr for _, w, _ in candidates]
    med_dur = float(np.median(clean_durs if clean_durs else all_durs))

    best_idx, best_score = 0, -1e9
    for idx, (patches_np, wav, stopped) in enumerate(candidates):
        dur = len(wav) / sr
        if len(wav) < win * 4:
            continue

        band = signal.sosfilt(sos_voice, wav).astype(np.float32)
        n_f = (len(band) - win) // hop + 1
        strides = (band.strides[0] * hop, band.strides[0])
        frames = np.lib.stride_tricks.as_strided(band, shape=(n_f, win), strides=strides)
        frms = np.sqrt(np.mean(frames * frames, axis=1))
        p90 = float(np.percentile(frms, 90)) + 1e-8
        voiced = frames[frms > max(0.012, 0.25 * p90)]
        if len(voiced) >= 4:
            v = voiced - voiced.mean(axis=1, keepdims=True)
            spec = np.fft.rfft(v, n=nfft, axis=1)
            ac = np.fft.irfft(spec.real * spec.real + spec.imag * spec.imag, n=nfft, axis=1)
            e0 = ac[:, 0:1] + 1e-8
            r_win = ac[:, lag_lo:lag_hi] / e0
            peaks = r_win.max(axis=1)
            peak_lags = r_win.argmax(axis=1) + lag_lo
            hnr = float(np.median(peaks))
            fry_frac = float(np.mean(peak_lags > fry_lag))
        else:
            hnr, fry_frac = 0.0, 1.0

        mid = signal.sosfilt(sos_mid, wav).astype(np.float32)
        m_frames = np.lib.stride_tricks.as_strided(mid, shape=(n_f, win), strides=(mid.strides[0] * hop, mid.strides[0]))
        mrms = np.sqrt(np.mean(m_frames * m_frames, axis=1))
        inner = mrms[15:-15] if len(mrms) > 40 else mrms
        mp90 = float(np.percentile(inner, 90)) + 1e-8
        quiet = inner[inner <= np.percentile(inner, 35)]
        bleed = float(np.percentile(quiet, 75)) / mp90 if len(quiet) else 0.0
        bleed_pen = max(0.0, bleed - 0.03)

        flat = patches_np.reshape(-1, patches_np.shape[-1]).astype(np.float32)
        norms = np.linalg.norm(flat, axis=1)
        active = flat[norms >= np.percentile(norms, 25)] if len(flat) > 4 else flat
        cand_vec = active.mean(axis=0)
        sim = float(np.dot(cand_vec, ref_vec) / (np.linalg.norm(cand_vec) + 1e-8))

        dur_dev = abs(dur - med_dur) / max(med_dur, 1.0)
        stop_pen = 0.0 if stopped else 3.5

        score = 2.6 * hnr - 2.2 * fry_frac - 3.5 * bleed_pen + 1.6 * sim - 2.2 * dur_dev - stop_pen
        if score > best_score:
            best_score, best_idx = score, idx

    return best_idx


def write_wav(path: Path | str, samples: np.ndarray, rate: int = SAMPLE_RATE, subtype: str = "PCM_16") -> None:
    """Write 48 kHz mono WAV (canonical 16-bit PCM by default for universal WKWebView/WebView2/browser playback)."""
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    clipped = np.clip(np.asarray(samples, dtype=np.float32), -1.0, 1.0)
    if subtype != "PCM_16":
        try:
            import soundfile as sf
            sf.write(str(path), clipped, rate, subtype=subtype)
            return
        except ImportError:
            pass
    pcm = np.round(clipped * 32767.0).astype("<i2")
    with wave.open(str(path), "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(rate)
        w.writeframes(pcm.tobytes())


def detect_backend_detail() -> Tuple[Optional[str], str]:
    """Return ('mlx'|'torch'|None, detail) for the best usable Caramel-2 backend on this host."""
    reasons: List[str] = []
    try:
        import mlx.core as mx
        import mlx.nn as _nn  # noqa: F401
        metal = False
        cuda = False
        try:
            metal = hasattr(mx, "metal") and bool(mx.metal.is_available())
        except Exception as exc:
            reasons.append(f"mlx.metal: {exc}")
        if not metal:
            try:
                cuda = hasattr(mx, "cuda") and bool(mx.cuda.is_available())
            except Exception as exc:
                reasons.append(f"mlx.cuda: {exc}")
        is_apple_silicon = sys.platform == "darwin" and platform.machine().lower() in ("arm64", "aarch64")
        if metal:
            return "mlx", "mlx:metal"
        if cuda:
            return "mlx", "mlx:cuda"
        if is_apple_silicon:
            return "mlx", "mlx"
        reasons.append("mlx: installed but neither Metal nor CUDA is available")
    except Exception as exc:
        reasons.append(f"mlx: {exc}")
    try:
        import torch  # noqa: F401
        import safetensors.torch  # noqa: F401
        dev = "cuda" if torch.cuda.is_available() else (
            "mps" if hasattr(torch.backends, "mps") and torch.backends.mps.is_available() else "cpu"
        )
        return "torch", f"torch:{dev}"
    except Exception as exc:
        reasons.append(f"torch: {exc}")
    return None, "; ".join(reasons)


def detect_backend() -> Optional[str]:
    """Return 'mlx' when MLX is usable on this host, 'torch' when PyTorch is usable, else None."""
    backend, _ = detect_backend_detail()
    return backend


# ---------------------------------------------------------------------------
# Backend 1: MLX (Apple Silicon Metal & Linux MLX-CUDA)
# ---------------------------------------------------------------------------

def _build_mlx_engine(weights_dir: Path):
    import mlx.core as mx
    import mlx.nn as nn

    def _rotate_half(x: mx.array) -> mx.array:
        half = x.shape[-1] // 2
        return mx.concatenate([-x[..., half:], x[..., :half]], axis=-1)

    def _apply_rope(q: mx.array, k: mx.array, cos: mx.array, sin: mx.array):
        dtype = q.dtype
        qf, kf = q.astype(mx.float32), k.astype(mx.float32)
        return ((qf * cos) + (_rotate_half(qf) * sin)).astype(dtype), ((kf * cos) + (_rotate_half(kf) * sin)).astype(dtype)

    class RotaryTable:
        def __init__(self, head_dim: int, theta: float, max_pos: int, orig_max_pos: int,
                     short_factor: List[float], long_factor: List[float], cache_len: int):
            scale = max_pos / orig_max_pos
            factor = math.sqrt(1.0 + math.log(scale) / math.log(orig_max_pos))
            inv_freq = 1.0 / (theta ** (np.arange(0, head_dim, 2, dtype=np.float32) / head_dim))
            ext = np.array(long_factor if max_pos > orig_max_pos else short_factor, dtype=np.float32)
            freqs = np.outer(np.arange(cache_len, dtype=np.float32), 1.0 / ext) * inv_freq
            angles = np.concatenate([freqs, freqs], axis=-1)
            self.cos = mx.array(np.cos(angles) * factor, dtype=mx.float32)
            self.sin = mx.array(np.sin(angles) * factor, dtype=mx.float32)

        def slice(self, length: int, offset: int = 0):
            return self.cos[offset:offset + length], self.sin[offset:offset + length]

        def at(self, pos: mx.array):
            return self.cos[pos][None, None, None, :], self.sin[pos][None, None, None, :]

    class Attention(nn.Module):
        def __init__(self, hidden: int, heads: int, kv_heads: int, head_dim: int):
            super().__init__()
            self.heads = heads
            self.kv_heads = kv_heads
            self.head_dim = head_dim
            self.q_dim = heads * head_dim
            self.kv_dim = kv_heads * head_dim
            self.scale = head_dim ** -0.5
            self.qkv_proj = nn.Linear(hidden, self.q_dim + 2 * self.kv_dim, bias=False)
            self.o_proj = nn.Linear(self.q_dim, hidden, bias=False)

        def __call__(self, x, rope, causal: bool, past_kv=None):
            B, L, _ = x.shape
            q, k, v = mx.split(self.qkv_proj(x), [self.q_dim, self.q_dim + self.kv_dim], axis=-1)
            q = q.reshape(B, L, self.heads, self.head_dim).transpose(0, 2, 1, 3)
            k = k.reshape(B, L, self.kv_heads, self.head_dim).transpose(0, 2, 1, 3)
            v = v.reshape(B, L, self.kv_heads, self.head_dim).transpose(0, 2, 1, 3)
            if rope is not None:
                q, k = _apply_rope(q, k, *rope)
            if past_kv is not None:
                k = mx.concatenate([past_kv[0], k], axis=2)
                v = mx.concatenate([past_kv[1], v], axis=2)
            mask = "causal" if (causal and (L > 1 or past_kv is not None)) else None
            out = mx.fast.scaled_dot_product_attention(q, k, v, scale=self.scale, mask=mask)
            return self.o_proj(out.transpose(0, 2, 1, 3).reshape(B, L, self.q_dim)), (k, v)

        def step(self, x, rope, kc, vc, pos, mask):
            B = x.shape[0]
            q, k, v = mx.split(self.qkv_proj(x), [self.q_dim, self.q_dim + self.kv_dim], axis=-1)
            q = q.reshape(B, 1, self.heads, self.head_dim).transpose(0, 2, 1, 3)
            k = k.reshape(B, 1, self.kv_heads, self.head_dim).transpose(0, 2, 1, 3)
            v = v.reshape(B, 1, self.kv_heads, self.head_dim).transpose(0, 2, 1, 3)
            if rope is not None:
                q, k = _apply_rope(q, k, *rope)
            idx = mx.arange(kc.shape[2], dtype=mx.int32)[None, None, :, None]
            w = idx == pos
            kc = mx.where(w, k, kc)
            vc = mx.where(w, v, vc)
            out = mx.fast.scaled_dot_product_attention(q, kc, vc, scale=self.scale, mask=mask)
            return self.o_proj(out.transpose(0, 2, 1, 3).reshape(B, 1, self.q_dim)), kc, vc

    class SwiGLU(nn.Module):
        def __init__(self, hidden: int, intermediate: int):
            super().__init__()
            self.intermediate = intermediate
            self.gate_up_proj = nn.Linear(hidden, 2 * intermediate, bias=False)
            self.down_proj = nn.Linear(intermediate, hidden, bias=False)

        def __call__(self, x):
            g, u = mx.split(self.gate_up_proj(x), [self.intermediate], axis=-1)
            return self.down_proj(nn.silu(g) * u)

    class TransformerBlock(nn.Module):
        def __init__(self, hidden: int, intermediate: int, heads: int, kv_heads: int, head_dim: int, eps: float):
            super().__init__()
            self.self_attn = Attention(hidden, heads, kv_heads, head_dim)
            self.mlp = SwiGLU(hidden, intermediate)
            self.input_layernorm = nn.RMSNorm(hidden, eps=eps)
            self.post_attention_layernorm = nn.RMSNorm(hidden, eps=eps)

        def __call__(self, x, rope, causal: bool, past_kv=None):
            h, kv = self.self_attn(self.input_layernorm(x), rope, causal, past_kv)
            x = x + h
            return x + self.mlp(self.post_attention_layernorm(x)), kv

        def step(self, x, rope, kc, vc, pos, mask):
            h, kc, vc = self.self_attn.step(self.input_layernorm(x), rope, kc, vc, pos, mask)
            x = x + h
            return x + self.mlp(self.post_attention_layernorm(x)), kc, vc

    class TransformerStack(nn.Module):
        def __init__(self, hidden: int, intermediate: int, layers: int, heads: int, kv_heads: int,
                     head_dim: int, eps: float, vocab_size: int = 0, rope=None):
            super().__init__()
            if vocab_size > 0:
                self.embed_tokens = nn.Embedding(vocab_size, hidden)
            self.layers = [TransformerBlock(hidden, intermediate, heads, kv_heads, head_dim, eps) for _ in range(layers)]
            self.norm = nn.RMSNorm(hidden, eps=eps)
            self._rope = rope

        def __call__(self, x, causal: bool = True, past_kvs=None, pos_offset: int = 0):
            rope = self._rope.slice(x.shape[1], pos_offset) if self._rope is not None else None
            kvs = []
            for i, layer in enumerate(self.layers):
                past = (past_kvs[0][i], past_kvs[1][i]) if past_kvs is not None else None
                x, kv = layer(x, rope, causal, past)
                kvs.append(kv)
            return self.norm(x), kvs

        def step(self, x, kcs, vcs, pos, mask):
            rope = self._rope.at(pos) if self._rope is not None else None
            nks, nvs = [], []
            for i, layer in enumerate(self.layers):
                x, kc, vc = layer.step(x, rope, kcs[i], vcs[i], pos, mask)
                nks.append(kc)
                nvs.append(vc)
            return self.norm(x), nks, nvs

    class BottleneckQuantizer(nn.Module):
        def __init__(self, dim: int, latent_dim: int, scale: int):
            super().__init__()
            self.scale = float(scale)
            self.in_proj = nn.Linear(dim, latent_dim, bias=True)
            self.out_proj = nn.Linear(latent_dim, dim, bias=True)

        def __call__(self, x):
            h = mx.tanh(self.in_proj(x))
            return self.out_proj(mx.round(h * self.scale) / self.scale)

    class PatchEncoder(nn.Module):
        def __init__(self, cfg: dict, kv_heads: int, eps: float, rope, feat_dim: int):
            super().__init__()
            h = cfg["hidden_size"]
            self.special_token = mx.zeros((1, 1, 1, h), dtype=mx.bfloat16)
            self.in_proj = nn.Linear(feat_dim, h, bias=True)
            self.encoder = TransformerStack(h, cfg["intermediate_size"], cfg["num_layers"],
                                            cfg["num_heads"], kv_heads, cfg["head_dim"], eps, rope=rope)

        def __call__(self, x):
            B, T, P, _ = x.shape
            h = self.in_proj(x)
            cls = mx.broadcast_to(self.special_token.astype(h.dtype), (B, T, 1, h.shape[-1]))
            out, _ = self.encoder(mx.concatenate([cls, h], axis=2).reshape(B * T, P + 1, h.shape[-1]), causal=False)
            return out[:, 0, :].reshape(B, T, -1)

    class TimeMLP(nn.Module):
        def __init__(self, dim: int):
            super().__init__()
            self.linear_1 = nn.Linear(dim, dim, bias=True)
            self.linear_2 = nn.Linear(dim, dim, bias=True)

        def __call__(self, x):
            return self.linear_2(nn.silu(self.linear_1(x)))

    class FlowEstimator(nn.Module):
        def __init__(self, cfg: dict, kv_heads: int, eps: float, rope, feat_dim: int):
            super().__init__()
            h = cfg["hidden_size"]
            self.hidden = h
            self.in_proj = nn.Linear(feat_dim, h, bias=True)
            self.cond_proj = nn.Linear(feat_dim, h, bias=True)
            self.out_proj = nn.Linear(h, feat_dim, bias=True)
            self.time_mlp = TimeMLP(h)
            self.delta_time_mlp = TimeMLP(h)
            self.decoder = TransformerStack(h, cfg["intermediate_size"], cfg["num_layers"],
                                            cfg["num_heads"], kv_heads, cfg["head_dim"], eps, rope=rope)

        def _sin_emb(self, val: float):
            half = self.hidden // 2
            freq = np.exp(np.arange(half, dtype=np.float32) * -(math.log(10000.0) / (half - 1)))
            ang = 1000.0 * float(val) * freq
            return mx.array(np.concatenate([np.sin(ang), np.cos(ang)])[None, :], dtype=mx.bfloat16)

        def time_table(self, t_span: np.ndarray):
            dt0 = self.delta_time_mlp(self._sin_emb(0.0))
            table = mx.stack([self.time_mlp(self._sin_emb(float(t))) + dt0 for t in t_span[:-1]], axis=0)[:, :, None, :]
            mx.eval(table)
            return table

        def velocity(self, x, both_mu, t_emb, both_cond):
            xp = self.in_proj(x)
            seq = mx.concatenate([both_mu, mx.broadcast_to(t_emb, (both_mu.shape[0], 1, self.hidden)), both_cond,
                                  mx.concatenate([xp, xp], axis=0)], axis=1)
            hidden, _ = self.decoder(seq, causal=False)
            return self.out_proj(hidden[:, both_cond.shape[1] + both_mu.shape[1] + 1:, :])

    class CaramelAcousticModel(nn.Module):
        def __init__(self, cfg: dict):
            super().__init__()
            b = cfg["backbone"]
            lm_rope = RotaryTable(b["head_dim"], b["rope_theta"], b["max_pos"], b["rope_orig_max_pos"],
                                  b["rope_short_factor"], b["rope_long_factor"], cfg["max_length"])
            local_rope = RotaryTable(cfg["flow"]["head_dim"], b["rope_theta"], b["max_pos"], b["rope_orig_max_pos"],
                                     b["rope_short_factor"], b["rope_long_factor"], 64)
            self.base_lm = TransformerStack(b["hidden_size"], b["intermediate_size"], b["num_layers"],
                                            b["num_heads"], b["num_kv_heads"], b["head_dim"], b["rms_eps"],
                                            vocab_size=b["vocab_size"], rope=lm_rope)
            self.residual_lm = TransformerStack(b["hidden_size"], b["intermediate_size"], b["residual_layers"],
                                                b["num_heads"], b["num_kv_heads"], b["head_dim"], b["rms_eps"],
                                                rope=None if b["residual_no_rope"] else lm_rope)
            self.feat_encoder = PatchEncoder(cfg["encoder"], b["num_kv_heads"], b["rms_eps"], local_rope, cfg["feat_dim"])
            self.estimator = FlowEstimator(cfg["flow"], b["num_kv_heads"], b["rms_eps"], local_rope, cfg["feat_dim"])
            self.fsq_layer = BottleneckQuantizer(b["hidden_size"], cfg["fsq_dim"], cfg["fsq_scale"])
            self.enc_to_lm_proj = nn.Linear(cfg["encoder"]["hidden_size"], b["hidden_size"], bias=True)
            self.lm_to_dit_proj = nn.Linear(b["hidden_size"], cfg["flow"]["hidden_size"], bias=True)
            self.res_to_dit_proj = nn.Linear(b["hidden_size"], cfg["flow"]["hidden_size"], bias=True)
            self.fusion_concat_proj = nn.Linear(b["hidden_size"] * 2, b["hidden_size"], bias=True)
            self.stop_proj = nn.Linear(b["hidden_size"], b["hidden_size"], bias=True)
            self.stop_head = nn.Linear(b["hidden_size"], 2, bias=False)

        def load_checkpoint(self, path: Path) -> None:
            raw = mx.load(str(path))
            renamed = {(k[len("feat_decoder."):] if k.startswith("feat_decoder.estimator.") else k): v.astype(mx.bfloat16)
                       for k, v in raw.items()}
            fused, consumed = {}, set()
            for k in list(renamed.keys()):
                if k in consumed:
                    continue
                if k.endswith(".self_attn.q_proj.weight"):
                    pre = k[:-len("q_proj.weight")]
                    qk, kk, vk = pre + "q_proj.weight", pre + "k_proj.weight", pre + "v_proj.weight"
                    fused[pre + "qkv_proj.weight"] = mx.concatenate([renamed[qk], renamed[kk], renamed[vk]], axis=0)
                    consumed.update((qk, kk, vk))
                elif k.endswith(".mlp.gate_proj.weight"):
                    pre = k[:-len("gate_proj.weight")]
                    gk, uk = pre + "gate_proj.weight", pre + "up_proj.weight"
                    fused[pre + "gate_up_proj.weight"] = mx.concatenate([renamed[gk], renamed[uk]], axis=0)
                    consumed.update((gk, uk))
                elif not k.endswith((".self_attn.k_proj.weight", ".self_attn.v_proj.weight", ".mlp.up_proj.weight")):
                    fused[k] = renamed[k]
            self.load_weights(list(fused.items()), strict=True)
            mx.eval(self.parameters())

    def _snake(x, a):
        s = mx.sin(a * x)
        return x + (1.0 / (a + 1e-9)) * (s * s)

    def _cconv(x, w, b, pad: int, dil: int = 1, groups: int = 1):
        if pad > 0:
            x = mx.pad(x, [(0, 0), (pad, 0), (0, 0)])
        return mx.conv1d(x, w, stride=1, padding=0, dilation=dil, groups=groups) + b

    class CaramelVocoder:
        def __init__(self, path: Path, rates: List[int]):
            sd = {k: v.astype(mx.float32) for k, v in mx.load(str(path)).items()}
            self.rates = rates
            self.in0_w, self.in0_b, self.in0_g = sd["in0.w"], sd["in0.b"], int(sd["in0.w"].shape[0])
            self.in1_w, self.in1_b = sd["in1.w"], sd["in1.b"]
            self.blocks = []
            for bi, stride in enumerate(rates):
                bp = f"b{bi}"
                pad = math.ceil(stride / 2)
                rus = []
                for ri, dil in enumerate((1, 3, 9)):
                    rp = f"{bp}.r{ri}"
                    rus.append((sd[f"{rp}.a0"], sd[f"{rp}.w1"], sd[f"{rp}.b1"], int(sd[f"{rp}.w1"].shape[0]),
                                dil, 6 * dil, sd[f"{rp}.a2"], sd[f"{rp}.w3"], sd[f"{rp}.b3"]))
                self.blocks.append((sd[f"{bp}.sr_scale"], sd[f"{bp}.sr_bias"], sd[f"{bp}.up_a"],
                                    sd[f"{bp}.up_w"], sd[f"{bp}.up_b"], stride, pad * 2 - (stride % 2), rus))
            self.out_a, self.out_w, self.out_b = sd["out.a"], sd["out.w"], sd["out.b"]
            mx.eval(*sd.values())

        def decode(self, latents, state: Optional[dict] = None) -> np.ndarray:
            def causal(key, x, w, b, pad, groups=1, dil=1):
                if state is not None:
                    if key in state:
                        x = mx.concatenate([state[key], x], axis=1)
                    else:
                        x = mx.pad(x, [(0, 0), (pad, 0), (0, 0)])
                    state[key] = x[:, -pad:, :]
                    pad = 0
                return _cconv(x, w, b, pad=pad, dil=dil, groups=groups)

            x = causal("in", latents.astype(mx.float32), self.in0_w, self.in0_b, 6, self.in0_g)
            x = _cconv(x, self.in1_w, self.in1_b, pad=0)
            for i, (sr_s, sr_b, up_a, up_w, up_b, stride, trim, rus) in enumerate(self.blocks):
                x = _snake(x * sr_s + sr_b, up_a)
                x = mx.conv_transpose1d(x, up_w, stride=stride, padding=0)
                if state is not None and trim:
                    tail = x[:, -trim:, :]
                    x = x[:, :-trim, :]
                    if i in state:
                        x = mx.concatenate([x[:, :trim, :] + state[i], x[:, trim:, :]], axis=1)
                    state[i] = tail
                elif trim:
                    x = x[:, :-trim, :]
                x = x + up_b
                for j, (a0, w1, b1, g1, dil, pad, a2, w3, b3) in enumerate(rus):
                    y = causal((i, j), _snake(x, a0), w1, b1, pad, g1, dil)
                    x = x + _cconv(_snake(y, a2), w3, b3, pad=0)
                if state is None:
                    mx.eval(x)
            x = mx.tanh(causal("out", _snake(x, self.out_a), self.out_w, self.out_b, 6))
            mx.eval(x, state or {})
            return np.array(x[0, :, 0], dtype=np.float32)

    class _MlxBackend:
        backend_name = "mlx"

        def __init__(self, wdir: Path):
            if sys.platform == "darwin":
                if hasattr(mx, "set_memory_limit"):
                    mx.set_memory_limit(6 * 1024**3)
                if hasattr(mx, "set_cache_limit"):
                    mx.set_cache_limit(256 * 1024**2)
            self.cfg = json.loads((wdir / "config.json").read_text(encoding="utf-8"))
            self.patch_size = int(self.cfg["patch_size"])
            self.feat_dim = int(self.cfg["feat_dim"])
            self.max_length = int(self.cfg["max_length"])
            self.tokenizer = CaramelTokenizer(wdir / "tokenizer.json")
            raw_voices = mx.load(str(wdir / "voices.safetensors"))
            self.voices: Dict[str, Dict[str, object]] = {
                v: {
                    "bk": raw_voices[f"{v}.bk"].astype(mx.bfloat16),
                    "bv": raw_voices[f"{v}.bv"].astype(mx.bfloat16),
                    "rk": raw_voices[f"{v}.rk"].astype(mx.bfloat16),
                    "rv": raw_voices[f"{v}.rv"].astype(mx.bfloat16),
                    "vec": np.array(raw_voices[f"{v}.vec"], dtype=np.float32),
                }
                for v in VOICES if f"{v}.bk" in raw_voices
            }
            self.model = CaramelAcousticModel(self.cfg)
            self.model.load_checkpoint(wdir / "model.safetensors")
            self.vocoder = CaramelVocoder(wdir / "vocoder.safetensors", self.cfg["vocoder_rates"])
            self._flow_steps: Dict[int, object] = {}
            self._ar_steps: Dict[Tuple[int, int], object] = {}
            self._sched_cache: Dict[Tuple[int, str], tuple] = {}

        def _get_schedule(self, n_steps: int, schedule: str):
            key = (n_steps, schedule)
            if key not in self._sched_cache:
                t_span, w_np, zero = _guidance_schedule(n_steps, schedule)
                dts = mx.array(t_span[:-1] - t_span[1:], dtype=mx.float32)
                ws = mx.array(w_np, dtype=mx.float32)
                t_embs = self.model.estimator.time_table(t_span)
                mx.eval(dts, ws, t_embs)
                self._sched_cache[key] = (dts, ws, t_embs, zero)
            return self._sched_cache[key]

        def _get_flow_step(self, batch_size: int = 1):
            if batch_size not in self._flow_steps:
                est, b = self.model.estimator, int(batch_size)

                def step(x, both_mu, t_emb, both_cond, w_s, dt_s):
                    vel = est.velocity(x, both_mu, t_emb, both_cond)
                    pos_v, neg_v = vel[:b], vel[b:]
                    pf, nf = pos_v.astype(mx.float32).reshape(b, -1), neg_v.astype(mx.float32).reshape(b, -1)
                    st = mx.sum(pf * nf, axis=1, keepdims=True) / (mx.sum(nf * nf, axis=1, keepdims=True) + 1e-8)
                    base = neg_v * st.reshape(b, 1, 1).astype(pos_v.dtype)
                    guided = base + (w_s * (pos_v - base).astype(mx.float32)).astype(pos_v.dtype)
                    return x - dt_s.astype(x.dtype) * guided

                self._flow_steps[batch_size] = mx.compile(step)
            return self._flow_steps[batch_size]

        def _get_ar_step(self, cache_len: int, batch_size: int = 1):
            key = (cache_len, batch_size)
            if key not in self._ar_steps:
                m = self.model
                nb, nr = len(m.base_lm.layers), len(m.residual_lm.layers)

                def step(lm_h, pred_feat, pos, *caches):
                    bk, bv = list(caches[:nb]), list(caches[nb:2 * nb])
                    rk, rv = list(caches[2 * nb:2 * nb + nr]), list(caches[2 * nb + nr:])
                    stop = mx.argmax(m.stop_head(nn.silu(m.stop_proj(lm_h))), axis=-1)
                    emb = m.enc_to_lm_proj(m.feat_encoder(pred_feat[:, None, :, :]))
                    idx = mx.arange(cache_len, dtype=mx.int32)
                    mask = mx.where(idx <= pos, mx.array(0.0, dtype=mx.bfloat16),
                                    mx.array(-1e9, dtype=mx.bfloat16))[None, None, None, :]
                    nlm, nbk, nbv = m.base_lm.step(emb, bk, bv, pos, mask)
                    nlm_q = m.fsq_layer(nlm)
                    rin = m.fusion_concat_proj(mx.concatenate([nlm_q, emb], axis=-1))
                    nres, nrk, nrv = m.residual_lm.step(rin, rk, rv, pos, mask)
                    return (stop, nlm_q[:, 0, :], nres[:, 0, :], *nbk, *nbv, *nrk, *nrv)

                self._ar_steps[key] = mx.compile(step)
            return self._ar_steps[key]

        def _prepare_prefix(self, text: str, voice: str, style: str, schedule: str):
            prompt_text = f"({STYLES[style]}){text}" if STYLES[style] else text
            text_ids = self.tokenizer.encode(prompt_text) + [AUDIO_START_ID]
            v = self.voices[voice]
            ref_prefix_len = int(v["bk"].shape[3])
            prefix_len = ref_prefix_len + len(text_ids)
            cap = min(4096, 6 * (len(text_ids) - 1) + 10)
            cache_len = 512
            while cache_len < prefix_len + cap + 4:
                cache_len *= 2
            cache_len = min(cache_len, self.max_length)
            cap = min(cap, max(1, cache_len - prefix_len - 1))

            m = self.model
            tok_mx = mx.array(np.array(text_ids, dtype=np.int32)[None, :], dtype=mx.int32)
            text_emb = m.base_lm.embed_tokens(tok_mx)
            enc_out, base_kvs = m.base_lm(text_emb, causal=True, past_kvs=(v["bk"], v["bv"]), pos_offset=ref_prefix_len)
            lm_h = enc_out[:, -1, :]

            res_in = m.fusion_concat_proj(mx.concatenate([enc_out, mx.zeros_like(enc_out)], axis=-1))
            res_out, res_kvs = m.residual_lm(res_in, causal=True, past_kvs=(v["rk"], v["rv"]), pos_offset=ref_prefix_len)
            res_h = res_out[:, -1, :]

            pad = cache_len - prefix_len
            caches = (
                *[mx.pad(kv[0], [(0, 0), (0, 0), (0, pad), (0, 0)]) for kv in base_kvs],
                *[mx.pad(kv[1], [(0, 0), (0, 0), (0, pad), (0, 0)]) for kv in base_kvs],
                *[mx.pad(kv[0], [(0, 0), (0, 0), (0, pad), (0, 0)]) for kv in res_kvs],
                *[mx.pad(kv[1], [(0, 0), (0, 0), (0, pad), (0, 0)]) for kv in res_kvs],
            )
            prefix_cond = mx.zeros((1, self.patch_size, self.feat_dim), dtype=mx.bfloat16)
            return lm_h, res_h, prefix_cond, caches, prefix_len, cap, cache_len

        def _patches(self, text: str, voice: str, seed: int, steps: int, style: str, schedule: str):
            lm_h, res_h, prefix_cond, caches, prefix_len, cap, cache_len = self._prepare_prefix(text, voice, style, schedule)
            m = self.model
            mx.random.seed(int(seed))
            dts, ws, t_embs, zero = self._get_schedule(steps, schedule)
            flow_step = self._get_flow_step(1)
            ar_step = self._get_ar_step(cache_len, 1)
            noise = mx.random.normal((cap, 1, self.patch_size, self.feat_dim), dtype=mx.bfloat16)
            mx.eval(lm_h, res_h, prefix_cond, noise, *caches)

            for i in range(cap):
                mu = mx.concatenate([m.lm_to_dit_proj(lm_h), m.res_to_dit_proj(res_h)], axis=-1).reshape(1, 2, -1)
                both_mu = mx.concatenate([mu, mx.zeros_like(mu)], axis=0)
                cp = m.estimator.cond_proj(prefix_cond)
                both_cond = mx.concatenate([cp, cp], axis=0)
                x = noise[i]
                for j in range(zero, steps):
                    x = flow_step(x, both_mu, t_embs[j], both_cond, ws[j], dts[j])
                pred = x
                out = ar_step(lm_h, pred, mx.array(prefix_len + i, dtype=mx.int32), *caches)
                stop, lm_h, res_h, caches = out[0], out[1], out[2], out[3:]
                prefix_cond = pred
                mx.eval(stop, pred, lm_h, res_h, *caches)
                yield pred
                if i > 2 and int(stop[0].item()) == 1:
                    break

        def synthesize_single(self, text: str, voice: str, seed: int, steps: int, style: str,
                              schedule: str, best_of: int) -> np.ndarray:
            b = max(1, min(4, int(best_of)))
            if b == 1:
                seq = list(self._patches(text, voice, seed, steps, style, schedule))
                raw_cands = [(mx.concatenate(seq, axis=1), True)]
            else:
                lm_h, res_h, prefix_cond, caches, prefix_len, cap, cache_len = self._prepare_prefix(text, voice, style, schedule)
                m = self.model
                lm_h = mx.repeat(lm_h, b, axis=0)
                res_h = mx.repeat(res_h, b, axis=0)
                prefix_cond = mx.repeat(prefix_cond, b, axis=0)
                caches = tuple(mx.repeat(c, b, axis=0) for c in caches)
                noises = []
                for k in range(b):
                    mx.random.seed(int(seed) + k)
                    noises.append(mx.random.normal((cap, 1, self.patch_size, self.feat_dim), dtype=mx.bfloat16))
                noise = mx.concatenate(noises, axis=1)
                dts, ws, t_embs, zero = self._get_schedule(steps, schedule)
                flow_step = self._get_flow_step(b)
                ar_step = self._get_ar_step(cache_len, b)
                mx.eval(lm_h, res_h, prefix_cond, noise, *caches)

                seqs = [[] for _ in range(b)]
                done = [False] * b
                finish_lens = []
                runaway_cap = cap
                for i in range(cap):
                    mu = mx.concatenate([m.lm_to_dit_proj(lm_h), m.res_to_dit_proj(res_h)], axis=-1).reshape(b, 2, -1)
                    both_mu = mx.concatenate([mu, mx.zeros_like(mu)], axis=0)
                    cp = m.estimator.cond_proj(prefix_cond)
                    both_cond = mx.concatenate([cp, cp], axis=0)
                    x = noise[i]
                    for j in range(zero, steps):
                        x = flow_step(x, both_mu, t_embs[j], both_cond, ws[j], dts[j])
                    pred = x
                    out = ar_step(lm_h, pred, mx.array(prefix_len + i, dtype=mx.int32), *caches)
                    stop, lm_h, res_h, caches = out[0], out[1], out[2], out[3:]
                    prefix_cond = pred
                    mx.eval(stop, pred, lm_h, res_h, *caches)
                    stops = stop.tolist()
                    for k in range(b):
                        if not done[k]:
                            seqs[k].append(pred[k:k + 1])
                            if i > 2 and int(stops[k]) == 1:
                                done[k] = True
                                finish_lens.append(i + 1)
                    if all(done):
                        break
                    if len(finish_lens) >= (b + 1) // 2:
                        runaway_cap = min(cap, int(np.median(finish_lens) * 1.35) + 4)
                    if i + 1 >= runaway_cap:
                        break
                raw_cands = [(mx.concatenate(seqs[k], axis=1), done[k]) for k in range(b)]

            decoded = []
            for patches_mx, stopped in raw_cands:
                wav = self.vocoder.decode(patches_mx)
                decoded.append((np.array(patches_mx.astype(mx.float32), dtype=np.float32), wav, stopped))
            best_idx = _score_candidates(decoded, self.voices[voice]["vec"], SAMPLE_RATE)
            wav = decoded[best_idx][1]
            mx.clear_cache()
            return wav

        def stream_single(self, text: str, voice: str, seed: int, steps: int, style: str, schedule: str) -> Iterator[np.ndarray]:
            state: dict = {}
            pending = []
            for patch in self._patches(text, voice, seed, steps, style, schedule):
                pending.append(patch)
                if len(pending) == 2:
                    yield self.vocoder.decode(mx.concatenate(pending, axis=1), state)
                    pending.clear()
            if pending:
                yield self.vocoder.decode(pending[0], state)

    return _MlxBackend(weights_dir)


# ---------------------------------------------------------------------------
# Backend 2: PyTorch (CUDA / MPS / CPU — Windows, Linux, Intel Mac)
# ---------------------------------------------------------------------------

def _build_torch_engine(weights_dir: Path, device_name: Optional[str] = None):
    import torch
    import torch.nn as nn
    import torch.nn.functional as F
    from safetensors.torch import load_file as st_load

    if device_name:
        device = torch.device(device_name)
    elif torch.cuda.is_available():
        device = torch.device("cuda")
    elif hasattr(torch.backends, "mps") and torch.backends.mps.is_available():
        device = torch.device("mps")
    else:
        device = torch.device("cpu")

    # bfloat16 on CUDA/MPS; float32 on CPU for clean numeric & operator support
    dtype = torch.bfloat16 if device.type in ("cuda", "mps") else torch.float32

    def _rotate_half(x: torch.Tensor) -> torch.Tensor:
        half = x.shape[-1] // 2
        return torch.cat([-x[..., half:], x[..., :half]], dim=-1)

    def _apply_rope(q: torch.Tensor, k: torch.Tensor, cos: torch.Tensor, sin: torch.Tensor):
        orig = q.dtype
        qf, kf = q.float(), k.float()
        return ((qf * cos) + (_rotate_half(qf) * sin)).to(orig), ((kf * cos) + (_rotate_half(kf) * sin)).to(orig)

    class RMSNorm(nn.Module):
        def __init__(self, hidden: int, eps: float):
            super().__init__()
            self.eps = eps
            self.weight = nn.Parameter(torch.ones(hidden))

        def forward(self, x: torch.Tensor) -> torch.Tensor:
            xf = x.float()
            out = xf * torch.rsqrt(xf.pow(2).mean(dim=-1, keepdim=True) + self.eps)
            return out.to(x.dtype) * self.weight

    class RotaryTable:
        def __init__(self, head_dim: int, theta: float, max_pos: int, orig_max_pos: int,
                     short_factor: List[float], long_factor: List[float], cache_len: int):
            scale = max_pos / orig_max_pos
            factor = math.sqrt(1.0 + math.log(scale) / math.log(orig_max_pos))
            inv_freq = 1.0 / (theta ** (np.arange(0, head_dim, 2, dtype=np.float32) / head_dim))
            ext = np.array(long_factor if max_pos > orig_max_pos else short_factor, dtype=np.float32)
            freqs = np.outer(np.arange(cache_len, dtype=np.float32), 1.0 / ext) * inv_freq
            angles = np.concatenate([freqs, freqs], axis=-1)
            self.cos = torch.from_numpy(np.cos(angles) * factor).to(device=device, dtype=torch.float32)
            self.sin = torch.from_numpy(np.sin(angles) * factor).to(device=device, dtype=torch.float32)

        def slice(self, length: int, offset: int = 0):
            return self.cos[offset:offset + length], self.sin[offset:offset + length]

        def at(self, pos: int):
            return self.cos[pos][None, None, None, :], self.sin[pos][None, None, None, :]

    class Attention(nn.Module):
        def __init__(self, hidden: int, heads: int, kv_heads: int, head_dim: int):
            super().__init__()
            self.heads = heads
            self.kv_heads = kv_heads
            self.head_dim = head_dim
            self.q_dim = heads * head_dim
            self.kv_dim = kv_heads * head_dim
            self.repeat_kv = heads // kv_heads
            self.qkv_proj = nn.Linear(hidden, self.q_dim + 2 * self.kv_dim, bias=False)
            self.o_proj = nn.Linear(self.q_dim, hidden, bias=False)

        def _expand_kv(self, k: torch.Tensor, v: torch.Tensor):
            if self.repeat_kv == 1:
                return k, v
            return k.repeat_interleave(self.repeat_kv, dim=1), v.repeat_interleave(self.repeat_kv, dim=1)

        def forward(self, x: torch.Tensor, rope, causal: bool, past_kv=None):
            B, L, _ = x.shape
            q, k, v = self.qkv_proj(x).split([self.q_dim, self.kv_dim, self.kv_dim], dim=-1)
            q = q.view(B, L, self.heads, self.head_dim).transpose(1, 2)
            k = k.view(B, L, self.kv_heads, self.head_dim).transpose(1, 2)
            v = v.view(B, L, self.kv_heads, self.head_dim).transpose(1, 2)
            if rope is not None:
                q, k = _apply_rope(q, k, *rope)
            if past_kv is not None:
                k = torch.cat([past_kv[0], k], dim=2)
                v = torch.cat([past_kv[1], v], dim=2)
            ke, ve = self._expand_kv(k, v)
            if causal and (L > 1 or past_kv is not None):
                if past_kv is None:
                    out = F.scaled_dot_product_attention(q, ke, ve, is_causal=True)
                else:
                    # Bottom-right causal mask matching prefix + L new query tokens
                    k_len = ke.shape[2]
                    past_len = k_len - L
                    q_idx = torch.arange(L, device=x.device)[:, None] + past_len
                    k_idx = torch.arange(k_len, device=x.device)[None, :]
                    mask = torch.where(k_idx <= q_idx, 0.0, float("-inf")).to(q.dtype)[None, None, :, :]
                    out = F.scaled_dot_product_attention(q, ke, ve, attn_mask=mask)
            else:
                out = F.scaled_dot_product_attention(q, ke, ve, is_causal=False)
            return self.o_proj(out.transpose(1, 2).reshape(B, L, self.q_dim)), (k, v)

        def step(self, x: torch.Tensor, rope, kc: torch.Tensor, vc: torch.Tensor, pos: int, mask: torch.Tensor):
            B = x.shape[0]
            q, k, v = self.qkv_proj(x).split([self.q_dim, self.kv_dim, self.kv_dim], dim=-1)
            q = q.view(B, 1, self.heads, self.head_dim).transpose(1, 2)
            k = k.view(B, 1, self.kv_heads, self.head_dim).transpose(1, 2)
            v = v.view(B, 1, self.kv_heads, self.head_dim).transpose(1, 2)
            if rope is not None:
                q, k = _apply_rope(q, k, *rope)
            kc[:, :, pos:pos + 1, :] = k
            vc[:, :, pos:pos + 1, :] = v
            ke, ve = self._expand_kv(kc[:, :, :pos + 1, :], vc[:, :, :pos + 1, :])
            out = F.scaled_dot_product_attention(q, ke, ve, is_causal=False)
            return self.o_proj(out.transpose(1, 2).reshape(B, 1, self.q_dim)), kc, vc

    class SwiGLU(nn.Module):
        def __init__(self, hidden: int, intermediate: int):
            super().__init__()
            self.intermediate = intermediate
            self.gate_up_proj = nn.Linear(hidden, 2 * intermediate, bias=False)
            self.down_proj = nn.Linear(intermediate, hidden, bias=False)

        def forward(self, x: torch.Tensor) -> torch.Tensor:
            g, u = self.gate_up_proj(x).split([self.intermediate, self.intermediate], dim=-1)
            return self.down_proj(F.silu(g) * u)

    class TransformerBlock(nn.Module):
        def __init__(self, hidden: int, intermediate: int, heads: int, kv_heads: int, head_dim: int, eps: float):
            super().__init__()
            self.self_attn = Attention(hidden, heads, kv_heads, head_dim)
            self.mlp = SwiGLU(hidden, intermediate)
            self.input_layernorm = RMSNorm(hidden, eps=eps)
            self.post_attention_layernorm = RMSNorm(hidden, eps=eps)

        def forward(self, x, rope, causal: bool, past_kv=None):
            h, kv = self.self_attn(self.input_layernorm(x), rope, causal, past_kv)
            x = x + h
            return x + self.mlp(self.post_attention_layernorm(x)), kv

        def step(self, x, rope, kc, vc, pos: int, mask: torch.Tensor):
            h, kc, vc = self.self_attn.step(self.input_layernorm(x), rope, kc, vc, pos, mask)
            x = x + h
            return x + self.mlp(self.post_attention_layernorm(x)), kc, vc

    class TransformerStack(nn.Module):
        def __init__(self, hidden: int, intermediate: int, layers: int, heads: int, kv_heads: int,
                     head_dim: int, eps: float, vocab_size: int = 0, rope=None):
            super().__init__()
            if vocab_size > 0:
                self.embed_tokens = nn.Embedding(vocab_size, hidden)
            self.layers = nn.ModuleList(
                [TransformerBlock(hidden, intermediate, heads, kv_heads, head_dim, eps) for _ in range(layers)]
            )
            self.norm = RMSNorm(hidden, eps=eps)
            self._rope = rope

        def forward(self, x, causal: bool = True, past_kvs=None, pos_offset: int = 0):
            rope = self._rope.slice(x.shape[1], pos_offset) if self._rope is not None else None
            kvs = []
            for i, layer in enumerate(self.layers):
                past = (past_kvs[0][i], past_kvs[1][i]) if past_kvs is not None else None
                x, kv = layer(x, rope, causal, past)
                kvs.append(kv)
            return self.norm(x), kvs

        def step(self, x, kcs, vcs, pos: int, mask: torch.Tensor):
            rope = self._rope.at(pos) if self._rope is not None else None
            nks, nvs = [], []
            for i, layer in enumerate(self.layers):
                x, kc, vc = layer.step(x, rope, kcs[i], vcs[i], pos, mask)
                nks.append(kc)
                nvs.append(vc)
            return self.norm(x), nks, nvs

    class BottleneckQuantizer(nn.Module):
        def __init__(self, dim: int, latent_dim: int, scale: int):
            super().__init__()
            self.scale = float(scale)
            self.in_proj = nn.Linear(dim, latent_dim, bias=True)
            self.out_proj = nn.Linear(latent_dim, dim, bias=True)

        def forward(self, x: torch.Tensor) -> torch.Tensor:
            h = torch.tanh(self.in_proj(x))
            return self.out_proj(torch.round(h * self.scale) / self.scale)

    class PatchEncoder(nn.Module):
        def __init__(self, cfg: dict, kv_heads: int, eps: float, rope, feat_dim: int):
            super().__init__()
            h = cfg["hidden_size"]
            self.special_token = nn.Parameter(torch.zeros(1, 1, 1, h), requires_grad=False)
            self.in_proj = nn.Linear(feat_dim, h, bias=True)
            self.encoder = TransformerStack(h, cfg["intermediate_size"], cfg["num_layers"],
                                            cfg["num_heads"], kv_heads, cfg["head_dim"], eps, rope=rope)

        def forward(self, x: torch.Tensor) -> torch.Tensor:
            B, T, P, _ = x.shape
            h = self.in_proj(x)
            cls = self.special_token.to(h.dtype).expand(B, T, 1, h.shape[-1])
            out, _ = self.encoder(torch.cat([cls, h], dim=2).reshape(B * T, P + 1, h.shape[-1]), causal=False)
            return out[:, 0, :].reshape(B, T, -1)

    class TimeMLP(nn.Module):
        def __init__(self, dim: int):
            super().__init__()
            self.linear_1 = nn.Linear(dim, dim, bias=True)
            self.linear_2 = nn.Linear(dim, dim, bias=True)

        def forward(self, x: torch.Tensor) -> torch.Tensor:
            return self.linear_2(F.silu(self.linear_1(x)))

    class FlowEstimator(nn.Module):
        def __init__(self, cfg: dict, kv_heads: int, eps: float, rope, feat_dim: int):
            super().__init__()
            h = cfg["hidden_size"]
            self.hidden = h
            self.in_proj = nn.Linear(feat_dim, h, bias=True)
            self.cond_proj = nn.Linear(feat_dim, h, bias=True)
            self.out_proj = nn.Linear(h, feat_dim, bias=True)
            self.time_mlp = TimeMLP(h)
            self.delta_time_mlp = TimeMLP(h)
            self.decoder = TransformerStack(h, cfg["intermediate_size"], cfg["num_layers"],
                                            cfg["num_heads"], kv_heads, cfg["head_dim"], eps, rope=rope)

        def _sin_emb(self, val: float) -> torch.Tensor:
            half = self.hidden // 2
            freq = np.exp(np.arange(half, dtype=np.float32) * -(math.log(10000.0) / (half - 1)))
            ang = 1000.0 * float(val) * freq
            return torch.from_numpy(np.concatenate([np.sin(ang), np.cos(ang)])[None, :]).to(device=device, dtype=dtype)

        def time_table(self, t_span: np.ndarray) -> torch.Tensor:
            dt0 = self.delta_time_mlp(self._sin_emb(0.0))
            return torch.stack([self.time_mlp(self._sin_emb(float(t))) + dt0 for t in t_span[:-1]], dim=0)[:, :, None, :]

        def velocity(self, x: torch.Tensor, both_mu: torch.Tensor, t_emb: torch.Tensor, both_cond: torch.Tensor) -> torch.Tensor:
            xp = self.in_proj(x)
            seq = torch.cat([both_mu, t_emb.expand(both_mu.shape[0], 1, self.hidden), both_cond,
                             torch.cat([xp, xp], dim=0)], dim=1)
            hidden, _ = self.decoder(seq, causal=False)
            return self.out_proj(hidden[:, both_cond.shape[1] + both_mu.shape[1] + 1:, :])

    class CaramelAcousticModel(nn.Module):
        def __init__(self, cfg: dict):
            super().__init__()
            b = cfg["backbone"]
            lm_rope = RotaryTable(b["head_dim"], b["rope_theta"], b["max_pos"], b["rope_orig_max_pos"],
                                  b["rope_short_factor"], b["rope_long_factor"], cfg["max_length"])
            local_rope = RotaryTable(cfg["flow"]["head_dim"], b["rope_theta"], b["max_pos"], b["rope_orig_max_pos"],
                                     b["rope_short_factor"], b["rope_long_factor"], 64)
            self.base_lm = TransformerStack(b["hidden_size"], b["intermediate_size"], b["num_layers"],
                                            b["num_heads"], b["num_kv_heads"], b["head_dim"], b["rms_eps"],
                                            vocab_size=b["vocab_size"], rope=lm_rope)
            self.residual_lm = TransformerStack(b["hidden_size"], b["intermediate_size"], b["residual_layers"],
                                                b["num_heads"], b["num_kv_heads"], b["head_dim"], b["rms_eps"],
                                                rope=None if b["residual_no_rope"] else lm_rope)
            self.feat_encoder = PatchEncoder(cfg["encoder"], b["num_kv_heads"], b["rms_eps"], local_rope, cfg["feat_dim"])
            self.estimator = FlowEstimator(cfg["flow"], b["num_kv_heads"], b["rms_eps"], local_rope, cfg["feat_dim"])
            self.fsq_layer = BottleneckQuantizer(b["hidden_size"], cfg["fsq_dim"], cfg["fsq_scale"])
            self.enc_to_lm_proj = nn.Linear(cfg["encoder"]["hidden_size"], b["hidden_size"], bias=True)
            self.lm_to_dit_proj = nn.Linear(b["hidden_size"], cfg["flow"]["hidden_size"], bias=True)
            self.res_to_dit_proj = nn.Linear(b["hidden_size"], cfg["flow"]["hidden_size"], bias=True)
            self.fusion_concat_proj = nn.Linear(b["hidden_size"] * 2, b["hidden_size"], bias=True)
            self.stop_proj = nn.Linear(b["hidden_size"], b["hidden_size"], bias=True)
            self.stop_head = nn.Linear(b["hidden_size"], 2, bias=False)

        def load_checkpoint(self, path: Path) -> None:
            raw = st_load(str(path), device=str(device))
            renamed = {(k[len("feat_decoder."):] if k.startswith("feat_decoder.estimator.") else k): v.to(dtype=dtype)
                       for k, v in raw.items()}
            fused, consumed = {}, set()
            for k in list(renamed.keys()):
                if k in consumed:
                    continue
                if k.endswith(".self_attn.q_proj.weight"):
                    pre = k[:-len("q_proj.weight")]
                    qk, kk, vk = pre + "q_proj.weight", pre + "k_proj.weight", pre + "v_proj.weight"
                    fused[pre + "qkv_proj.weight"] = torch.cat([renamed[qk], renamed[kk], renamed[vk]], dim=0)
                    consumed.update((qk, kk, vk))
                elif k.endswith(".mlp.gate_proj.weight"):
                    pre = k[:-len("gate_proj.weight")]
                    gk, uk = pre + "gate_proj.weight", pre + "up_proj.weight"
                    fused[pre + "gate_up_proj.weight"] = torch.cat([renamed[gk], renamed[uk]], dim=0)
                    consumed.update((gk, uk))
                elif not k.endswith((".self_attn.k_proj.weight", ".self_attn.v_proj.weight", ".mlp.up_proj.weight")):
                    fused[k] = renamed[k]
            self.load_state_dict(fused, strict=True)
            self.to(device=device, dtype=dtype)
            self.eval()

    def _ch(t: torch.Tensor) -> torch.Tensor:
        """Reshape a 1D or (1, 1, C) MLX channel parameter into PyTorch (1, C, 1)."""
        return t.reshape(1, -1, 1).contiguous()

    def _w_conv(t: torch.Tensor) -> torch.Tensor:
        """Convert MLX conv1d weight (C_out, K, C_in//g) -> PyTorch (C_out, C_in//g, K)."""
        return t.permute(0, 2, 1).contiguous()

    def _w_deconv(t: torch.Tensor) -> torch.Tensor:
        """Convert MLX conv_transpose1d weight (C_out, K, C_in) -> PyTorch (C_in, C_out, K)."""
        return t.permute(2, 0, 1).contiguous()

    def _snake(x: torch.Tensor, a: torch.Tensor) -> torch.Tensor:
        s = torch.sin(a * x)
        return x + (1.0 / (a + 1e-9)) * (s * s)

    def _cconv(x: torch.Tensor, w: torch.Tensor, b: torch.Tensor, pad: int, dil: int = 1, groups: int = 1) -> torch.Tensor:
        if pad > 0:
            x = F.pad(x, (pad, 0))
        return F.conv1d(x, w, bias=b, stride=1, padding=0, dilation=dil, groups=groups)

    class CaramelVocoder:
        def __init__(self, path: Path, rates: List[int]):
            sd = {k: v.to(device=device, dtype=torch.float32) for k, v in st_load(str(path), device=str(device)).items()}
            self.rates = rates
            self.in0_w, self.in0_b, self.in0_g = _w_conv(sd["in0.w"]), sd["in0.b"].reshape(-1), int(sd["in0.w"].shape[0])
            self.in1_w, self.in1_b = _w_conv(sd["in1.w"]), sd["in1.b"].reshape(-1)
            self.blocks = []
            for bi, stride in enumerate(rates):
                bp = f"b{bi}"
                pad = math.ceil(stride / 2)
                rus = []
                for ri, dil in enumerate((1, 3, 9)):
                    rp = f"{bp}.r{ri}"
                    rus.append((_ch(sd[f"{rp}.a0"]), _w_conv(sd[f"{rp}.w1"]), sd[f"{rp}.b1"].reshape(-1),
                                int(sd[f"{rp}.w1"].shape[0]), dil, 6 * dil,
                                _ch(sd[f"{rp}.a2"]), _w_conv(sd[f"{rp}.w3"]), sd[f"{rp}.b3"].reshape(-1)))
                self.blocks.append((_ch(sd[f"{bp}.sr_scale"]), _ch(sd[f"{bp}.sr_bias"]), _ch(sd[f"{bp}.up_a"]),
                                    _w_deconv(sd[f"{bp}.up_w"]), _ch(sd[f"{bp}.up_b"]),
                                    stride, pad * 2 - (stride % 2), rus))
            self.out_a, self.out_w, self.out_b = _ch(sd["out.a"]), _w_conv(sd["out.w"]), sd["out.b"].reshape(-1)

        def decode(self, latents: torch.Tensor, state: Optional[dict] = None) -> np.ndarray:
            def causal(key, x, w, b, pad, groups=1, dil=1):
                if state is not None:
                    if key in state:
                        x = torch.cat([state[key], x], dim=2)
                    else:
                        x = F.pad(x, (pad, 0))
                    state[key] = x[:, :, -pad:].clone()
                    pad = 0
                return _cconv(x, w, b, pad=pad, dil=dil, groups=groups)

            with torch.inference_mode():
                # Input latents are (B, T, C) -> transpose to (B, C, T)
                x = latents.float().transpose(1, 2).contiguous()
                x = causal("in", x, self.in0_w, self.in0_b, 6, self.in0_g)
                x = _cconv(x, self.in1_w, self.in1_b, pad=0)
                for i, (sr_s, sr_b, up_a, up_w, up_b, stride, trim, rus) in enumerate(self.blocks):
                    x = _snake(x * sr_s + sr_b, up_a)
                    x = F.conv_transpose1d(x, up_w, bias=None, stride=stride, padding=0)
                    if state is not None and trim:
                        tail = x[:, :, -trim:].clone()
                        x = x[:, :, :-trim]
                        if i in state:
                            x = torch.cat([x[:, :, :trim] + state[i], x[:, :, trim:]], dim=2)
                        state[i] = tail
                    elif trim:
                        x = x[:, :, :-trim]
                    x = x + up_b
                    for j, (a0, w1, b1, g1, dil, pad, a2, w3, b3) in enumerate(rus):
                        y = causal((i, j), _snake(x, a0), w1, b1, pad, g1, dil)
                        x = x + _cconv(_snake(y, a2), w3, b3, pad=0)
                x = torch.tanh(causal("out", _snake(x, self.out_a), self.out_w, self.out_b, 6))
                return x[0, 0, :].detach().cpu().numpy().astype(np.float32)

    class _TorchBackend:
        backend_name = f"torch:{device.type}"

        def __init__(self, wdir: Path):
            self.cfg = json.loads((wdir / "config.json").read_text(encoding="utf-8"))
            self.patch_size = int(self.cfg["patch_size"])
            self.feat_dim = int(self.cfg["feat_dim"])
            self.max_length = int(self.cfg["max_length"])
            self.tokenizer = CaramelTokenizer(wdir / "tokenizer.json")
            raw_voices = st_load(str(wdir / "voices.safetensors"), device=str(device))
            self.voices: Dict[str, Dict[str, object]] = {
                v: {
                    "bk": raw_voices[f"{v}.bk"].to(dtype=dtype),
                    "bv": raw_voices[f"{v}.bv"].to(dtype=dtype),
                    "rk": raw_voices[f"{v}.rk"].to(dtype=dtype),
                    "rv": raw_voices[f"{v}.rv"].to(dtype=dtype),
                    "vec": raw_voices[f"{v}.vec"].detach().cpu().float().numpy().astype(np.float32),
                }
                for v in VOICES if f"{v}.bk" in raw_voices
            }
            self.model = CaramelAcousticModel(self.cfg)
            self.model.load_checkpoint(wdir / "model.safetensors")
            self.vocoder = CaramelVocoder(wdir / "vocoder.safetensors", self.cfg["vocoder_rates"])
            self._sched_cache: Dict[Tuple[int, str], tuple] = {}

        def _get_schedule(self, n_steps: int, schedule: str):
            key = (n_steps, schedule)
            if key not in self._sched_cache:
                t_span, w_np, zero = _guidance_schedule(n_steps, schedule)
                dts = torch.from_numpy(t_span[:-1] - t_span[1:]).to(device=device, dtype=torch.float32)
                ws = torch.from_numpy(w_np).to(device=device, dtype=torch.float32)
                with torch.inference_mode():
                    t_embs = self.model.estimator.time_table(t_span)
                self._sched_cache[key] = (dts, ws, t_embs, zero)
            return self._sched_cache[key]

        def _flow_step(self, x: torch.Tensor, both_mu: torch.Tensor, t_emb: torch.Tensor,
                       both_cond: torch.Tensor, w_s: torch.Tensor, dt_s: torch.Tensor, b: int) -> torch.Tensor:
            vel = self.model.estimator.velocity(x, both_mu, t_emb, both_cond)
            pos_v, neg_v = vel[:b], vel[b:]
            pf, nf = pos_v.float().reshape(b, -1), neg_v.float().reshape(b, -1)
            st = (pf * nf).sum(dim=1, keepdim=True) / ((nf * nf).sum(dim=1, keepdim=True) + 1e-8)
            base = neg_v * st.reshape(b, 1, 1).to(pos_v.dtype)
            guided = base + (w_s * (pos_v - base).float()).to(pos_v.dtype)
            return x - dt_s.to(x.dtype) * guided

        def _ar_step(self, lm_h: torch.Tensor, pred_feat: torch.Tensor, pos: int,
                     bk: list, bv: list, rk: list, rv: list, mask: torch.Tensor):
            m = self.model
            stop = torch.argmax(m.stop_head(F.silu(m.stop_proj(lm_h))), dim=-1)
            emb = m.enc_to_lm_proj(m.feat_encoder(pred_feat[:, None, :, :]))
            nlm, nbk, nbv = m.base_lm.step(emb, bk, bv, pos, mask)
            nlm_q = m.fsq_layer(nlm)
            rin = m.fusion_concat_proj(torch.cat([nlm_q, emb], dim=-1))
            nres, nrk, nrv = m.residual_lm.step(rin, rk, rv, pos, mask)
            return stop, nlm_q[:, 0, :], nres[:, 0, :], nbk, nbv, nrk, nrv

        def _prepare_prefix(self, text: str, voice: str, style: str, schedule: str):
            prompt_text = f"({STYLES[style]}){text}" if STYLES[style] else text
            text_ids = self.tokenizer.encode(prompt_text) + [AUDIO_START_ID]
            v = self.voices[voice]
            ref_prefix_len = int(v["bk"].shape[3])
            prefix_len = ref_prefix_len + len(text_ids)
            cap = min(4096, 6 * (len(text_ids) - 1) + 10)
            cache_len = 512
            while cache_len < prefix_len + cap + 4:
                cache_len *= 2
            cache_len = min(cache_len, self.max_length)
            cap = min(cap, max(1, cache_len - prefix_len - 1))

            m = self.model
            tok_t = torch.tensor(text_ids, dtype=torch.long, device=device)[None, :]
            text_emb = m.base_lm.embed_tokens(tok_t)
            enc_out, base_kvs = m.base_lm(text_emb, causal=True, past_kvs=(v["bk"], v["bv"]), pos_offset=ref_prefix_len)
            lm_h = enc_out[:, -1, :]

            res_in = m.fusion_concat_proj(torch.cat([enc_out, torch.zeros_like(enc_out)], dim=-1))
            res_out, res_kvs = m.residual_lm(res_in, causal=True, past_kvs=(v["rk"], v["rv"]), pos_offset=ref_prefix_len)
            res_h = res_out[:, -1, :]

            pad = cache_len - prefix_len
            bk = [F.pad(kv[0], (0, 0, 0, pad)) for kv in base_kvs]
            bv = [F.pad(kv[1], (0, 0, 0, pad)) for kv in base_kvs]
            rk = [F.pad(kv[0], (0, 0, 0, pad)) for kv in res_kvs]
            rv = [F.pad(kv[1], (0, 0, 0, pad)) for kv in res_kvs]
            prefix_cond = torch.zeros((1, self.patch_size, self.feat_dim), device=device, dtype=dtype)
            return lm_h, res_h, prefix_cond, bk, bv, rk, rv, prefix_len, cap, cache_len

        def _patches(self, text: str, voice: str, seed: int, steps: int, style: str, schedule: str):
            with torch.inference_mode():
                lm_h, res_h, prefix_cond, bk, bv, rk, rv, prefix_len, cap, cache_len = self._prepare_prefix(text, voice, style, schedule)
                m = self.model
                gen = torch.Generator(device="cpu").manual_seed(int(seed))
                noise = torch.randn((cap, 1, self.patch_size, self.feat_dim), generator=gen, dtype=torch.float32).to(device=device, dtype=dtype)
                dts, ws, t_embs, zero = self._get_schedule(steps, schedule)
                dummy_mask = torch.empty(0, device=device)

                for i in range(cap):
                    mu = torch.cat([m.lm_to_dit_proj(lm_h), m.res_to_dit_proj(res_h)], dim=-1).reshape(1, 2, -1)
                    both_mu = torch.cat([mu, torch.zeros_like(mu)], dim=0)
                    cp = m.estimator.cond_proj(prefix_cond)
                    both_cond = torch.cat([cp, cp], dim=0)
                    x = noise[i]
                    for j in range(zero, steps):
                        x = self._flow_step(x, both_mu, t_embs[j], both_cond, ws[j], dts[j], 1)
                    pred = x
                    stop, lm_h, res_h, bk, bv, rk, rv = self._ar_step(lm_h, pred, prefix_len + i, bk, bv, rk, rv, dummy_mask)
                    prefix_cond = pred
                    yield pred
                    if i > 2 and int(stop[0].item()) == 1:
                        break

        def synthesize_single(self, text: str, voice: str, seed: int, steps: int, style: str,
                              schedule: str, best_of: int) -> np.ndarray:
            b = max(1, min(4, int(best_of)))
            with torch.inference_mode():
                if b == 1:
                    seq = list(self._patches(text, voice, seed, steps, style, schedule))
                    raw_cands = [(torch.cat(seq, dim=1), True)]
                else:
                    lm_h, res_h, prefix_cond, bk, bv, rk, rv, prefix_len, cap, cache_len = self._prepare_prefix(text, voice, style, schedule)
                    m = self.model
                    lm_h = lm_h.repeat(b, 1)
                    res_h = res_h.repeat(b, 1)
                    prefix_cond = prefix_cond.repeat(b, 1, 1)
                    bk = [c.repeat(b, 1, 1, 1).clone() for c in bk]
                    bv = [c.repeat(b, 1, 1, 1).clone() for c in bv]
                    rk = [c.repeat(b, 1, 1, 1).clone() for c in rk]
                    rv = [c.repeat(b, 1, 1, 1).clone() for c in rv]
                    noises = []
                    for k in range(b):
                        gen = torch.Generator(device="cpu").manual_seed(int(seed) + k)
                        noises.append(torch.randn((cap, 1, self.patch_size, self.feat_dim), generator=gen, dtype=torch.float32))
                    noise = torch.cat(noises, dim=1).to(device=device, dtype=dtype)
                    dts, ws, t_embs, zero = self._get_schedule(steps, schedule)
                    dummy_mask = torch.empty(0, device=device)

                    seqs = [[] for _ in range(b)]
                    done = [False] * b
                    finish_lens = []
                    runaway_cap = cap
                    for i in range(cap):
                        mu = torch.cat([m.lm_to_dit_proj(lm_h), m.res_to_dit_proj(res_h)], dim=-1).reshape(b, 2, -1)
                        both_mu = torch.cat([mu, torch.zeros_like(mu)], dim=0)
                        cp = m.estimator.cond_proj(prefix_cond)
                        both_cond = torch.cat([cp, cp], dim=0)
                        x = noise[i]
                        for j in range(zero, steps):
                            x = self._flow_step(x, both_mu, t_embs[j], both_cond, ws[j], dts[j], b)
                        pred = x
                        stop, lm_h, res_h, bk, bv, rk, rv = self._ar_step(lm_h, pred, prefix_len + i, bk, bv, rk, rv, dummy_mask)
                        prefix_cond = pred
                        stops = stop.detach().cpu().tolist()
                        for k in range(b):
                            if not done[k]:
                                seqs[k].append(pred[k:k + 1])
                                if i > 2 and int(stops[k]) == 1:
                                    done[k] = True
                                    finish_lens.append(i + 1)
                        if all(done):
                            break
                        if len(finish_lens) >= (b + 1) // 2:
                            runaway_cap = min(cap, int(np.median(finish_lens) * 1.35) + 4)
                        if i + 1 >= runaway_cap:
                            break
                    raw_cands = [(torch.cat(seqs[k], dim=1), done[k]) for k in range(b)]

                decoded = []
                for patches_t, stopped in raw_cands:
                    wav = self.vocoder.decode(patches_t)
                    decoded.append((patches_t.detach().cpu().float().numpy().astype(np.float32), wav, stopped))
                best_idx = _score_candidates(decoded, self.voices[voice]["vec"], SAMPLE_RATE)
                wav = decoded[best_idx][1]
                if device.type == "cuda":
                    torch.cuda.empty_cache()
                return wav

        def stream_single(self, text: str, voice: str, seed: int, steps: int, style: str, schedule: str) -> Iterator[np.ndarray]:
            state: dict = {}
            pending = []
            for patch in self._patches(text, voice, seed, steps, style, schedule):
                pending.append(patch)
                if len(pending) == 2:
                    yield self.vocoder.decode(torch.cat(pending, dim=1), state)
                    pending.clear()
            if pending:
                yield self.vocoder.decode(pending[0], state)

    return _TorchBackend(weights_dir)


# ---------------------------------------------------------------------------
# Unified CaramelEngine
# ---------------------------------------------------------------------------

class CaramelEngine:
    """Unified Caramel-2 TTS engine supporting MLX (Apple Silicon / CUDA) and PyTorch (CUDA / MPS / CPU)."""

    def __init__(self, weights_dir: Path, backend: str = "auto", device: Optional[str] = None):
        self.weights_dir = Path(weights_dir)
        for fname in WEIGHT_FILES:
            if not (self.weights_dir / fname).is_file():
                raise FileNotFoundError(f"Caramel-2 weight file missing: {self.weights_dir / fname}")
        if backend == "auto":
            chosen, detail = detect_backend_detail()
        else:
            chosen, detail = backend, ""
        if chosen == "mlx":
            self._impl = _build_mlx_engine(self.weights_dir)
        elif chosen == "torch":
            self._impl = _build_torch_engine(self.weights_dir, device_name=device)
        else:
            suffix = f" ({detail})" if detail else ""
            raise RuntimeError(f"No Caramel-2 backend available. Install MLX (Apple Silicon) or PyTorch.{suffix}")
        self.backend = self._impl.backend_name

    def _validate(self, text: str, voice: str, style: str, schedule: str, steps: int):
        if not str(text or "").strip():
            raise ValueError("There is no text to speak.")
        if voice not in self._impl.voices:
            raise ValueError(f"Unknown voice {voice!r}. Choose from: {', '.join(VOICES)}")
        if style not in STYLES:
            raise ValueError(f"Unknown tone {style!r}. Choose from: {', '.join(STYLES)}")
        if schedule not in SCHEDULES:
            raise ValueError(f"Unknown schedule {schedule!r}. Choose from: {', '.join(SCHEDULES)}")
        if int(steps) < 2:
            raise ValueError("steps must be at least 2.")

    def synthesize_pcm(self, text: str, voice: str = "caramel-2-female", seed: int = 697,
                       steps: int = 16, style: str = "normal", schedule: str = "cosine125_180",
                       best_of: int = 4, master: bool = True) -> Tuple[np.ndarray, float, float]:
        self._validate(text, voice, style, schedule, steps)
        t0 = time.perf_counter()
        chunks = chunk_script(text)
        parts: List[np.ndarray] = []
        gap = np.zeros(int(SAMPLE_RATE * 0.12), dtype=np.float32)
        for idx, piece in enumerate(chunks):
            wav = self._impl.synthesize_single(piece, voice, int(seed) + idx * 13, int(steps), style, schedule, int(best_of))
            if parts:
                parts.append(gap)
            parts.append(wav)
        joined = np.concatenate(parts) if len(parts) > 1 else parts[0]
        if master:
            joined = _master_audio(joined, SAMPLE_RATE)
        elapsed = time.perf_counter() - t0
        duration = len(joined) / float(SAMPLE_RATE)
        return joined, duration, elapsed

    def generate(self, text: str, voice: str = "caramel-2-female", seed: int = 697,
                 steps: int = 16, style: str = "normal", schedule: str = "cosine125_180",
                 output: Optional[Path] = None, best_of: int = 4) -> Tuple[Path, float, float]:
        wav, duration, elapsed = self.synthesize_pcm(
            text, voice=voice, seed=seed, steps=steps, style=style, schedule=schedule, best_of=best_of, master=True,
        )
        if output is None:
            out_dir = self.weights_dir.parent / "generations"
            out_dir.mkdir(parents=True, exist_ok=True)
            name = f"{voice}_{time.strftime('%Y%m%d_%H%M%S')}"
            out_path, take = out_dir / f"{name}.wav", 2
            while out_path.exists():
                out_path, take = out_dir / f"{name}_{take}.wav", take + 1
        else:
            out_path = Path(output)
            if out_path.suffix.lower() != ".wav":
                out_path = out_path.with_name(out_path.name + ".wav")
        write_wav(out_path, wav, SAMPLE_RATE)
        return out_path, duration, elapsed

    def stream(self, text: str, voice: str = VOICES[0], seed: int = 697,
               steps: int = 7, style: str = "normal", schedule: str = "cosine125_180") -> Iterator[np.ndarray]:
        self._validate(text, voice, style, schedule, steps)
        for idx, piece in enumerate(chunk_script(text)):
            yield from self._impl.stream_single(piece, voice, int(seed) + idx * 13, int(steps), style, schedule)


# ---------------------------------------------------------------------------
# Persistent JSON-line server & CLI
# ---------------------------------------------------------------------------

def _serve(engine: CaramelEngine) -> int:
    """Warm worker: read one JSON request line per utterance, reply one JSON line."""
    for raw in sys.stdin:
        raw = raw.strip()
        if not raw:
            continue
        try:
            req = json.loads(raw)
            out_path = Path(req["out"])
            path, duration, elapsed = engine.generate(
                req["text"],
                voice=req.get("voice") or "caramel-2-female",
                seed=int(req.get("seed", 697)),
                steps=int(req.get("steps", 16)),
                style=req.get("tone") or req.get("style") or "normal",
                schedule=req.get("schedule") or "cosine125_180",
                output=out_path,
                best_of=int(req.get("best_of", 4)),
            )
            reply = {
                "ok": True,
                "file": str(path),
                "duration": round(duration, 3),
                "took": round(elapsed, 3),
                "sample_rate": SAMPLE_RATE,
                "backend": engine.backend,
            }
        except Exception as exc:
            reply = {"ok": False, "error": str(exc) or type(exc).__name__}
        print(json.dumps(reply, ensure_ascii=False), flush=True)
    return 0


def main(argv: Optional[List[str]] = None) -> int:
    parser = argparse.ArgumentParser(description="Caramel-2 local speech synthesis (MLX / PyTorch).")
    parser.add_argument("--weights", type=Path, required=True, help="Directory holding Caramel-2 safetensors & config.")
    parser.add_argument("--serve", action="store_true", help="Run as a warm JSON-line worker on stdin/stdout.")
    parser.add_argument("--text", help="Text to speak.")
    parser.add_argument("--text-file", type=Path, help="UTF-8 text file to speak.")
    parser.add_argument("-v", "--voice", choices=VOICES, default="caramel-2-female")
    parser.add_argument("--tone", choices=tuple(STYLES), default="normal")
    parser.add_argument("--schedule", choices=tuple(SCHEDULES), default="cosine125_180")
    parser.add_argument("-o", "--output", type=Path, help="Output WAV path.")
    parser.add_argument("--seed", type=int, default=697)
    parser.add_argument("--steps", type=int, default=16)
    parser.add_argument("--best-of", type=int, default=4, choices=(1, 2, 3, 4))
    parser.add_argument("--backend", choices=("auto", "mlx", "torch"), default="auto")
    parser.add_argument("--device", default=None)
    parser.add_argument("--json", action="store_true", help="Print JSON output.")
    args = parser.parse_args(argv)

    try:
        engine = CaramelEngine(args.weights, backend=args.backend, device=args.device)
        if args.serve:
            return _serve(engine)
        text = args.text_file.read_text(encoding="utf-8") if args.text_file else (args.text or "")
        path, duration, elapsed = engine.generate(
            text, voice=args.voice, seed=args.seed, steps=args.steps,
            style=args.tone, schedule=args.schedule, output=args.output, best_of=args.best_of,
        )
        if args.json:
            print(json.dumps({
                "ok": True, "file": str(path), "duration": round(duration, 3),
                "took": round(elapsed, 3), "sample_rate": SAMPLE_RATE, "backend": engine.backend,
            }, ensure_ascii=False), flush=True)
        else:
            print(f"Saved {path} ({duration:.2f}s audio in {elapsed:.2f}s via {engine.backend})")
        return 0
    except Exception as exc:
        if args.json:
            print(json.dumps({"ok": False, "error": str(exc)}, ensure_ascii=False), flush=True)
        else:
            print(str(exc), file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
