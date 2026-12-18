"""`rbx tts ...`: Local Caramel-2 text-to-speech runtime, model download, caching, and warm worker for Fridae.

Caramel-2 (https://github.com/naklecha/caramel-2, Apache 2.0 by Cloudy Softwares Inc.) runs locally on
Apple Silicon via MLX, NVIDIA GPUs via MLX-CUDA or PyTorch CUDA, and CPU via PyTorch. Weights (~2.4 GB)
and an isolated Python runtime live under `<app_data>/tts/caramel-2/` so nothing is installed system-wide.
"""
from __future__ import annotations

import hashlib
import http.client
import json
import os
import platform
import re
import shutil
import subprocess
import sys
import tempfile
import urllib.error
import urllib.request
from pathlib import Path

import rbxpaths
from rbxcaramel import REPO_ID, SAMPLE_RATE, SCHEDULES, STYLES, VOICES, VOICE_INFO, WEIGHT_FILES

MODEL_ID = "caramel-2"
MODEL_NAME = "Caramel-2"
MODEL_BYTES = 2_550_000_000
HF_BASE = f"https://huggingface.co/{REPO_ID}/resolve/main"
USER_AGENT = "fridae-studios"
_CACHE_VERSION = "1"
_SYNTH_TIMEOUT = 600

# Approximate weights for byte-weighted progress when downloading the 5 model files
_FILE_WEIGHTS = {
    "config.json": 0.001,
    "tokenizer.json": 0.004,
    "voices.safetensors": 0.045,
    "vocoder.safetensors": 0.150,
    "model.safetensors": 0.800,
}

_COMMON_DEPS = [
    "tokenizers==0.22.2",
    "numpy==2.2.6",
    "scipy==1.15.3",
    "soundfile==0.13.1",
    "pyloudnorm==0.2.0",
    "safetensors>=0.4.5",
]

KOKORO_VOICES = [
    {"id": "af_heart", "label": "Kokoro · Heart (Female)", "engine": "kokoro", "sample_rate": 24000},
    {"id": "af_bella", "label": "Kokoro · Bella (Female)", "engine": "kokoro", "sample_rate": 24000},
    {"id": "am_adam", "label": "Kokoro · Adam (Male)", "engine": "kokoro", "sample_rate": 24000},
    {"id": "am_michael", "label": "Kokoro · Michael (Male)", "engine": "kokoro", "sample_rate": 24000},
]


class TtsError(RuntimeError):
    pass


# ------------------------------------------------------------------ paths & hardware
def default_data_dir() -> str:
    if not rbxpaths.FROZEN:
        return os.path.join(rbxpaths.KIT, "tts")
    plat = sys.platform
    home = os.path.expanduser("~")
    if plat == "darwin":
        base = os.path.join(home, "Library", "Application Support", "Fridae Studios")
    elif plat == "win32":
        base = os.path.join(os.environ.get("LOCALAPPDATA") or os.path.join(home, "AppData", "Local"), "Fridae Studios")
    else:
        base = os.path.join(os.environ.get("XDG_DATA_HOME") or os.path.join(home, ".local", "share"), "Fridae Studios")
    return os.path.join(base, "tts")


def model_root(data: str) -> str:
    return os.path.join(data, MODEL_ID)


def weights_dir(data: str) -> str:
    return os.path.join(model_root(data), "weights")


def venv_dir(data: str) -> str:
    return os.path.join(model_root(data), "venv")


def cache_dir(data: str) -> str:
    d = os.path.join(model_root(data), "cache")
    os.makedirs(d, exist_ok=True)
    return d


def venv_python(data: str) -> str:
    sub = os.path.join("Scripts", "python.exe") if os.name == "nt" else os.path.join("bin", "python")
    return os.path.join(venv_dir(data), sub)


