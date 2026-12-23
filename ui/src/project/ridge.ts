import { clamp } from "../util";
// Signal Ridge uses the dictation meter's three harmonics with a slower phase.
export function createRidge(canvas: HTMLCanvasElement) {
  const c = canvas.getContext("2d");
  if (!c) return;
  const pi = Math.PI,
    tau = pi * 2,
    { sin, cos, exp, pow } = Math;
  const setup = !!canvas.closest(".setup-header");
  const light = document.documentElement.dataset.appearance === "light";
  const w = (100 * canvas.clientWidth) / canvas.clientHeight;
  const quality = clamp(devicePixelRatio, 1, 2);
  canvas.width = Math.round(canvas.clientWidth * quality);
  canvas.height = Math.round(canvas.clientHeight * quality);
  c.setTransform(canvas.width / w, 0, 0, canvas.height / 100, 0, 0);
  c.lineJoin = "round";
  c.lineCap = "round";
  // Read the token directly so an in-flight color transition cannot supply the previous accent.
  const probe = document.createElement("canvas");
  probe.width = probe.height = 1;
  const swatch = probe.getContext("2d")!;
  swatch.fillStyle = "#346bf1";
  swatch.fillStyle = getComputedStyle(canvas).getPropertyValue("--accent").trim();
  swatch.fillRect(0, 0, 1, 1);
  const rgb = Array.from(swatch.getImageData(0, 0, 1, 1).data.subarray(0, 3));
  const hex = (v: number) => Math.round(v).toString(16).padStart(2, "0");
  const tone = (target: number, amount: number) => "#" + rgb.map((v) => hex(v + (target - v) * amount)).join("");
  const primary = tone(0, 0);
  const mono = Math.max(...rgb) - Math.min(...rgb) < 10;
  const presets: Record<string, string[]> = {
    "#346bf1": ["#6aabff", "#a4e2ff", "#7389ff", "#e9f6ff", "#070c1c"],
    "#ececed": ["#e0e4ed", "#f7fbff", "#969fb0", "#ffffff", "#101014"],
    "#f75198": ["#ff8fb7", "#ffd6c1", "#cc84fb", "#fff2e9", "#200f24"],
    "#1b7d50": ["#239471", "#0d705f", "#399b9e", "#156648", "#265d59"],
  };
  const [glint, tip, violet, rim, shadow] = presets[primary] ?? [
    tone(255, light ? 0.12 : 0.32),
    tone(light ? 0 : 255, light ? 0.18 : 0.68),
    tone(255, 0.21),
    tone(light ? 0 : 255, light ? 0.28 : 0.9),
    tone(0, 0.83),
  ];
  const alpha = (col: string, a: number) =>
    col.slice(0, 7) +
    clamp(Math.round(255 * a), 0, 255)
      .toString(16)
      .padStart(2, "0");
  const mix = (g: CanvasGradient, arr: string[]) => {
    arr.forEach((color, i) => g.addColorStop(i / (arr.length - 1), color));
    return g;
  };
  const hor = (x: number, r: number, ...a: string[]) => mix(c.createLinearGradient(x - r, 0, x + r, 0), a);
  const vert = (y: number, t: number, ...a: string[]) => mix(c.createLinearGradient(0, y, 0, t), a);
  const dot = (x: number, y: number, r: number, col: CanvasGradient) => {
    c.beginPath();
    c.arc(x, y, r, 0, tau);
    c.fillStyle = col;
    c.fill();
  };
  function glow(x: number, y: number, l: number, h: number, col: string, a: number) {
    c.save();
    c.translate(x, y);
    c.scale(l, h);
    const g = mix(c.createRadialGradient(0, 0, 0, 0, 0, 1), [
      alpha(col, a),
      alpha(col, a * 0.54),
      alpha(col, a * 0.15),
      alpha(col, 0),
    ]);
    c.fillStyle = g;
    c.fillRect(-1, -1, 2, 2);
    c.restore();
  }
  function trace(steps: number, colour: string, width: number, xy: (z: number) => void, opacity = 1) {
    c.beginPath();
    for (let i = 0; i <= steps; i++) xy(i / steps);
    c.globalAlpha = opacity;
    c.strokeStyle = colour;
    c.lineWidth = width;
    c.stroke();
    c.globalAlpha = 1;
  }
  // Keep a clear column for the project title and the step number.
  const compact = canvas.clientWidth < 520;
  const base = setup ? (compact ? 0.6 : 0.673) * w : (compact ? 0.725 : 0.776) * w,
    span = setup ? w * 0.635 : w * 0.526;
  function sky(x: number, y: number, k: number) {
    glow(x, y, span * 0.62, 52, primary, mono ? 0.082 : light ? 0.11 : 0.18);
    glow(x + 21, y, span * 0.38, 29, primary, k * (mono ? 0.37 : light ? 0.72 : 1));
  }
  // The voice meter's three partials and its sine envelope.
  function wave(x: number, j: number, t: number) {
    const p = x * tau,
      u = p * 3.3 - t * 4.8 + j * 0.26,
      d = p * 1.4 + t * 3.2 + j * 0.18;
    const y =
      0.66 * sin(u + 0.7 * sin(d)) + 0.28 * sin(p * 5.6 + t * 4 + j * 0.38) + 0.18 * sin(p * 8 - t * 6 - j * 0.52);
    return y * pow(Math.max(0, sin(pi * x)), 1.6) * (0.86 + 0.14 * sin(d));
  }
  // Leave room for the close button and the moon radius on narrow Changes panels.
  const rightLimit = canvas.closest(".changes-panel") ? w - 4800 / canvas.clientHeight - 17.4 : w;
  function landscape(t: number) {
    const x0 = base - span * 0.59,
      s = span * 1.13,
      sun = Math.min(base + span * 0.151, rightLimit);
    sky(sun - 58, 56, 0.14);
    glow(sun, 41, 74, 44, primary, mono ? 0.14 : 0.42);
    glow(sun, 48, 140, 14, glint, 0.24);
    const r = 17.4;
    dot(sun, 39, r, vert(20, 59, alpha(tip, 0.84), alpha(glint, 0.42), alpha(primary, 0.04)));
    c.save();
    c.clip();
    for (let j = 0; j < 13; j++) {
      const y = 33 + j * 2.13;
      c.fillStyle = alpha(light ? "#eaf4ee" : shadow, 0.36 + j * 0.025);
      c.fillRect(sun - 20, y, 40, 0.18 + j * 0.12);
    }
    c.restore();
    c.beginPath();
    c.arc(sun, 39, r, pi * 0.98, pi * 2.02);
    c.strokeStyle = alpha(rim, 0.83);
    c.lineWidth = 0.81;
    c.stroke();
    glow(sun, 46, 62, 1.72, tip, 0.58);
    const fill = hor(
      base,
      span * 0.54,
      ...[0, 0.45, 1, 1, 1, 0.6, 0].map((a) => alpha(light ? "#e4f1e9" : shadow, (light ? 0.07 : 0.14) * a)),
    );
    const ridge = hor(base, span * 0.56, alpha(primary, 0), primary, violet, glint, tip, primary, alpha(primary, 0));
    function mountain(q: number, z: number) {
      const a = q * tau,
        p = sin(q * pi);
      const left = exp(-((q - 0.453 - 0.115 * z) ** 2) / 0.0097);
      const right = exp(-((q - 0.802 + 0.067 * z) ** 2) / 0.0066);
      const peak = left * (20 + 3.2 * sin(t + z * 4.2)) + right * (18 + 2.4 * cos(0.9 * t + z * 5.5));
      return (
        60 +
        34 * z +
        4.2 * z * z +
        p *
          (3.2 * sin(2.3 * a - t * 0.47 - z * 6) +
            4.1 * cos(4.1 * a + t * 0.71 + z * 4) -
            peak +
            wave(q, z * 8, t * 0.26 + 1.4) * 5)
      );
    }
    for (let i = 0; i < 26; i++) {
      const z = i / 25,
        qmax = 244;
      c.beginPath();
      for (let j = 0; j <= qmax; j++) {
        const q = j / qmax;
        c.lineTo(x0 + s * q, mountain(q, z));
      }
      c.globalAlpha = (0.9 - 0.66 * z) * (i % 6 === 0 ? 1 : 0.59);
      c.strokeStyle = ridge;
      c.lineWidth = i % 6 === 0 ? 1.01 : 0.58;
      c.stroke();
      c.globalAlpha = 1;
      c.lineTo(x0 + s, 101);
      c.lineTo(x0, 101);
      c.closePath();
      c.fillStyle = fill;
      c.fill();
    }
    for (let i = 0; i < 27; i++) {
      const q = 0.16 + i * 0.027;
      trace(
        30,
        glint,
        0.39,
        (z) => {
          const u = q + (q - 0.63) * z * z * 0.18;
          c.lineTo(x0 + s * u, mountain(u, z));
        },
        0.17 * pow(sin(pi * q), 2),
      );
    }
  }
  return (seconds: number) => {
    c.clearRect(0, 0, w, 100);
    landscape(1.6 + seconds * 0.51);
  };
}
