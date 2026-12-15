// Illustrative curves for the How it works cards. Not a measurement.
// Ported from the reference illus.py.

const logx = (f: number, W: number) => (Math.log10(f / 20) / 3) * W;

function bell(f: number, c: number, g: number, w: number): number {
  const s = w / 2.355;
  return g * Math.exp(-0.5 * (Math.log2(f / c) / s) ** 2);
}

function measured(f: number): number {
  return (
    bell(f, 45, 7, 0.6) +
    bell(f, 92, -9, 0.35) +
    bell(f, 160, 5, 0.5) +
    bell(f, 310, -4, 0.5) +
    bell(f, 900, 2.5, 1) +
    bell(f, 2600, -3, 0.7) +
    bell(f, 6000, 2, 1) +
    bell(f, 12000, -2, 0.8) +
    0.6 * Math.sin(Math.log2(f) * 7.3) -
    0.9 * Math.log2(Math.max(f, 20) / 1000)
  );
}

const target = (f: number) => -1.0 * Math.log2(f / 1000);
const corrected = (f: number) => target(f) + 0.18 * (measured(f) - target(f));
const correction = (f: number) => Math.max(-12, Math.min(6, target(f) - measured(f)));

function path(fn: (f: number) => number, W: number, H: number, R: number, n = 220): string {
  let d = '';
  for (let i = 0; i <= n; i++) {
    const f = 20 * 1000 ** (i / n);
    const x = logx(f, W);
    const y = H / 2 - (fn(f) / R) * (H / 2);
    d += (i ? 'L' : 'M') + x.toFixed(1) + ' ' + y.toFixed(1);
  }
  return d;
}

// Small versions for the How it works cards (280x110, ±14 dB).
function cardPath(fn: (f: number) => number): string {
  return path(fn, 280, 110, 14, 140);
}

function chirpPath(): string {
  let d = '';
  const N = 900;
  for (let i = 0; i <= N; i++) {
    const t = i / N;
    const ph = ((2 * Math.PI * 6 * (Math.exp(t * 3.2) - 1)) / 3.2) * 3;
    const env = Math.min(1, t * 12, (1 - t) * 12);
    const y = 55 - 40 * env * Math.sin(ph);
    d += (i ? 'L' : 'M') + (t * 280).toFixed(1) + ' ' + y.toFixed(1);
  }
  return d;
}

export const illustrationPaths = {
  measured: cardPath(measured),
  target: cardPath(target),
  corrected: cardPath(corrected),
  correction: cardPath(correction),
  chirp: chirpPath(),
};