def _clean_subprocess_env(extra: dict[str, str] | None = None) -> dict[str, str]:
    """Return an isolated subprocess env free of PyInstaller bundle paths and library overrides."""
    env = dict(os.environ)
    frozen = bool(getattr(sys, "frozen", False))
    meipass = getattr(sys, "_MEIPASS", None)
    strip_dirs = set()
    for p in (meipass, rbxpaths.KIT if frozen else None, os.path.dirname(os.path.abspath(__file__))):
        if p:
            strip_dirs.add(os.path.normcase(os.path.normpath(os.path.abspath(str(p)))))

    for var in ("LD_LIBRARY_PATH", "DYLD_LIBRARY_PATH", "DYLD_FALLBACK_LIBRARY_PATH"):
        orig_key = f"{var}_ORIG"
        if orig_key in env:
            orig = env.pop(orig_key)
            if orig:
                env[var] = orig
            else:
                env.pop(var, None)
        elif frozen and var in env:
            kept = [
                part for part in env[var].split(os.pathsep)
                if part and os.path.normcase(os.path.normpath(os.path.abspath(part))) not in strip_dirs
            ]
            if kept:
                env[var] = os.pathsep.join(kept)
            else:
                env.pop(var, None)

    if frozen:
        env.pop("PYTHONHOME", None)

    if "PYTHONPATH" in env:
        kept_py = [
            part for part in env["PYTHONPATH"].split(os.pathsep)
            if part and os.path.normcase(os.path.normpath(os.path.abspath(part))) not in strip_dirs
        ]
        if kept_py:
            env["PYTHONPATH"] = os.pathsep.join(kept_py)
        else:
            env.pop("PYTHONPATH", None)

    if extra:
        env.update(extra)
    return env


def _nvidia_cuda_major() -> int:
    smi = shutil.which("nvidia-smi")
    if not smi:
        return 0
    try:
        r = subprocess.run([smi], stdin=subprocess.DEVNULL, capture_output=True, text=True,
                           timeout=5, env=_clean_subprocess_env(), creationflags=rbxpaths.no_window())
        if r.returncode == 0:
            m = re.search(r"CUDA Version:\s*(\d+)\.", r.stdout or "")
            if m:
                return int(m.group(1))
    except (OSError, subprocess.SubprocessError, ValueError):
        pass
    return 0


def _has_nvidia_gpu() -> bool:
    smi = shutil.which("nvidia-smi")
    if not smi:
        return False
    try:
        r = subprocess.run([smi, "-L"], stdin=subprocess.DEVNULL, capture_output=True, text=True,
                           timeout=5, env=_clean_subprocess_env(), creationflags=rbxpaths.no_window())
        return r.returncode == 0 and "GPU " in (r.stdout or "")
    except (OSError, subprocess.SubprocessError):
        return False


def detect_hardware(plat: str | None = None, machine: str | None = None, nvidia: bool | None = None) -> dict:
    plat = plat or sys.platform
    machine = (machine or platform.machine()).lower()
    is_arm = machine in ("arm64", "aarch64")
    if plat == "darwin" and is_arm:
        return {"kind": "apple-silicon", "label": "Apple Silicon (MLX)", "preferred_backend": "mlx"}
    has_nv = _has_nvidia_gpu() if nvidia is None else bool(nvidia)
    if has_nv:
        if plat.startswith("linux"):
            return {"kind": "nvidia-linux", "label": "NVIDIA CUDA (MLX / PyTorch)", "preferred_backend": "mlx-cuda"}
        return {"kind": "nvidia", "label": "NVIDIA CUDA (PyTorch)", "preferred_backend": "torch-cuda"}
    return {"kind": "cpu", "label": "CPU (PyTorch)", "preferred_backend": "torch-cpu"}


def weights_present(data: str) -> bool:
    wdir = weights_dir(data)
    return all(os.path.isfile(os.path.join(wdir, f)) and os.path.getsize(os.path.join(wdir, f)) > 0 for f in WEIGHT_FILES)


def _probe_python(py: str) -> str | None:
    """Return 'mlx:...' or 'torch:...' if `py` can actually run Caramel-2, else None."""
    if not py or not os.path.isfile(py):
        return None
    code = (
        "import platform, sys, tokenizers, numpy, scipy, soundfile, pyloudnorm\n"
        "try:\n"
        "    import mlx.core as mx, mlx.nn\n"
        "    metal = False\n"
        "    cuda = False\n"
        "    try:\n"
        "        metal = hasattr(mx, 'metal') and bool(mx.metal.is_available())\n"
        "    except Exception:\n"
        "        pass\n"
        "    if not metal:\n"
        "        try:\n"
        "            cuda = hasattr(mx, 'cuda') and bool(mx.cuda.is_available())\n"
        "        except Exception:\n"
        "            pass\n"
        "    if metal:\n"
        "        print('mlx:metal')\n"
        "        sys.exit(0)\n"
        "    if cuda:\n"
        "        print('mlx:cuda')\n"
        "        sys.exit(0)\n"
        "    if sys.platform == 'darwin' and platform.machine().lower() in ('arm64', 'aarch64'):\n"
        "        print('mlx')\n"
        "        sys.exit(0)\n"
        "except Exception:\n"
        "    pass\n"
        "import torch, safetensors.torch\n"
        "print('torch:' + ('cuda' if torch.cuda.is_available() else 'mps' if hasattr(torch.backends, 'mps') and torch.backends.mps.is_available() else 'cpu'))\n"
    )
    try:
        r = subprocess.run([py, "-c", code], stdin=subprocess.DEVNULL, capture_output=True, text=True,
                           timeout=20, env=_clean_subprocess_env(), creationflags=rbxpaths.no_window())
        if r.returncode == 0:
            line = (r.stdout or "").strip().splitlines()[-1].strip()
            if line.startswith(("mlx", "torch")):
                return line
    except (OSError, subprocess.SubprocessError, IndexError):
        pass
    return None


