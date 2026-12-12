import "./audioCard.css";

// Markdown replies and sent files share one player. Don't request audio just to render a transcript.
let active: { button: HTMLButtonElement; toggle(): void; dispose(): void } | undefined;
const clock = (seconds: number) => Math.floor(seconds / 60) + ":" + String(Math.floor(seconds % 60)).padStart(2, "0");

document.addEventListener("click", (event) => {
  const button = (event.target as Element)?.closest?.<HTMLButtonElement>(".file-card[data-audio] button.fc-play");
  if (!button) return;
  event.preventDefault();
  if (active?.button === button) return active.toggle();
  const card = button.closest<HTMLElement>(".file-card")!;
  const url = card.querySelector<HTMLAnchorElement>("a[download]")?.href;
  const wave = card.querySelector<HTMLElement>(".fc-wave");
  if (!url || !wave) return;
  active?.dispose();
  const original = button.innerHTML;
  const name = card.querySelector(".fc-name")?.textContent || "audio";
  const abort = new AbortController();
  const observer = new MutationObserver(() => {
    if (!button.isConnected || !wave.isConnected || card.querySelector<HTMLAnchorElement>("a[download]")?.href !== url) dispose();
  });
  observer.observe(document.body, {childList: true, subtree: true});
  let context: AudioContext, buffer: AudioBuffer, source: AudioBufferSourceNode | undefined;
  let offset = 0, start = 0, frame = 0;
  const slider = document.createElement("input");
  slider.type = "range";
  slider.step = "any";
  slider.setAttribute("aria-label", "Seek " + name);
  const bars = document.createElement("span"), elapsed = document.createElement("span"), total = document.createElement("span");
  bars.className = "fc-bars";
  function label(action: string) {
    button.title = action + " " + name;
    button.setAttribute("aria-label", button.title);
  }
  function paint() {
    const position = source ? Math.min(buffer.duration, context.currentTime - start) : offset;
    slider.value = String(position);
    const time = clock(position);
    if (elapsed.textContent !== time) {
      elapsed.textContent = time;
      slider.setAttribute("aria-valuetext", time + " of " + total.textContent);
    }
    const played = Math.floor(position / buffer.duration * bars.children.length);
    if (bars.dataset.played !== String(played)) {
      bars.dataset.played = String(played);
      Array.from(bars.children).forEach((bar, i) => bar.classList.toggle("played", i < played));
    }
    if (source) frame = requestAnimationFrame(paint);
  }
  function pause() {
    cancelAnimationFrame(frame);
    if (source) {
      offset = context.currentTime - start;
      source.onended = null;
      source.stop();
      source.disconnect();
      source = undefined;
    }
    button.innerHTML = original;
    label("Play");
  }
  function dispose() {
    observer.disconnect();
    abort.abort();
    pause();
    void context?.close();
    wave.replaceChildren();
    wave.hidden = true;
    card.classList.remove("fc-expanded");
    active = undefined;
  }
  function play() {
    if (offset >= buffer.duration) offset = 0;
    source = context.createBufferSource();
    source.buffer = buffer;
    source.connect(context.destination);
    source.onended = () => { pause(); offset = 0; paint(); };
    start = context.currentTime - offset;
    source.start(0, offset);
    label("Pause");
    button.innerHTML = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M5 4H10V20H5ZM14 4H19V20H14Z" fill="currentColor"/></svg>';
    paint();
  }
  slider.oninput = () => {
    const playing = !!source;
    if (playing) pause();
    offset = slider.valueAsNumber;
    if (playing) play(); else paint();
  };
  active = {button, dispose, toggle() {
    if (!buffer) dispose();
    else if (source) pause();
    else play();
  }};
  async function load() {
    label("Cancel loading");
    wave.hidden = false;
    wave.textContent = "Loading…";
    wave.setAttribute("role", "status");
    card.classList.add("fc-expanded");
    context = new AudioContext();
    await context.resume();
    const response = await fetch(url, {signal: abort.signal});
    if (!response.ok) throw Error("Audio unavailable");
    buffer = await context.decodeAudioData(await response.arrayBuffer());
    if (abort.signal.aborted) return;
    const samples = buffer.getChannelData(0);
    const peaks = Array.from({length: 42}, (_, i) => {
      let peak = 0;
      for (let j = Math.floor(i * samples.length / 42); j < (i + 1) * samples.length / 42; j++)
        peak = Math.max(peak, Math.abs(samples[j]));
      return peak;
    });
    const max = Math.max(0.001, ...peaks);
    for (const peak of peaks) {
      const bar = document.createElement("i");
      bar.style.height = Math.max(12, peak / max * 100) + "%";
      bars.append(bar);
    }
    slider.max = String(buffer.duration);
    total.textContent = clock(buffer.duration);
    wave.removeAttribute("role");
    wave.replaceChildren(bars, slider, elapsed, total);
    play();
  }
  void load().catch(() => {
    if (abort.signal.aborted) return;
    dispose();
    wave.hidden = false;
    wave.setAttribute("role", "status");
    wave.textContent = "Preview unavailable";
    label("Retry");
  });
});
window.addEventListener("pagehide", () => active?.dispose());
