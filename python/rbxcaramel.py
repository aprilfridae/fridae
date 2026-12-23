"""Caramel-2 local text-to-speech engine for Fridae (MLX on Apple Silicon / CUDA + PyTorch fallback).

Adapted from Caramel-2 by Cloudy Softwares Inc. (https://cloudy.so), Apache License 2.0
(see licenses/caramel-2-NOTICE.txt). Distilled from VoxCPM2 by OpenBMB (Apache License 2.0).
"""
from __future__ import annotations

import argparse
import contextlib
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


# ---------------------------------------------------------------------------
# What the two frameworks do in their own way
# ---------------------------------------------------------------------------

class _MlxKit:
    """MLX: Apple Silicon Metal and Linux MLX-CUDA. Sound is laid out as (batch, time, channel), as in the weight files."""

    name = "mlx"
    time_axis = 1

    def __init__(self):
        import mlx.core as mx
        import mlx.nn as nn

        class Module(nn.Module):
            def __call__(self, *args, **kwargs):
                return self.forward(*args, **kwargs)

        if sys.platform == "darwin":
            if hasattr(mx, "set_memory_limit"):
                mx.set_memory_limit(6 * 1024**3)
            if hasattr(mx, "set_cache_limit"):
                mx.set_cache_limit(256 * 1024**2)
        self.xp, self.nn, self.Module, self.Norm, self.silu = mx, nn, Module, nn.RMSNorm, nn.silu
        self.float32, self.dtype = mx.float32, mx.bfloat16
        self.layers, self.param, self.compile, self.eval = list, self.zeros, mx.compile, mx.eval
        self.inference, self.free = contextlib.nullcontext, mx.clear_cache

    def load(self, path: Path) -> dict:
        return self.xp.load(str(path))

    def fill(self, model, weights: dict) -> None:
        model.load_weights(list(weights.items()), strict=True)
        self.eval(model.parameters())

    def cast(self, x, dtype):
        return x.astype(dtype)

    def array(self, values: np.ndarray, dtype=None):
        return self.xp.array(values, dtype=dtype or self.float32)

    def tokens(self, ids: List[int]):
        return self.xp.array(np.array(ids, dtype=np.int32)[None, :], dtype=self.xp.int32)

    def zeros(self, shape: tuple):
        return self.xp.zeros(shape, dtype=self.dtype)

    def noise(self, seed: int, shape: tuple):
        self.xp.random.seed(seed)
        return self.xp.random.normal(shape, dtype=self.dtype)

    def numpy(self, x) -> np.ndarray:
        return np.array(x.astype(self.float32), dtype=np.float32)

    def repeat(self, x, times: int):
        return self.xp.repeat(x, times, axis=0)

    def split(self, x, sizes: List[int]):
        return self.xp.split(x, np.cumsum(sizes)[:-1].tolist(), axis=-1)

    # attention
    def attend(self, q, k, v, causal: bool):
        return self.xp.fast.scaled_dot_product_attention(q, k, v, scale=q.shape[-1] ** -0.5, mask="causal" if causal else None)

    def attend_cached(self, q, k, v, kc, vc, pos, mask):
        here = self.xp.arange(kc.shape[2], dtype=self.xp.int32)[None, None, :, None] == pos
        kc, vc = self.xp.where(here, k, kc), self.xp.where(here, v, vc)
        return self.xp.fast.scaled_dot_product_attention(q, kc, vc, scale=q.shape[-1] ** -0.5, mask=mask), kc, vc

    def grow_cache(self, x, by: int):
        return self.xp.pad(x, [(0, 0), (0, 0), (0, by), (0, 0)])

    def position(self, i: int):
        return self.xp.array(i, dtype=self.xp.int32)

    def cache_mask(self, cache_len: int, pos):
        seen = self.xp.arange(cache_len, dtype=self.xp.int32) <= pos
        return self.xp.where(seen, self.xp.array(0.0, dtype=self.dtype), self.xp.array(-1e9, dtype=self.dtype))[None, None, None, :]

    # sound
    def sound(self, x):
        return x.astype(self.float32)

    def per_channel(self, weight):
        return weight

    bias = conv_weight = upsample_weight = per_channel

    def lead_in(self, x, steps: int):
        return self.xp.pad(x, [(0, 0), (steps, 0), (0, 0)])

    def span(self, x, start: Optional[int], stop: Optional[int]):
        return x[:, start:stop, :]

    def tail(self, x, steps: int):
        return x[:, -steps:, :]

    def conv(self, x, weight, bias, dilation: int = 1, groups: int = 1):
        return self.xp.conv1d(x, weight, stride=1, padding=0, dilation=dilation, groups=groups) + bias

    def upsample(self, x, weight, stride: int):
        return self.xp.conv_transpose1d(x, weight, stride=stride, padding=0)