def runtime_info(data: str) -> tuple[str | None, str | None]:
    """Return (python_executable, backend_label) for running Caramel-2, or (None, None)."""
    vp = venv_python(data)
    if os.path.isfile(vp):
        backend = _probe_python(vp)
        if backend:
            return vp, backend
    if not rbxpaths.FROZEN and sys.executable and os.path.isfile(sys.executable):
        backend = _probe_python(sys.executable)
        if backend:
            return sys.executable, backend
    return None, None


ELEVENLABS_API = "https://api.elevenlabs.io/v1"
ELEVENLABS_DEFAULT_MODEL = "eleven_multilingual_v2"
_EL_VOICE_RE = re.compile(r"^[A-Za-z0-9_-]{4,64}$")


def is_elevenlabs_voice(name: str | None) -> bool:
    if not isinstance(name, str):
        return False
    s = name.strip()
    return s.startswith("elevenlabs:") and bool(_EL_VOICE_RE.match(s[len("elevenlabs:"):]))


def elevenlabs_file() -> str:
    env_p = os.environ.get("FRIDAE_ELEVENLABS_FILE", "").strip()
    if env_p:
        return env_p
    return os.path.join(os.path.dirname(default_data_dir()), "elevenlabs.json")


def elevenlabs_config() -> dict:
    raw = rbxpaths.read_json(elevenlabs_file())
    data = raw if isinstance(raw, dict) else {}
    api_key = str(data.get("api_key") or os.environ.get("ELEVENLABS_API_KEY") or "").strip()
    model_id = str(data.get("model_id") or ELEVENLABS_DEFAULT_MODEL).strip() or ELEVENLABS_DEFAULT_MODEL
    voices = [v for v in (data.get("voices") or []) if isinstance(v, dict) and is_elevenlabs_voice(v.get("id"))]
    return {"connected": bool(api_key), "api_key": api_key, "model_id": model_id, "voices": voices}


def elevenlabs_pause_text(text: str) -> str:
    return (
        str(text or "")
        .replace("<p:200>", '<break time="0.2s" />')
        .replace("<p:500>", '<break time="0.5s" />')
        .replace("<p:900>", '<break time="0.9s" />')
    )


def all_voices() -> list[dict]:
    base = [VOICE_INFO[v] for v in VOICES] + list(KOKORO_VOICES)
    seen = {v["id"] for v in base}
    for ev in elevenlabs_config()["voices"]:
        if ev["id"] not in seen:
            base.append(ev)
            seen.add(ev["id"])
    return base


def check(data: str) -> dict:
    py, backend = runtime_info(data)
    has_weights = weights_present(data)
    hw = detect_hardware()
    return {
        "ok": True,
        "engine": py is not None,
        "runtime": py is not None,
        "weights": has_weights,
        "model": bool(py is not None and has_weights),
        "backend": backend or "",
        "hardware": hw["label"],
        "hardware_kind": hw["kind"],
        "model_name": MODEL_NAME,
        "model_id": MODEL_ID,
        "model_bytes": MODEL_BYTES,
        "sample_rate": SAMPLE_RATE,
        "voices": all_voices(),
        "tones": list(STYLES.keys()),
        "folder": model_root(data),
    }


# ------------------------------------------------------------------ setup
def _find_host_python() -> str | None:
    if not rbxpaths.FROZEN and sys.executable and os.path.isfile(sys.executable):
        return sys.executable
    for name in ("python3.12", "python3.13", "python3.11", "python3", "python"):
        p = shutil.which(name)
        if p:
            return p
    return None


