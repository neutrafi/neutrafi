// Room target card curves, ported from rust/crates/nf-target/src/room.rs (preset_raw_db).
// Normalised to 0 dB at 1 kHz. Path strings are built once at build time for the landing cards.

const log2 = Math.log2;

const low = (f: number, c: number, g: number, o: number) => g / (1 + (f / c) ** o);
const high = (f: number, c: number, g: number, o: number) => g / (1 + (c / f) ** o);
const bell = (f: number, c: number, g: number, w: number) => {
  const s = w / 2.355;
  return g * Math.exp(-0.5 * (log2(f / c) / s) ** 2);
};
const tilt = (f: number, s: number, a: number, b: number) =>
  s * log2(Math.min(Math.max(f, a), b) / 1000);

const P: Record<string, (f: number) => number> = {
  'Living-room warm': (f) => low(f, 150, 6.6, 4) + high(f, 1800, -2.4, 4),
  'Natural slope': (f) => tilt(f, -1, 20, 20000),
  'Classic hi-fi': (f) => tilt(f, -0.86, 160, 20000),
  'Studio flat': () => 0,
  'Studio reference': (f) => {
    const s =
      f <= 1600 ? 0 : f <= 10000 ? -1.5 * log2(f / 1600) : -1.5 * log2(10000 / 1600) - 3 * log2(f / 10000);
    return low(f, 160, 1, 4) + s;
  },
  'Cinema, large room': (f) => (f <= 2000 ? 0 : -3 * log2(f / 2000)),
  'Movie impact': (f) => low(f, 120, 5.5, 4) + high(f, 4000, -2.5, 4),
  Relaxed: (f) => low(f, 150, 2, 4) + high(f, 3500, -3, 3) + bell(f, 4500, -1, 1),
  'Tight bass': (f) => {
    const b =
      f < 35
        ? 2 - 3 * log2(35 / f)
        : f <= 80
          ? 2
          : f <= 250
            ? 2 * (1 - log2(f / 80) / log2(250 / 80))
            : 0;
    const t = f > 1500 ? (-5 * log2(f / 1500)) / log2(20000 / 1500) : 0;
    return b + t;
  },
};

const W = 240;
const H = 90;
const R = 10; // ±10 dB

export function targetPath(fn: (f: number) => number): string {
  const ref = fn(1000);
  let d = '';
  for (let i = 0; i <= 120; i++) {
    const f = 20 * 1000 ** (i / 120);
    const x = (i / 120) * W;
    const y = H / 2 - ((fn(f) - ref) / R) * (H / 2);
    d += (i ? 'L' : 'M') + x.toFixed(1) + ' ' + y.toFixed(1);
  }
  return d;
}

export type TargetCard = {
  name: string;
  description: string;
  source: string;
  own?: boolean;
  selected?: boolean;
  path: string;
};

const cards: Omit<TargetCard, 'path'>[] = [
  {
    name: 'Living-room warm',
    description: 'Fuller bass, slightly softer treble.',
    source: 'Harman in-room research',
    selected: true,
  },
  {
    name: 'Natural slope',
    description: 'About −1 dB per octave, as a good speaker measures in a room.',
    source: 'Toole & Olive · CTA-2034',
  },
  {
    name: 'Classic hi-fi',
    description: 'Flat to 160 Hz, then a gentle fall.',
    source: 'Brüel & Kjær, 1974',
  },
  {
    name: 'Studio flat',
    description: 'Flat, the near-field studio convention.',
    source: 'ITU-R BS.1116 · EBU 3276',
  },
  {
    name: 'Studio reference',
    description: 'Flat mids, falling above 1.6 kHz.',
    source: 'Dolby Atmos Music guidance',
  },
  {
    name: 'Cinema, large room',
    description: 'Flat to 2 kHz, then −3 dB per octave.',
    source: 'SMPTE ST 202 X-curve',
  },
  {
    name: 'Movie impact',
    description: 'About +5 dB at 80 Hz with softened treble.',
    source: 'Neutrafi-authored',
    own: true,
  },
  {
    name: 'Relaxed',
    description: 'Gentle bass lift, softer 3–6 kHz for long sessions.',
    source: 'Neutrafi-authored',
    own: true,
  },
];

export const targetCards: TargetCard[] = cards.map((card) => ({
  ...card,
  path: targetPath(P[card.name]),
}));

export const alsoTargets = [
  'Room-adaptive',
  'Cinema, small room',
  'Tight bass',
  'Night add-on',
  'Dialogue add-on',
  'Custom curve',
];