class _TorchKit:
    """PyTorch: CUDA, MPS or CPU on Windows, Linux and Intel Macs. Sound is laid out as (batch, channel, time)."""

    time_axis = 2

    def __init__(self, device_name: Optional[str] = None):
        import torch
        import torch.nn as nn
        import torch.nn.functional as F
        from safetensors.torch import load_file

        class RMSNorm(nn.Module):
            def __init__(self, hidden: int, eps: float):
                super().__init__()
                self.eps = eps
                self.weight = nn.Parameter(torch.ones(hidden))

            def forward(self, x):
                xf = x.float()
                out = xf * torch.rsqrt(xf.pow(2).mean(dim=-1, keepdim=True) + self.eps)
                return out.to(x.dtype) * self.weight

        mps = hasattr(torch.backends, "mps") and torch.backends.mps.is_available()
        self.device = torch.device(device_name or ("cuda" if torch.cuda.is_available() else "mps" if mps else "cpu"))
        self.name = f"torch:{self.device.type}"
        self.xp, self.nn, self.F, self.Module, self.Norm, self.silu = torch, nn, F, nn.Module, RMSNorm, F.silu
        # bfloat16 on CUDA/MPS; float32 on CPU for clean numeric & operator support
        self.float32, self.dtype = torch.float32, torch.bfloat16 if self.device.type in ("cuda", "mps") else torch.float32
        self.layers, self.inference, self.load_file = nn.ModuleList, torch.inference_mode, load_file

    def compile(self, step):
        return step

    def eval(self, *_tensors) -> None:
        """PyTorch has worked everything out already."""

    def free(self) -> None:
        if self.device.type == "cuda":
            self.xp.cuda.empty_cache()

    def load(self, path: Path) -> dict:
        return self.load_file(str(path), device=str(self.device))

    def fill(self, model, weights: dict) -> None:
        model.load_state_dict(weights, strict=True)
        model.to(device=self.device, dtype=self.dtype)
        model.eval()

    def cast(self, x, dtype):
        return x.to(dtype)

    def array(self, values: np.ndarray, dtype=None):
        return self.xp.from_numpy(values).to(device=self.device, dtype=dtype or self.float32)

    def tokens(self, ids: List[int]):
        return self.xp.tensor(ids, dtype=self.xp.long, device=self.device)[None, :]

    def zeros(self, shape: tuple):
        return self.xp.zeros(shape, device=self.device, dtype=self.dtype)

    def param(self, shape: tuple):
        return self.nn.Parameter(self.xp.zeros(shape), requires_grad=False)

    def noise(self, seed: int, shape: tuple):
        source = self.xp.Generator(device="cpu").manual_seed(seed)
        return self.xp.randn(shape, generator=source, dtype=self.float32).to(device=self.device, dtype=self.dtype)

    def numpy(self, x) -> np.ndarray:
        return x.detach().cpu().float().numpy().astype(np.float32)

    def repeat(self, x, times: int):
        return x.repeat(times, *[1] * (x.dim() - 1))

    def split(self, x, sizes: List[int]):
        return x.split(sizes, dim=-1)

    # attention
    def _heads(self, q, k, v):
        """Keys and values as often as there are query heads for each."""
        times = q.shape[1] // k.shape[1]
        return (k, v) if times == 1 else (k.repeat_interleave(times, dim=1), v.repeat_interleave(times, dim=1))

    def attend(self, q, k, v, causal: bool):
        length, past = q.shape[2], k.shape[2] - q.shape[2]
        mask = None
        if causal and past:
            # Bottom-right causal mask matching prefix + new query tokens
            seen = self.xp.arange(past + length, device=q.device)[None, :] <= self.xp.arange(length, device=q.device)[:, None] + past
            mask = self.xp.where(seen, 0.0, float("-inf")).to(q.dtype)[None, None, :, :]
        return self.F.scaled_dot_product_attention(q, *self._heads(q, k, v), attn_mask=mask, is_causal=causal and not past)

    def attend_cached(self, q, k, v, kc, vc, pos: int, _mask):
        kc[:, :, pos:pos + 1, :] = k
        vc[:, :, pos:pos + 1, :] = v
        return self.F.scaled_dot_product_attention(q, *self._heads(q, kc[:, :, :pos + 1, :], vc[:, :, :pos + 1, :])), kc, vc

    def grow_cache(self, x, by: int):
        return self.F.pad(x, (0, 0, 0, by))

    def position(self, i: int) -> int:
        return i

    def cache_mask(self, _cache_len: int, _pos: int) -> None:
        """The cache is cut to what is filled instead."""

    # sound: the weight files are laid out for MLX
    def sound(self, x):
        return x.float().transpose(1, 2).contiguous()

    def per_channel(self, weight):
        return weight.reshape(1, -1, 1).contiguous()

    def bias(self, weight):
        return weight.reshape(-1)

    def conv_weight(self, weight):
        """(C_out, K, C_in//g) -> (C_out, C_in//g, K)"""
        return weight.permute(0, 2, 1).contiguous()

    def upsample_weight(self, weight):
        """(C_out, K, C_in) -> (C_in, C_out, K)"""
        return weight.permute(2, 0, 1).contiguous()

    def lead_in(self, x, steps: int):
        return self.F.pad(x, (steps, 0))

    def span(self, x, start: Optional[int], stop: Optional[int]):
        return x[:, :, start:stop]

    def tail(self, x, steps: int):
        return x[:, :, -steps:].clone()

    def conv(self, x, weight, bias, dilation: int = 1, groups: int = 1):
        return self.F.conv1d(x, weight, bias=bias, stride=1, padding=0, dilation=dilation, groups=groups)

    def upsample(self, x, weight, stride: int):
        return self.F.conv_transpose1d(x, weight, bias=None, stride=stride, padding=0)