def _run_cmd(cmd: list[str], what: str, timeout: int = 1200) -> str:
    try:
        r = subprocess.run(cmd, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                           text=True, encoding="utf-8", errors="replace", timeout=timeout,
                           env=_clean_subprocess_env(), creationflags=rbxpaths.no_window())
    except subprocess.TimeoutExpired:
        raise TtsError(f"{what} timed out after {timeout}s. Try again.")
    except OSError as exc:
        raise TtsError(f"{what} could not start: {exc}")
    if r.returncode != 0:
        tail = "\n".join((r.stdout or "").strip().splitlines()[-12:])
        raise TtsError(f"{what} failed (exit {r.returncode}).\n{tail}")
    return r.stdout or ""


def _pip_install(uv: str | None, py: str, packages: list[str], what: str, extra_args: list[str] | None = None) -> None:
    extra = list(extra_args or [])
    if uv:
        cmd = [uv, "pip", "install", "--python", py] + extra + packages
    else:
        cmd = [py, "-m", "pip", "install", "--no-input"] + extra + packages
    _run_cmd(cmd, what)


def _install_torch_with_deps(uv: str | None, vp: str, label: str, index_url: str | None = None) -> None:
    """Install PyTorch from its dedicated wheel index (avoiding uv PyPI CPU/CUDA shadowing), then common deps."""
    if index_url:
        _pip_install(uv, vp, ["torch"], label, extra_args=["--index-url", index_url])
        _pip_install(uv, vp, list(_COMMON_DEPS), "Installing Caramel-2 audio dependencies")
    else:
        _pip_install(uv, vp, ["torch"] + _COMMON_DEPS, label)


def setup_runtime(data: str, progress=lambda frac: None) -> str:
    py, backend = runtime_info(data)
    if py and backend:
        progress(1.0)
        return py

    os.makedirs(model_root(data), exist_ok=True)
    vdir = venv_dir(data)
    vp = venv_python(data)
    uv = shutil.which("uv")
    progress(0.05)

    if not os.path.isfile(vp):
        if uv:
            _run_cmd([uv, "venv", "--python", "3.12", vdir], "Creating Caramel-2 Python environment")
        else:
            host_py = _find_host_python()
            if not host_py:
                raise TtsError("Python 3.11+ or uv is required to set up Caramel-2 on this computer.")
            _run_cmd([host_py, "-m", "venv", vdir], "Creating Caramel-2 Python environment")
    progress(0.25)

    hw = detect_hardware()
    pref = hw["preferred_backend"]
    if pref == "mlx":
        try:
            _pip_install(uv, vp, ["mlx==0.32.5"] + _COMMON_DEPS, "Installing Caramel-2 (Apple Silicon MLX)")
        except TtsError:
            pass
        if not _probe_python(vp):
            _install_torch_with_deps(uv, vp, "Installing Caramel-2 (PyTorch fallback)")
    elif pref == "mlx-cuda":
        cuda_major = _nvidia_cuda_major()
        mlx_pkgs = (
            ["mlx[cuda13]==0.32.5"]
            if cuda_major >= 13
            else ["mlx[cuda]==0.32.5", "nvidia-cuda-runtime-cu12"]
        )
        try:
            _pip_install(uv, vp, mlx_pkgs + _COMMON_DEPS, "Installing Caramel-2 (NVIDIA MLX-CUDA)")
        except TtsError:
            pass
        if not _probe_python(vp):
            # MLX-CUDA failed or CUDA isn't visible to MLX on this driver: fall back to PyTorch CUDA (bundles runtime).
            _install_torch_with_deps(uv, vp, "Installing Caramel-2 (NVIDIA PyTorch)")
    elif pref == "torch-cuda":
        installed_cuda = False
        cuda_indexes = ("cu130", "cu128", "cu126", "cu124") if _nvidia_cuda_major() >= 13 else ("cu128", "cu126", "cu124")
        for cu in cuda_indexes:
            try:
                _install_torch_with_deps(
                    uv, vp, f"Installing Caramel-2 (PyTorch {cu.upper()})",
                    index_url=f"https://download.pytorch.org/whl/{cu}",
                )
                if _probe_python(vp):
                    installed_cuda = True
                    break
            except TtsError:
                continue
        if not installed_cuda:
            _install_torch_with_deps(
                uv, vp, "Installing Caramel-2 (PyTorch CPU fallback)",
                index_url="https://download.pytorch.org/whl/cpu",
            )
    else:
        cpu_idx = (
            "https://download.pytorch.org/whl/cpu"
            if sys.platform.startswith("linux") or sys.platform == "win32"
            else None
        )
        _install_torch_with_deps(uv, vp, "Installing Caramel-2 (PyTorch CPU)", index_url=cpu_idx)

    progress(0.95)
    if not _probe_python(vp):
        raise TtsError("Caramel-2 runtime finished installing, but its Python backend did not load.")
    progress(1.0)
    return vp


