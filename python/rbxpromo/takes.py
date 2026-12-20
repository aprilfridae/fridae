"""Local explainer narration. The WAV sample clock owns the timeline.

Each beat is one complete spoken thought. Cue occurrences are one-based within
that thought. Beat ends are exclusive and include the requested trailing pause.
Only dry takes and their transcripts are cached, so edits to timing, captions,
or effects never require another voice pass.
"""
import hashlib
import io
import math
import random
import re
import struct
import tempfile
import wave
from dataclasses import dataclass
from pathlib import Path
from typing import Optional

import rbxpaths
from rbxpromo import audio, engine, recipe

_FPS = 30
_LIMIT = 45


class VoiceUnavailable(RuntimeError):
    """The local voice runtime failed to supply usable speech."""


class _Overlong(ValueError):
    """A valid take needs a shorter script."""


@dataclass(frozen=True)
class _Phrase:
    text: str
    display: list
    script: str  # normalized characters, without spaces
    cue: Optional[int]  # character offset in script


_SMALL = ("zero one two three four five six seven eight nine ten eleven twelve thirteen "
          "fourteen fifteen sixteen seventeen eighteen nineteen").split()
_TENS = "zero ten twenty thirty forty fifty sixty seventy eighty ninety".split()


def _integer(n):
    if n < 20:
        return _SMALL[n]
    if n < 100:
        return _TENS[n // 10] + (" " + _SMALL[n % 10] if n % 10 else "")
    scale, name = next((k, label) for k, label in (
        (10**9, " billion"), (10**6, " million"), (1000, " thousand"), (100, " hundred")
    ) if n >= k)
    return _integer(n // scale) + name + (" " + _integer(n % scale) if n % scale else "")


_UNITS = {"°/s": "degrees per second", "°": "degrees", "%": "percent", "hz": "hertz",
          "fps": "frames per second", "ms": "milliseconds", "s": "seconds",
          "mm": "millimeters", "cm": "centimeters", "km": "kilometers", "m": "meters"}
_QUANTITY = re.compile(r"(?<!\w)([+−-]?)((?:[0-9]{1,3}(?:,[0-9]{3}){1,3}|[0-9]{1,12})(?:\.[0-9]+)?)(?![0-9])"
                       r"(?:\s*(°/s\b|°|%|hz\b|fps\b|ms\b|s\b|[mck]?m\b))?(?!\w)", re.I)


def _expand(match):
    sign, value, unit = match.groups()
    value = value.replace(",", "")
    if unit and unit.lower() == "s" and re.fullmatch(r"[12][0-9]{2}0s", match.group(), re.I):
        return match.group()
    whole, _, fraction = value.partition(".")
    spoken = {"+": "plus ", "-": "minus ", "−": "minus ", "": ""}[sign] + _integer(int(whole))
    if fraction:
        spoken += " point " + " ".join(_SMALL[int(d)] for d in fraction)
    if unit:
        name = _UNITS[unit.lower()]
        if value == "1":
            name = {"°/s": "degree per second", "°": "degree", "fps": "frame per second",
                    "s": "second", "ms": "millisecond", "km": "kilometer",
                    "cm": "centimeter", "mm": "millimeter", "m": "meter"}.get(unit.lower(), name)
        spoken += " " + name
    return spoken


def _tokens(text):
    # Normalize numeric, hyphenated and typographic variants before comparing
    # script, ASR and display. Keep the original caption strings for rendering.
    text = _QUANTITY.sub(_expand, text).casefold().replace("’", "").replace("'", "")
    # Whisper and captions may put the unit in its own word.
    unit = text.strip(" .,;:!?")
    if unit in _UNITS:
        text = _UNITS[unit]
    return re.findall(r"[^\W_]+", text)


def _cue(beat, spoken):
    cue = beat.get("cue")
    if cue is None:
        return None
    name = beat["id"]
    if not isinstance(cue, dict) or cue.get("phrase", name) != name:
        raise ValueError(f"{name}.cue.phrase must refer to this beat.")
    word = cue.get("word")
    if word is None and set(cue) == {"phrase"}:
        return None
    target = _tokens(word) if isinstance(word, str) else []
    if not target:
        raise ValueError(f"{name}.cue.word must be non-empty.")
    hits = [i for i in range(len(spoken)) if spoken[i:i + len(target)] == target]
    if len(hits) > 1 and "occurrence" not in cue:
        raise ValueError(f"{name}.cue.occurrence is required for repeated word {word!r}.")
    occurrence = cue.get("occurrence", 1)
    if type(occurrence) is not int or not 1 <= occurrence <= len(hits):
        raise ValueError(f"{name}.cue.word {word!r} has {len(hits)} matches. Choose a valid occurrence starting at 1.")
    return sum(map(len, spoken[:hits[occurrence - 1]]))


def _prepare(beats):
    if not isinstance(beats, (list, tuple)) or not 1 <= len(beats) <= 12:
        raise ValueError("Provide 1 to 12 narration beats.")
    seen, phrases = set(), []
    pauses = 0
    for i, beat in enumerate(beats):
        name = beat.get("id") if isinstance(beat, dict) else None
        if not isinstance(name, str) or not name.strip() or name in seen:
            raise ValueError(f"beats[{i}].id must be non-empty and unique.")
        seen.add(name)
        say = beat.get("say")
        display = beat.get("display", say)
        for field, text in (("say", say), ("display", display)):
            if not isinstance(text, str) or not _tokens(text):
                raise ValueError(f"{name}.{field} must contain words.")
        pause = beat.get("pauseAfter", 0)
        if type(pause) not in (int, float) or not 0 <= pause <= _LIMIT:
            raise ValueError(f"{name}.pauseAfter must be finite seconds between 0 and 45.")
        pauses += pause
        if pauses >= _LIMIT:
            raise ValueError(f"{name}.pauseAfter leaves no room for speech within 45 seconds.")
        if beat.get("sound") not in (None, "shutter"):
            raise ValueError(f"{name}.sound must be shutter or omitted.")
        text = _QUANTITY.sub(_expand, " ".join(say.split()))
        spoken = _tokens(text)
        phrases.append(_Phrase(text, display.split(), "".join(spoken), _cue(beat, spoken)))
    return phrases


def _pcm(path):
    with wave.open(str(path), "rb") as wav:
        rate, count = wav.getframerate(), wav.getnframes()
        if wav.getnchannels() != 1 or wav.getsampwidth() != 2 or not 8000 <= rate <= 192000:
            raise VoiceUnavailable("Expected mono 16-bit PCM from the local voice.")
        if count > _LIMIT * rate:
            raise _Overlong("Shorten the narration to fit 45 seconds.")
        data = wav.readframes(count)
    if len(data) != 2 * count:
        raise VoiceUnavailable("Truncated voice WAV.")
    if not data or not any(data):
        raise VoiceUnavailable("The local voice returned a silent take.")
    return rate, data


def _synthesize(text, path, voice, tone, seed):
    try:
        return audio.voice(text, path, voice=voice, tone=tone, seed=seed)
    except engine.EngineError as exc:
        # audio.voice counts raw letters. "45°" for "forty five degrees"
        # fails its coverage check even though the entire script was heard.
        # Reuse its local take ONLY when the normalized transcript is exact.
        if not str(exc).startswith("The voice covered only part of the script"):
            raise
        if audio.is_caramel_voice(voice):
            key = "caramel-" + audio._key("caramel", text, voice, tone, seed, 4, 16)
        else:
            key = "voice-" + audio._key("voice", text, voice)
        cached = str(Path(audio._cache_dir()) / (key + ".wav"))
        if not Path(cached).is_file():
            raise
        result = audio.transcribe(cached)
        heard = " ".join(w["text"] for w in result["words"])
        def quantities(value):
            return re.sub(r"\ba (hundred|thousand)\b", r"one \1", " ".join(_tokens(value)))
        if quantities(heard) != quantities(text):
            raise
        rbxpaths.copy_atomic(cached, path)
        return result


def _take(cache, text, voice, tone, seed):
    key = audio._key("explainer-v1", engine.VOICE_MODEL, engine.ASR_MODEL, text, voice, tone, seed)
    wav, meta = cache / (key + ".wav"), cache / (key + ".json")
    info = rbxpaths.read_json(meta, {})
    if isinstance(info.get("words"), list) and wav.is_file():
        try:
            rate, data = _pcm(wav)
            if info.get("digest") == _digest(rate, data):
                return rate, data, info["words"]
        except (VoiceUnavailable, OSError, ValueError, EOFError, wave.Error):
            pass  # Rebuild stale, incomplete or damaged cache entries.
    with tempfile.TemporaryDirectory(dir=cache) as tmp:
        path = str(Path(tmp) / "take.wav")
        result = _synthesize(text, path, voice, tone, seed)
        rate, data = _pcm(path)
        words = result.get("words") or []
        rbxpaths.copy_atomic(path, wav)
        rbxpaths.write_json(meta, {"digest": _digest(rate, data), "words": words})
        return rate, data, words


def _digest(rate, data):
    return hashlib.sha256(struct.pack("<I", rate) + data).hexdigest()


def _times(words, script, duration):
    """Character intervals allow one ASR token to span several caption words, or vice versa."""
    heard, times = [], []
    previous = 0
    words = list(words)
    for index, word in enumerate(words):
        if not isinstance(word, dict) or not isinstance(word.get("text"), str):
            return []
        token = "".join(_tokens(word["text"]))
        if not token:
            continue
        start, end = word.get("start"), word.get("end")
        if type(start) not in (float, int) or type(end) not in (float, int):
            return []
        # Whisper uses a zero span if the last word has no end timestamp.
        if index == len(words) - 1 and end == start:
            end = duration
        elif end == start and start > previous:
            # A word immediately after a pause can share its end with the
            # next onset. Use the gap without moving other measured words.
            start = max(previous, end - .18)
        elif end == start and index + 1 < len(words):
            following = words[index+1]
            if (isinstance(following,dict) and following.get("start") == end
                    and type(following.get("end")) in (float,int) and following["end"] > end):
                # A fused article and noun. Share their measured interval.
                fraction = len(token) / max(1,len(token) + len(str(following.get("text",""))))
                end += fraction * (following["end"]-end)
                words[index+1] = dict(following,start=end)
        if not previous <= start < end <= duration + .001 or start >= duration:
            return []
        previous = end = min(end, duration)
        offset = len(times)
        for scale in ("hundred", "thousand"):
            if token.startswith("one" + scale) and script.startswith("a" + scale, offset):
                token = "a" + token[3:]
        heard.append(token)
        step = (end - start) / len(token)
        times.extend((start + i * step, start + (i + 1) * step) for i in range(len(token)))
    return times if "".join(heard) == script else []


def _align(phrase, words, offset, duration, name, warnings):
    display, script, cue = phrase.display, phrase.script, phrase.cue
    times = _times(words, script, duration)
    cue_time = times[cue][0] if times and cue is not None else 0
    tokens = ["".join(_tokens(t)) for t in display]
    if not times or "".join(tokens) != script or not all(tokens):
        reason = "weak voice alignment" if not times else "different display text"
        detail = " Cue uses phrase start." if not times and cue is not None else ""
        warnings.append(f"{name}: {reason}. Using phrase timing for captions.{detail}")
        # Retain every authored word for the renderer's caption pagination.
        tokens = ["x"] * len(display)
        times = [(i * duration / len(display), (i + 1) * duration / len(display)) for i in range(len(display))]
    captions, pos = [], 0
    for text, token in zip(display, tokens):
        start = times[pos][0]
        pos += len(token)
        captions.append(dict(text=text, start=round(offset + start, 6), end=round(offset + times[pos - 1][1], 6)))
    return captions, cue_time


def _shutter(pcm, at, rate):
    """Two short damped clicks mixed quietly under speech, with peak headroom."""
    noise = random.Random(697)
    for i in range(min(rate // 10, len(pcm) // 2 - at)):
        t = i / rate
        envelope = math.exp(-180 * t)
        if t >= .035:
            envelope += .6 * math.exp(-130 * (t - .035))
        click = envelope * (noise.uniform(-1, 1) + math.sin(2 * math.pi * 1650 * t))
        pos = (at + i) * 2
        sample, = struct.unpack_from("<h", pcm, pos)
        room = (32767 - abs(sample)) / 32768
        struct.pack_into("<h", pcm, pos, sample + int(650 * max(0, room) * click))


def _frame(sample, rate):
    # Nearest frame, with exact halves rounded up as in the JS renderer.
    return (sample * _FPS + rate // 2) // rate


def narrate(beats, folder, cache_dir, voice=None, tone="normal", seed=697, on_progress=None):
    """Build narration.wav, renderer words (seconds), 30 fps markers and warnings.

    on_progress receives a fraction after each take, including cache hits.
    Authored errors raise ValueError. VoiceUnavailable allows the caller to
    offer a clearly labelled silent animatic.
    """
    phrases = _prepare(beats)
    if voice is None:
        voice = audio.default_voice()
        if audio.is_elevenlabs_voice(voice):
            voice = "af_heart"
    voice = voice.strip() if isinstance(voice, str) else ""
    if not audio.is_local_voice(voice):
        raise ValueError("Choose a local Supertonic 3, Caramel-2 or Kokoro voice.")
    if tone not in recipe.VOICE_TONES or type(seed) is not int:
        raise ValueError("Choose a supported tone and an integer seed.")
    output = Path(folder).resolve() / "narration.wav"
    cache = Path(cache_dir).resolve()
    cache.mkdir(parents=True, exist_ok=True)
    pcm, rate = bytearray(), None
    markers, captions, warnings = [], [], []
    for i, (beat, phrase) in enumerate(zip(beats, phrases)):
        name = beat["id"]
        try:
            hz, data, words = _take(cache, phrase.text, voice, tone, seed)
        except _Overlong as exc:
            raise ValueError(f"{name}.say: {exc}") from exc
        except Exception as exc:
            raise VoiceUnavailable(f"{name}: local voice failed. {exc}") from exc
        if rate is not None and hz != rate:
            raise VoiceUnavailable(f"{name}: voice sample rate changed between takes.")
        rate = hz
        start = len(pcm) // 2
        count = len(data) // 2
        end = start + count + round(beat.get("pauseAfter", 0) * rate)
        if end > _LIMIT * rate:
            raise ValueError(f"{name}: narration exceeds 45 seconds. Shorten the script or pauses.")
        aligned, cue = _align(phrase, words, start / rate, count / rate, name, warnings)
        captions.extend(aligned)
        pcm.extend(data)
        cue_sample = min(start + count - 1, start + round(cue * rate))
        if beat.get("sound") == "shutter":
            _shutter(pcm, cue_sample, rate)
        pcm.extend(bytes(2 * (end - start - count)))
        # Round absolute boundaries once. Only the final frame must cover the full tail.
        first = _frame(start, rate)
        last = math.ceil(end * _FPS / rate) if i + 1 == len(beats) else _frame(end, rate)
        if last <= first:
            raise VoiceUnavailable(f"{name}: voice take shorter than a frame.")
        event = min(last - 1, _frame(cue_sample, rate))
        markers.append(dict(id=name, startFrame=first, endFrame=last, cueFrame=event))
        if on_progress:
            on_progress((i + 1) / len(beats))

    buf = io.BytesIO()
    with wave.open(buf, "wb") as wav:
        wav.setparams((1, 2, rate, 0, "NONE", ""))
        wav.writeframes(pcm)
    rbxpaths.write_atomic(output, buf.getvalue())
    return dict(audio=str(output), words=captions, beats=markers, warnings=warnings)