# ---------------------------------------------------------------------------
# The model, on either framework
# ---------------------------------------------------------------------------

class _RotaryTable:
    def __init__(self, kit, head_dim: int, theta: float, max_pos: int, orig_max_pos: int,
                 short_factor: List[float], long_factor: List[float], cache_len: int):
        scale = max_pos / orig_max_pos
        factor = math.sqrt(1.0 + math.log(scale) / math.log(orig_max_pos))
        inv_freq = 1.0 / (theta ** (np.arange(0, head_dim, 2, dtype=np.float32) / head_dim))
        ext = np.array(long_factor if max_pos > orig_max_pos else short_factor, dtype=np.float32)
        freqs = np.outer(np.arange(cache_len, dtype=np.float32), 1.0 / ext) * inv_freq
        angles = np.concatenate([freqs, freqs], axis=-1)
        self.cos = kit.array(np.cos(angles) * factor)
        self.sin = kit.array(np.sin(angles) * factor)

    def slice(self, length: int, offset: int = 0):
        return self.cos[offset:offset + length], self.sin[offset:offset + length]

    def at(self, pos):
        return self.cos[pos][None, None, None, :], self.sin[pos][None, None, None, :]


def _acoustic_model(kit, cfg: dict):
    xp, nn, Module = kit.xp, kit.nn, kit.Module

    def apply_rope(q, k, cos, sin):
        def turned(x):
            xf, half = kit.cast(x, kit.float32), x.shape[-1] // 2
            return kit.cast((xf * cos) + (xp.concatenate([-xf[..., half:], xf[..., :half]], axis=-1) * sin), x.dtype)
        return turned(q), turned(k)

    class Attention(Module):
        def __init__(self, hidden: int, heads: int, kv_heads: int, head_dim: int):
            super().__init__()
            self.heads = heads
            self.kv_heads = kv_heads
            self.head_dim = head_dim
            self.q_dim = heads * head_dim
            self.kv_dim = kv_heads * head_dim
            self.qkv_proj = nn.Linear(hidden, self.q_dim + 2 * self.kv_dim, bias=False)
            self.o_proj = nn.Linear(self.q_dim, hidden, bias=False)

        def _qkv(self, x, rope):
            B, L, _ = x.shape
            parts = kit.split(self.qkv_proj(x), [self.q_dim, self.kv_dim, self.kv_dim])
            q, k, v = (part.reshape(B, L, -1, self.head_dim).swapaxes(1, 2) for part in parts)
            return (q, k, v) if rope is None else (*apply_rope(q, k, *rope), v)

        def _joined(self, out):
            B, _, L, _ = out.shape
            return self.o_proj(out.swapaxes(1, 2).reshape(B, L, self.q_dim))

        def forward(self, x, rope, causal: bool, past_kv=None):
            q, k, v = self._qkv(x, rope)
            if past_kv is not None:
                k = xp.concatenate([past_kv[0], k], axis=2)
                v = xp.concatenate([past_kv[1], v], axis=2)
            return self._joined(kit.attend(q, k, v, causal and (x.shape[1] > 1 or past_kv is not None))), (k, v)

        def step(self, x, rope, kc, vc, pos, mask):
            out, kc, vc = kit.attend_cached(*self._qkv(x, rope), kc, vc, pos, mask)
            return self._joined(out), kc, vc

    class SwiGLU(Module):
        def __init__(self, hidden: int, intermediate: int):
            super().__init__()
            self.intermediate = intermediate
            self.gate_up_proj = nn.Linear(hidden, 2 * intermediate, bias=False)
            self.down_proj = nn.Linear(intermediate, hidden, bias=False)

        def forward(self, x):
            g, u = kit.split(self.gate_up_proj(x), [self.intermediate, self.intermediate])
            return self.down_proj(kit.silu(g) * u)

    class TransformerBlock(Module):
        def __init__(self, hidden: int, intermediate: int, heads: int, kv_heads: int, head_dim: int, eps: float):
            super().__init__()
            self.self_attn = Attention(hidden, heads, kv_heads, head_dim)
            self.mlp = SwiGLU(hidden, intermediate)
            self.input_layernorm = kit.Norm(hidden, eps=eps)
            self.post_attention_layernorm = kit.Norm(hidden, eps=eps)

        def forward(self, x, rope, causal: bool, past_kv=None):
            h, kv = self.self_attn(self.input_layernorm(x), rope, causal, past_kv)
            x = x + h
            return x + self.mlp(self.post_attention_layernorm(x)), kv

        def step(self, x, rope, kc, vc, pos, mask):
            h, kc, vc = self.self_attn.step(self.input_layernorm(x), rope, kc, vc, pos, mask)
            x = x + h
            return x + self.mlp(self.post_attention_layernorm(x)), kc, vc

    class TransformerStack(Module):
        def __init__(self, part: dict, layers: int, kv_heads: int, eps: float, vocab_size: int = 0, rope=None):
            super().__init__()
            hidden = part["hidden_size"]
            if vocab_size > 0:
                self.embed_tokens = nn.Embedding(vocab_size, hidden)
            self.layers = kit.layers([
                TransformerBlock(hidden, part["intermediate_size"], part["num_heads"], kv_heads, part["head_dim"], eps)
                for _ in range(layers)
            ])
            self.norm = kit.Norm(hidden, eps=eps)
            self._rope = rope

        def forward(self, x, causal: bool = True, past_kvs=None, pos_offset: int = 0):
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

    class BottleneckQuantizer(Module):
        def __init__(self, dim: int, latent_dim: int, scale: int):
            super().__init__()
            self.scale = float(scale)
            self.in_proj = nn.Linear(dim, latent_dim)
            self.out_proj = nn.Linear(latent_dim, dim)

        def forward(self, x):
            return self.out_proj(xp.round(xp.tanh(self.in_proj(x)) * self.scale) / self.scale)

    class PatchEncoder(Module):
        def __init__(self, part: dict, kv_heads: int, eps: float, rope, feat_dim: int):
            super().__init__()
            h = part["hidden_size"]
            self.special_token = kit.param((1, 1, 1, h))
            self.in_proj = nn.Linear(feat_dim, h)
            self.encoder = TransformerStack(part, part["num_layers"], kv_heads, eps, rope=rope)

        def forward(self, x):
            B, T, P, _ = x.shape
            h = self.in_proj(x)
            cls = xp.broadcast_to(kit.cast(self.special_token, h.dtype), (B, T, 1, h.shape[-1]))
            out, _ = self.encoder(xp.concatenate([cls, h], axis=2).reshape(B * T, P + 1, h.shape[-1]), causal=False)
            return out[:, 0, :].reshape(B, T, -1)

    class TimeMLP(Module):
        def __init__(self, dim: int):
            super().__init__()
            self.linear_1 = nn.Linear(dim, dim)
            self.linear_2 = nn.Linear(dim, dim)

        def forward(self, x):
            return self.linear_2(kit.silu(self.linear_1(x)))

    class FlowEstimator(Module):
        def __init__(self, part: dict, kv_heads: int, eps: float, rope, feat_dim: int):
            super().__init__()
            h = part["hidden_size"]
            self.hidden = h
            self.in_proj = nn.Linear(feat_dim, h)
            self.cond_proj = nn.Linear(feat_dim, h)
            self.out_proj = nn.Linear(h, feat_dim)
            self.time_mlp = TimeMLP(h)
            self.delta_time_mlp = TimeMLP(h)
            self.decoder = TransformerStack(part, part["num_layers"], kv_heads, eps, rope=rope)

        def _sin_emb(self, val: float):
            half = self.hidden // 2
            freq = np.exp(np.arange(half, dtype=np.float32) * -(math.log(10000.0) / (half - 1)))
            ang = 1000.0 * float(val) * freq
            return kit.array(np.concatenate([np.sin(ang), np.cos(ang)])[None, :], kit.dtype)

        def time_table(self, t_span: np.ndarray):
            dt0 = self.delta_time_mlp(self._sin_emb(0.0))
            return xp.stack([self.time_mlp(self._sin_emb(float(t))) + dt0 for t in t_span[:-1]], axis=0)[:, :, None, :]

        def velocity(self, x, both_mu, t_emb, both_cond):
            noisy = self.in_proj(x)
            seq = xp.concatenate([both_mu, xp.broadcast_to(t_emb, (both_mu.shape[0], 1, self.hidden)), both_cond,
                                  xp.concatenate([noisy, noisy], axis=0)], axis=1)
            hidden, _ = self.decoder(seq, causal=False)
            return self.out_proj(hidden[:, both_cond.shape[1] + both_mu.shape[1] + 1:, :])

    class CaramelAcousticModel(Module):
        def __init__(self):
            super().__init__()
            b, flow, encoder, feat_dim = cfg["backbone"], cfg["flow"], cfg["encoder"], cfg["feat_dim"]
            hidden, kv_heads, eps = b["hidden_size"], b["num_kv_heads"], b["rms_eps"]

            def rotary(head_dim: int, cache_len: int):
                return _RotaryTable(kit, head_dim, b["rope_theta"], b["max_pos"], b["rope_orig_max_pos"],
                                    b["rope_short_factor"], b["rope_long_factor"], cache_len)

            lm_rope, local_rope = rotary(b["head_dim"], cfg["max_length"]), rotary(flow["head_dim"], 64)
            self.base_lm = TransformerStack(b, b["num_layers"], kv_heads, eps, vocab_size=b["vocab_size"], rope=lm_rope)
            self.residual_lm = TransformerStack(b, b["residual_layers"], kv_heads, eps, rope=None if b["residual_no_rope"] else lm_rope)
            self.feat_encoder = PatchEncoder(encoder, kv_heads, eps, local_rope, feat_dim)
            self.estimator = FlowEstimator(flow, kv_heads, eps, local_rope, feat_dim)
            self.fsq_layer = BottleneckQuantizer(hidden, cfg["fsq_dim"], cfg["fsq_scale"])
            self.enc_to_lm_proj = nn.Linear(encoder["hidden_size"], hidden)
            self.lm_to_dit_proj = nn.Linear(hidden, flow["hidden_size"])
            self.res_to_dit_proj = nn.Linear(hidden, flow["hidden_size"])
            self.fusion_concat_proj = nn.Linear(hidden * 2, hidden)
            self.stop_proj = nn.Linear(hidden, hidden)
            self.stop_head = nn.Linear(hidden, 2, bias=False)

    return CaramelAcousticModel()