def download_file(url: str, dest: str, on_fraction=None, timeout: int = 120) -> None:
    os.makedirs(os.path.dirname(dest), exist_ok=True)
    part = dest + ".part"
    req = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r, open(part, "wb") as f:
            total = int(r.headers.get("Content-Length") or 0)
            got = 0
            for chunk in iter(lambda: r.read(1 << 20), b""):
                f.write(chunk)
                got += len(chunk)
                if on_fraction and total:
                    on_fraction(min(1.0, got / total))
        if total and got != total:
            raise TtsError(f"Download of {os.path.basename(dest)} stopped early ({got} of {total} bytes). Try again.")
        rbxpaths.replace(part, dest)
    except TtsError:
        rbxpaths.rm_quiet(part)
        raise
    except (urllib.error.URLError, http.client.HTTPException, OSError, ValueError) as exc:
        rbxpaths.rm_quiet(part)
        raise TtsError(f"Could not download {os.path.basename(dest)}: {exc}. Check the internet connection and try again.")
    except BaseException:
        rbxpaths.rm_quiet(part)
        raise


def setup_weights(data: str, progress=lambda frac: None, fetch=download_file) -> str:
    wdir = weights_dir(data)
    if weights_present(data):
        progress(1.0)
        return wdir
    os.makedirs(wdir, exist_ok=True)
    done_w = 0.0
    for fname in WEIGHT_FILES:
        dest = os.path.join(wdir, fname)
        w = _FILE_WEIGHTS.get(fname, 0.05)
        if os.path.isfile(dest) and os.path.getsize(dest) > 0:
            done_w += w
            progress(min(1.0, done_w))
            continue
        url = f"{HF_BASE}/{fname}"
        fetch(url, dest, lambda f, base=done_w, wt=w: progress(min(0.999, base + f * wt)))
        done_w += w
        progress(min(1.0, done_w))
    if not weights_present(data):
        raise TtsError("Caramel-2 model files are incomplete after download. Try again.")
    progress(1.0)
    return wdir


def setup(data: str, progress=lambda step, frac: None, fetch=download_file) -> dict:
    """Install the isolated Caramel-2 Python runtime (if needed) and download its weights (~2.4 GB)."""
    progress("runtime", 0.0)
    setup_runtime(data, lambda f: progress("runtime", f))
    progress("weights", 0.0)
    setup_weights(data, lambda f: progress("weights", f), fetch=fetch)
    return check(data)


# ------------------------------------------------------------------ synthesis & cache
def _cache_key(text: str, voice: str, tone: str, seed: int, steps: int, best_of: int, schedule: str) -> str:
    h = hashlib.sha256(_CACHE_VERSION.encode() + b"\0")
    for part in (MODEL_ID, text, voice, tone, str(seed), str(steps), str(best_of), schedule):
        h.update(str(part).encode("utf-8") + b"\0")
    return h.hexdigest()


def _script_path() -> str:
    here = os.path.join(os.path.dirname(os.path.abspath(__file__)), "rbxcaramel.py")
    if os.path.isfile(here):
        return here
    bundled = os.path.join(rbxpaths.KIT, "tts-runtime", "rbxcaramel.py")
    if os.path.isfile(bundled):
        return bundled
    return here


def _worker_env() -> dict:
    # rbxcaramel.py is standalone; never prepend PyInstaller's _internal dir to PYTHONPATH.
    return _clean_subprocess_env()


