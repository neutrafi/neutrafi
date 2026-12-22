import type { ParametricBand } from '../types'

export interface Coeffs {
  b0: number
  b1: number
  b2: number
  a1: number
  a2: number
}

/** The filter a band plays: the same formulas as `BiquadCoeffs::new` in nf-eq. */
export function biquadCoeffs(band: ParametricBand, sampleRate: number): Coeffs {
  const frequency = Math.min(Math.max(band.frequencyHz, 1), Math.max(1, sampleRate * 0.5 - 1))
  const w0 = (2 * Math.PI * frequency) / sampleRate
  const cos = Math.cos(w0)
  const q = Math.min(18, Math.max(0.1, band.q))
  const alpha = Math.sin(w0) / (2 * q)
  const a = 10 ** (band.gainDb / 40)
  const beta = 2 * Math.sqrt(a) * alpha
  // b0, b1, b2, a0, a1, a2
  let c: [number, number, number, number, number, number]
  switch (band.kind) {
    case 'peaking':
      c = [1 + alpha * a, -2 * cos, 1 - alpha * a, 1 + alpha / a, -2 * cos, 1 - alpha / a]
      break
    case 'lowShelf':
      c = [
        a * (a + 1 - (a - 1) * cos + beta),
        2 * a * (a - 1 - (a + 1) * cos),
        a * (a + 1 - (a - 1) * cos - beta),
        a + 1 + (a - 1) * cos + beta,
        -2 * (a - 1 + (a + 1) * cos),
        a + 1 + (a - 1) * cos - beta,
      ]
      break
    case 'highShelf':
      c = [
        a * (a + 1 + (a - 1) * cos + beta),
        -2 * a * (a - 1 + (a + 1) * cos),
        a * (a + 1 + (a - 1) * cos - beta),
        a + 1 - (a - 1) * cos + beta,
        2 * (a - 1 - (a + 1) * cos),
        a + 1 - (a - 1) * cos - beta,
      ]
      break
    case 'lowPass':
      c = [(1 - cos) / 2, 1 - cos, (1 - cos) / 2, 1 + alpha, -2 * cos, 1 - alpha]
      break
    case 'highPass':
      c = [(1 + cos) / 2, -(1 + cos), (1 + cos) / 2, 1 + alpha, -2 * cos, 1 - alpha]
      break
    case 'notch':
      c = [1, -2 * cos, 1, 1 + alpha, -2 * cos, 1 - alpha]
      break
    case 'bandPass':
      c = [alpha, 0, -alpha, 1 + alpha, -2 * cos, 1 - alpha]
      break
    case 'allPass':
      c = [1 - alpha, -2 * cos, 1 + alpha, 1 + alpha, -2 * cos, 1 - alpha]
      break
  }
  const [b0, b1, b2, a0, a1, a2] = c
  return { b0: b0 / a0, b1: b1 / a0, b2: b2 / a0, a1: a1 / a0, a2: a2 / a0 }
}

/** What a band does to a tone at `hz`, in dB. */
export function bandResponseDb(band: ParametricBand, hz: number, sampleRate = 48000): number {
  const { b0, b1, b2, a1, a2 } = biquadCoeffs(band, sampleRate)
  const w = (2 * Math.PI * hz) / sampleRate
  const magnitude = (x0: number, x1: number, x2: number) =>
    Math.hypot(
      x0 + x1 * Math.cos(w) + x2 * Math.cos(2 * w),
      x1 * Math.sin(w) + x2 * Math.sin(2 * w),
    )
  const gain = magnitude(b0, b1, b2) / magnitude(1, a1, a2)
  return gain > 0 ? 20 * Math.log10(gain) : -120
}