def _load_checkpoint(kit, model, path: Path) -> None:
    """Fills the model from its file, where queries, keys and values, and gates and ups, are still apart."""
    weights = {(k[len("feat_decoder."):] if k.startswith("feat_decoder.estimator.") else k): kit.cast(v, kit.dtype)
               for k, v in kit.load(path).items()}
    for joined, *apart in (("self_attn.qkv_proj", "self_attn.q_proj", "self_attn.k_proj", "self_attn.v_proj"),
                           ("mlp.gate_up_proj", "mlp.gate_proj", "mlp.up_proj")):
        for pre in [k[:-len(f"{apart[0]}.weight")] for k in weights if k.endswith(f".{apart[0]}.weight")]:
            weights[f"{pre}{joined}.weight"] = kit.xp.concatenate([weights.pop(f"{pre}{name}.weight") for name in apart], axis=0)
    kit.fill(model, weights)


class _Vocoder:
    def __init__(self, kit, path: Path, rates: List[int]):
        self.kit = kit
        sd = {k: kit.cast(v, kit.float32) for k, v in kit.load(path).items()}

        def conv(at: str, n: str = ""):
            return kit.conv_weight(sd[f"{at}w{n}"]), kit.bias(sd[f"{at}b{n}"])

        self.start, self.start_groups, self.widen, self.out = conv("in0."), int(sd["in0.w"].shape[0]), conv("in1."), conv("out.")
        self.out_a = kit.per_channel(sd["out.a"])
        self.blocks = []
        for i, stride in enumerate(rates):
            scale, shift, up_a, up_b = (kit.per_channel(sd[f"b{i}.{name}"]) for name in ("sr_scale", "sr_bias", "up_a", "up_b"))
            units = [
                (kit.per_channel(sd[f"{at}a0"]), conv(at, "1"), int(sd[f"{at}w1"].shape[0]), dilation, kit.per_channel(sd[f"{at}a2"]), conv(at, "3"))
                for at, dilation in ((f"b{i}.r{ri}.", dilation) for ri, dilation in enumerate((1, 3, 9)))
            ]
            self.blocks.append((scale, shift, up_a, kit.upsample_weight(sd[f"b{i}.up_w"]), up_b, stride,
                                math.ceil(stride / 2) * 2 - (stride % 2), units))
        kit.eval(*sd.values())

    def decode(self, latents, state: Optional[dict] = None) -> np.ndarray:
        """The sound of some patches. `state` carries what the next call needs to go on without a seam."""
        kit, xp, axis = self.kit, self.kit.xp, self.kit.time_axis

        def snake(x, a):
            s = xp.sin(a * x)
            return x + (1.0 / (a + 1e-9)) * (s * s)

        def causal(key, x, weights, groups: int = 1, dilation: int = 1):
            pad = 6 * dilation
            x = xp.concatenate([state[key], x], axis=axis) if state and key in state else kit.lead_in(x, pad)
            if state is not None:
                state[key] = kit.tail(x, pad)
            return kit.conv(x, *weights, dilation, groups)

        with kit.inference():
            x = kit.conv(causal("in", kit.sound(latents), self.start, self.start_groups), *self.widen)
            for i, (scale, shift, up_a, up_w, up_b, stride, trim, units) in enumerate(self.blocks):
                x = kit.upsample(snake(x * scale + shift, up_a), up_w, stride)
                tail = kit.tail(x, trim) if trim and state is not None else None
                if trim:
                    x = kit.span(x, None, -trim)
                if tail is not None:
                    if i in state:
                        x = xp.concatenate([kit.span(x, None, trim) + state[i], kit.span(x, trim, None)], axis=axis)
                    state[i] = tail
                x = x + up_b
                for j, (a0, first, groups, dilation, a2, second) in enumerate(units):
                    y = causal((i, j), snake(x, a0), first, groups, dilation)
                    x = x + kit.conv(snake(y, a2), *second)
                if state is None:
                    kit.eval(x)
            x = xp.tanh(causal("out", snake(x, self.out_a), self.out))
            kit.eval(x, state or {})
            return kit.numpy(x.reshape(-1))