def synthesize_elevenlabs(data: str, text: str, out_wav: str, voice: str,
                          model_id: str | None = None, ffmpeg_path: str | None = None) -> dict:
    clean = str(text or "").strip()
    if not clean:
        raise ValueError("There is no text to speak.")
    if not is_elevenlabs_voice(voice):
        raise ValueError(f"Invalid ElevenLabs voice {voice!r}. Expected 'elevenlabs:<voice_id>'.")
    cfg = elevenlabs_config()
    api_key = cfg["api_key"]
    if not api_key:
        raise TtsError("ElevenLabs is not connected yet. Add your API key in Settings -> Connections.")
    vid = voice.strip()[len("elevenlabs:"):]
    model = (model_id or cfg["model_id"] or ELEVENLABS_DEFAULT_MODEL).strip()
    ssml = elevenlabs_pause_text(clean)
    el_cache = os.path.join(data, "elevenlabs", "cache")
    os.makedirs(el_cache, exist_ok=True)
    key = hashlib.sha256("\0".join(["el-v1", vid, model, ssml]).encode("utf-8")).hexdigest()
    cached_mp3 = os.path.join(el_cache, f"{key}.mp3")
    cached_wav = os.path.join(el_cache, f"{key}.wav")
    if os.path.isfile(cached_wav) and os.path.getsize(cached_wav) > 44:
        rbxpaths.copy_atomic(cached_wav, out_wav)
        return {"ok": True, "file": out_wav, "duration": round(_wav_duration(cached_wav), 3),
                "sample_rate": SAMPLE_RATE, "voice": voice, "model_id": model, "backend": "elevenlabs", "cached": True}
    if not (os.path.isfile(cached_mp3) and os.path.getsize(cached_mp3) > 128):
        url = f"{ELEVENLABS_API}/text-to-speech/{vid}?output_format=mp3_44100_128"
        payload = json.dumps({"text": ssml, "model_id": model}).encode("utf-8")
        req = urllib.request.Request(
            url, data=payload, method="POST",
            headers={
                "xi-api-key": api_key,
                "Content-Type": "application/json",
                "Accept": "audio/mpeg",
                "User-Agent": USER_AGENT,
            },
        )
        try:
            with urllib.request.urlopen(req, timeout=60) as resp:
                audio_bytes = resp.read()
        except urllib.error.HTTPError as exc:
            detail = ""
            try:
                body = json.loads(exc.read().decode("utf-8", "replace"))
                d = body.get("detail")
                detail = d.get("message") if isinstance(d, dict) else str(d or "")
            except Exception:
                pass
            if exc.code in (401, 403):
                raise TtsError("ElevenLabs rejected your API key. Update it in Settings -> Connections.")
            raise TtsError(f"ElevenLabs error (HTTP {exc.code}): {detail or exc.reason}")
        except (urllib.error.URLError, TimeoutError, http.client.HTTPException, OSError) as exc:
            raise TtsError(f"Could not reach ElevenLabs: {exc}")
        if len(audio_bytes) < 128:
            raise TtsError("ElevenLabs returned empty audio.")
        rbxpaths.write_atomic(cached_mp3, audio_bytes)

    ff = ffmpeg_path or shutil.which("ffmpeg")
    if ff:
        with tempfile.TemporaryDirectory() as tmp:
            wav_tmp = os.path.join(tmp, "el.wav")
            r = subprocess.run(
                [ff, "-nostdin", "-y", "-v", "error", "-i", cached_mp3, "-ar", str(SAMPLE_RATE),
                 "-ac", "1", "-c:a", "pcm_s16le", "-f", "wav", wav_tmp],
                stdin=subprocess.DEVNULL, capture_output=True, timeout=120,
                creationflags=rbxpaths.no_window(),
            )
            if r.returncode != 0 or not os.path.isfile(wav_tmp):
                raise TtsError("Could not decode ElevenLabs audio with ffmpeg: " + r.stderr.decode("utf-8", "replace").strip()[-200:])
            rbxpaths.copy_atomic(wav_tmp, cached_wav)
        rbxpaths.copy_atomic(cached_wav, out_wav)
        return {"ok": True, "file": out_wav, "duration": round(_wav_duration(cached_wav), 3),
                "sample_rate": SAMPLE_RATE, "voice": voice, "model_id": model, "backend": "elevenlabs", "cached": False}
    rbxpaths.copy_atomic(cached_mp3, out_wav)
    return {"ok": True, "file": out_wav, "duration": 0.0,
            "sample_rate": 44100, "voice": voice, "model_id": model, "backend": "elevenlabs", "cached": False}


def synthesize(data: str, text: str, out_wav: str, voice: str = "caramel-2-female",
               tone: str = "normal", seed: int = 697, steps: int = 16, best_of: int = 4,
               schedule: str = "cosine125_180", ffmpeg_path: str | None = None) -> dict:
    if is_elevenlabs_voice(voice):
        return synthesize_elevenlabs(data, text, out_wav, voice=voice, ffmpeg_path=ffmpeg_path)
    clean = str(text or "").strip()
    if not clean:
        raise ValueError("There is no text to speak.")
    if voice not in VOICES:
        raise ValueError(f"Unknown Caramel-2 voice {voice!r}. Choose from: {', '.join(VOICES)}")
    if tone not in STYLES:
        raise ValueError(f"Unknown Caramel-2 tone {tone!r}. Choose from: {', '.join(STYLES)}")
    if schedule not in SCHEDULES:
        raise ValueError(f"Unknown Caramel-2 schedule {schedule!r}.")
    best_of = max(1, min(4, int(best_of)))
    steps = max(2, int(steps))
    seed = int(seed)

    py, backend = runtime_info(data)
    if not py:
        raise TtsError("Caramel-2 is not installed yet. Install it in Settings -> Computers & Tools -> Shorts & Voice.")
    if not weights_present(data):
        raise TtsError("Caramel-2 model weights are not downloaded yet. Install them in Settings -> Computers & Tools -> Shorts & Voice.")

    cached = os.path.join(cache_dir(data), f"caramel-{_cache_key(clean, voice, tone, seed, steps, best_of, schedule)}.wav")
    if os.path.isfile(cached) and os.path.getsize(cached) > 44:
        rbxpaths.copy_atomic(cached, out_wav)
        dur = _wav_duration(cached)
        return {"ok": True, "file": out_wav, "duration": round(dur, 3), "took": 0.0,
                "sample_rate": SAMPLE_RATE, "voice": voice, "tone": tone, "backend": backend, "cached": True}

    env = _worker_env()
    if ffmpeg_path:
        env["FRIDAE_FFMPEG"] = ffmpeg_path
    with tempfile.TemporaryDirectory() as tmp:
        txt = os.path.join(tmp, "text.txt")
        raw = os.path.join(tmp, "out.wav")
        with open(txt, "w", encoding="utf-8") as f:
            f.write(clean)
        cmd = [
            py, _script_path(),
            "--weights", weights_dir(data),
            "--text-file", txt,
            "--output", raw,
            "--voice", voice,
            "--tone", tone,
            "--seed", str(seed),
            "--steps", str(steps),
            "--best-of", str(best_of),
            "--schedule", schedule,
            "--json",
        ]
        try:
            r = subprocess.run(cmd, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                               text=True, encoding="utf-8", errors="replace", timeout=_SYNTH_TIMEOUT,
                               creationflags=rbxpaths.no_window())
        except (OSError, subprocess.TimeoutExpired) as exc:
            raise TtsError(f"Caramel-2 could not run: {exc}")
        parsed = None
        for line in reversed((r.stdout or "").splitlines()):
            if line.startswith("{"):
                try:
                    parsed = json.loads(line)
                    break
                except ValueError:
                    pass
        if not parsed or not parsed.get("ok") or not os.path.isfile(raw):
            err = (parsed or {}).get("error") or "\n".join(((r.stderr or "") + "\n" + (r.stdout or "")).strip().splitlines()[-10:])
            raise TtsError(f"Caramel-2 failed: {err}")
        rbxpaths.copy_atomic(raw, cached)
        rbxpaths.copy_atomic(cached, out_wav)
        return {
            "ok": True,
            "file": out_wav,
            "duration": parsed.get("duration", round(_wav_duration(cached), 3)),
            "took": parsed.get("took", 0.0),
            "sample_rate": SAMPLE_RATE,
            "voice": voice,
            "tone": tone,
            "backend": parsed.get("backend") or backend,
            "cached": False,
        }


def _wav_duration(path: str) -> float:
    import wave as _wave
    try:
        with _wave.open(path, "rb") as w:
            rate = w.getframerate() or SAMPLE_RATE
            return w.getnframes() / float(rate)
    except Exception:
        return 0.0