class _Synthesizer:
    def __init__(self, kit, wdir: Path):
        self.kit, self.backend_name = kit, kit.name
        self.cfg = json.loads((wdir / "config.json").read_text(encoding="utf-8"))
        self.patch_size = int(self.cfg["patch_size"])
        self.feat_dim = int(self.cfg["feat_dim"])
        self.max_length = int(self.cfg["max_length"])
        self.tokenizer = CaramelTokenizer(wdir / "tokenizer.json")
        raw = kit.load(wdir / "voices.safetensors")
        self.voices: Dict[str, Dict[str, object]] = {
            v: {**{part: kit.cast(raw[f"{v}.{part}"], kit.dtype) for part in ("bk", "bv", "rk", "rv")}, "vec": kit.numpy(raw[f"{v}.vec"])}
            for v in VOICES if f"{v}.bk" in raw
        }
        self.model = _acoustic_model(kit, self.cfg)
        _load_checkpoint(kit, self.model, wdir / "model.safetensors")
        self.vocoder = _Vocoder(kit, wdir / "vocoder.safetensors", self.cfg["vocoder_rates"])
        self._steps: Dict[tuple, object] = {}

    def _kept(self, key: tuple, make):
        """What `make` makes, once for each key."""
        if key not in self._steps:
            self._steps[key] = make()
        return self._steps[key]

    def _schedule(self, n_steps: int, schedule: str) -> tuple:
        kit = self.kit
        t_span, weights, zero = _guidance_schedule(n_steps, schedule)
        with kit.inference():
            table = kit.array(t_span[:-1] - t_span[1:]), kit.array(weights), self.model.estimator.time_table(t_span)
            kit.eval(*table)
        return *table, zero

    def _flow_step(self, b: int):
        kit, xp, est = self.kit, self.kit.xp, self.model.estimator

        def step(x, both_mu, t_emb, both_cond, w_s, dt_s):
            vel = est.velocity(x, both_mu, t_emb, both_cond)
            pos_v, neg_v = vel[:b], vel[b:]
            pf, nf = kit.cast(pos_v, kit.float32).reshape(b, -1), kit.cast(neg_v, kit.float32).reshape(b, -1)
            st = xp.sum(pf * nf, axis=1, keepdims=True) / (xp.sum(nf * nf, axis=1, keepdims=True) + 1e-8)
            base = neg_v * kit.cast(st.reshape(b, 1, 1), pos_v.dtype)
            guided = base + kit.cast(w_s * kit.cast(pos_v - base, kit.float32), pos_v.dtype)
            return x - kit.cast(dt_s, x.dtype) * guided

        return kit.compile(step)

    def _frame_step(self, cache_len: int):
        kit, xp, m = self.kit, self.kit.xp, self.model
        nb, nr = len(m.base_lm.layers), len(m.residual_lm.layers)

        def step(lm_h, patch, pos, *caches):
            bk, bv = list(caches[:nb]), list(caches[nb:2 * nb])
            rk, rv = list(caches[2 * nb:2 * nb + nr]), list(caches[2 * nb + nr:])
            stop = xp.argmax(m.stop_head(kit.silu(m.stop_proj(lm_h))), axis=-1)
            emb = m.enc_to_lm_proj(m.feat_encoder(patch[:, None, :, :]))
            mask = kit.cache_mask(cache_len, pos)
            nlm, nbk, nbv = m.base_lm.step(emb, bk, bv, pos, mask)
            nlm_q = m.fsq_layer(nlm)
            rin = m.fusion_concat_proj(xp.concatenate([nlm_q, emb], axis=-1))
            nres, nrk, nrv = m.residual_lm.step(rin, rk, rv, pos, mask)
            return (stop, nlm_q[:, 0, :], nres[:, 0, :], *nbk, *nbv, *nrk, *nrv)

        return kit.compile(step)

    def _prefix(self, text: str, voice: str, style: str):
        kit, xp, m, v = self.kit, self.kit.xp, self.model, self.voices[voice]
        text_ids = self.tokenizer.encode(f"({STYLES[style]}){text}" if STYLES[style] else text) + [AUDIO_START_ID]
        ref_prefix_len = int(v["bk"].shape[3])
        prefix_len = ref_prefix_len + len(text_ids)
        cap = min(4096, 6 * (len(text_ids) - 1) + 10)
        cache_len = 512
        while cache_len < prefix_len + cap + 4:
            cache_len *= 2
        cache_len = min(cache_len, self.max_length)
        cap = min(cap, max(1, cache_len - prefix_len - 1))

        text_emb = m.base_lm.embed_tokens(kit.tokens(text_ids))
        enc_out, base_kvs = m.base_lm(text_emb, causal=True, past_kvs=(v["bk"], v["bv"]), pos_offset=ref_prefix_len)
        res_in = m.fusion_concat_proj(xp.concatenate([enc_out, xp.zeros_like(enc_out)], axis=-1))
        res_out, res_kvs = m.residual_lm(res_in, causal=True, past_kvs=(v["rk"], v["rv"]), pos_offset=ref_prefix_len)
        caches = [kit.grow_cache(kv[part], cache_len - prefix_len) for kvs in (base_kvs, res_kvs) for part in (0, 1) for kv in kvs]
        return enc_out[:, -1, :], res_out[:, -1, :], caches, prefix_len, cap, cache_len

    def _frames(self, text: str, voice: str, seed: int, steps: int, style: str, schedule: str, b: int = 1):
        """Frame after frame, the next patch of each of `b` takes and whether that take stops with it."""
        kit, xp, m = self.kit, self.kit.xp, self.model
        with kit.inference():
            lm_h, res_h, caches, prefix_len, cap, cache_len = self._prefix(text, voice, style)
            shape = 1, self.patch_size, self.feat_dim
            prefix_cond = kit.zeros(shape)
            if b > 1:
                lm_h, res_h, prefix_cond, *caches = (kit.repeat(x, b) for x in (lm_h, res_h, prefix_cond, *caches))
            noise = xp.concatenate([kit.noise(seed + k, (cap, *shape)) for k in range(b)], axis=1)
            dts, ws, t_embs, zero = self._kept((steps, schedule), lambda: self._schedule(steps, schedule))
            flow_step = self._kept(("flow", b), lambda: self._flow_step(b))
            frame_step = self._kept(("frame", cache_len, b), lambda: self._frame_step(cache_len))
            kit.eval(lm_h, res_h, prefix_cond, noise, *caches)

            for i in range(cap):
                mu = xp.concatenate([m.lm_to_dit_proj(lm_h), m.res_to_dit_proj(res_h)], axis=-1).reshape(b, 2, -1)
                both_mu = xp.concatenate([mu, xp.zeros_like(mu)], axis=0)
                cp = m.estimator.cond_proj(prefix_cond)
                both_cond = xp.concatenate([cp, cp], axis=0)
                x = noise[i]
                for j in range(zero, steps):
                    x = flow_step(x, both_mu, t_embs[j], both_cond, ws[j], dts[j])
                stop, lm_h, res_h, *caches = frame_step(lm_h, x, kit.position(prefix_len + i), *caches)
                prefix_cond = x
                kit.eval(stop, x, lm_h, res_h, *caches)
                yield x, [i > 2 and flag == 1 for flag in stop.tolist()]

    def synthesize_single(self, text: str, voice: str, seed: int, steps: int, style: str, schedule: str, best_of: int) -> np.ndarray:
        kit, b = self.kit, max(1, min(4, int(best_of)))
        with kit.inference():
            takes, done, ends = [[] for _ in range(b)], [False] * b, []
            for i, (patch, stops) in enumerate(self._frames(text, voice, seed, steps, style, schedule, b)):
                for k in range(b):
                    if not done[k]:
                        takes[k].append(patch[k:k + 1])
                        if stops[k]:
                            done[k] = True
                            ends.append(i + 1)
                # once half of them are done, one that goes on for much longer has run away
                if all(done) or len(ends) >= (b + 1) // 2 and i + 1 >= int(np.median(ends) * 1.35) + 4:
                    break
            decoded = []
            for patches, stopped in zip(takes, done):
                joined = kit.xp.concatenate(patches, axis=1)
                wav = self.vocoder.decode(joined)
                decoded.append((kit.numpy(joined), wav, stopped))
            wav = decoded[_score_candidates(decoded, self.voices[voice]["vec"], SAMPLE_RATE)][1]
            kit.free()
            return wav

    def stream_single(self, text: str, voice: str, seed: int, steps: int, style: str, schedule: str) -> Iterator[np.ndarray]:
        state: dict = {}
        pending = []
        for patch, stops in self._frames(text, voice, seed, steps, style, schedule):
            pending.append(patch)
            if len(pending) == 2:
                yield self.vocoder.decode(self.kit.xp.concatenate(pending, axis=1), state)
                pending.clear()
            if stops[0]:
                break
        if pending:
            yield self.vocoder.decode(pending[0], state)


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
            self._impl = _Synthesizer(_MlxKit(), self.weights_dir)
        elif chosen == "torch":
            self._impl = _Synthesizer(_TorchKit(device), self.weights_dir)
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