def serve(data: str) -> int:
    """Proxy warm stdin/stdout JSON-line synthesis to rbxcaramel.py inside the Caramel-2 runtime."""
    py, _ = runtime_info(data)
    if not py or not weights_present(data):
        msg = (
            "Caramel-2 runtime needs repair. Click Repair in Settings -> Computers & Tools -> Voice."
            if weights_present(data)
            else "Caramel-2 is not installed yet."
        )
        print(msg, file=sys.stderr, flush=True)
        print(json.dumps({"ok": False, "error": msg}), flush=True)
        return 1
    cmd = [py, _script_path(), "--weights", weights_dir(data), "--serve"]
    proc = subprocess.Popen(cmd, env=_worker_env(), stdin=sys.stdin, stdout=sys.stdout, stderr=sys.stderr,
                            creationflags=rbxpaths.no_window())
    return proc.wait()


# ------------------------------------------------------------------ CLI
def _say(line: str) -> None:
    print(line, flush=True)


def _cmd_check(a) -> None:
    st = check(a.data)
    if a.json:
        _say(json.dumps(st, ensure_ascii=False))
    else:
        for k in ("model", "runtime", "weights", "backend", "hardware", "folder"):
            _say(f"{k}: {st[k]}")


def _cmd_setup(a) -> None:
    last = {"step": "", "tenth": -1}

    def progress(step: str, frac: float):
        if a.json_progress:
            _say(json.dumps({"step": step, "fraction": round(frac, 4)}))
            return
        tenth = int(frac * 10)
        if last["step"] != step or last["tenth"] != tenth:
            last["step"], last["tenth"] = step, tenth
            _say(f"{step}: {int(frac * 100)}%")

    try:
        st = setup(a.data, progress)
        _say(json.dumps({"ready": bool(st["model"]), "backend": st["backend"]}) if a.json_progress else f"ready: {str(st['model']).lower()}")
    except TtsError as exc:
        _say(json.dumps({"ready": False, "error": str(exc)}) if a.json_progress else f"ready: false")
        if not a.json_progress:
            print(exc, file=sys.stderr, flush=True)
        sys.exit(1)


def _cmd_speak(a) -> None:
    try:
        text = Path(a.text_file).read_text(encoding="utf-8") if a.text_file else (a.text or "")
        out = synthesize(a.data, text, a.out, voice=a.voice, tone=a.tone, seed=a.seed, steps=a.steps, best_of=a.best_of)
        _say(json.dumps(out, ensure_ascii=False))
    except (TtsError, ValueError, OSError) as exc:
        _say(json.dumps({"ok": False, "error": str(exc)}, ensure_ascii=False))
        sys.exit(1)


def _cmd_serve(a) -> None:
    sys.exit(serve(a.data))


def _cmd_voices(a) -> None:
    data = {"voices": all_voices(), "tones": list(STYLES.keys())}
    _say(json.dumps(data, indent=1, ensure_ascii=False))


def register(sub) -> None:
    p = sub.add_parser("tts", help="local text-to-speech with Caramel-2 (Apple Silicon MLX or PyTorch)")
    s = p.add_subparsers(dest="tts_cmd", required=True)

    def common(x):
        x.add_argument("--data", default=default_data_dir(), help="TTS folder beside stt/ and rag/")

    x = s.add_parser("check", help="check whether Caramel-2 runtime and weights are ready (no network)")
    common(x)
    x.add_argument("--json", action="store_true")
    x.set_defaults(fn=_cmd_check)

    x = s.add_parser("setup", help="install Caramel-2 runtime and download weights (~2.4 GB, once)")
    common(x)
    x.add_argument("--json-progress", action="store_true")
    x.set_defaults(fn=_cmd_setup)

    x = s.add_parser("speak", help="synthesize text to a 48 kHz WAV file with Caramel-2")
    common(x)
    x.add_argument("--text", help="text to speak")
    x.add_argument("--text-file", help="UTF-8 file with text to speak")
    x.add_argument("--out", required=True, help="output WAV path")
    x.add_argument("--voice", default="caramel-2-female", help="caramel-2-female, caramel-2-male, or elevenlabs:<voice_id>")
    x.add_argument("--tone", default="normal", choices=tuple(STYLES))
    x.add_argument("--seed", type=int, default=697)
    x.add_argument("--steps", type=int, default=16)
    x.add_argument("--best-of", type=int, default=4, choices=(1, 2, 3, 4))
    x.set_defaults(fn=_cmd_speak)

    x = s.add_parser("serve", help="run warm Caramel-2 JSON-line worker on stdin/stdout")
    common(x)
    x.set_defaults(fn=_cmd_serve)

    x = s.add_parser("voices", help="list available Fridae voice models and tones")
    x.set_defaults(fn=_cmd_voices)
