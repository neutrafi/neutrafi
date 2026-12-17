import type { FilterKind, ParametricBand, Profile } from '../types'

const CAMILLA_TYPES: Record<FilterKind, string> = {
  peaking: 'Peaking',
  lowShelf: 'Lowshelf',
  highShelf: 'Highshelf',
  lowPass: 'Lowpass',
  highPass: 'Highpass',
  notch: 'Notch',
  bandPass: 'Bandpass',
  allPass: 'Allpass',
}

const GAIN_KINDS = new Set<FilterKind>(['peaking', 'lowShelf', 'highShelf'])

function esc(value: string): string {
  return value.replace(/"/g, '\\"')
}

function bandsOf(profile: Profile): ParametricBand[] {
  return profile.correction.mode === 'room' ? (profile.correction.bands ?? []) : []
}

function preampOf(profile: Profile): number {
  return profile.correction.mode === 'room' ? (profile.correction.preampDb ?? 0) : 0
}

/** CamillaDSP 4.1 YAML filters and a two-channel pipeline. */
export function camillaDspYaml(profile: Profile): string {
  const lines: string[] = [
    '---',
    `title: "${esc(profile.name)}"`,
    'description: "Neutrafi correction; CamillaDSP 4.1 format"',
    'filters:',
    '  preamp:',
    '    type: Gain',
    '    parameters:',
    `      gain: ${preampOf(profile).toFixed(2)}`,
    '      scale: dB',
  ]
  const names: [string[], string[]] = [[], []]
  let count = 0
  for (const band of bandsOf(profile)) {
    if (!band.enabled) continue
    count += 1
    const name = `band_${count}`
    lines.push(
      `  ${name}:`,
      '    type: Biquad',
      '    parameters:',
      `      type: ${CAMILLA_TYPES[band.kind]}`,
      `      freq: ${band.frequencyHz.toFixed(3)}`,
    )
    if (GAIN_KINDS.has(band.kind)) {
      lines.push(`      gain: ${band.gainDb.toFixed(3)}`)
    }
    lines.push(`      q: ${band.q.toFixed(3)}`)
    if (band.channel === 'left') names[0].push(name)
    else if (band.channel === 'right') names[1].push(name)
    else {
      names[0].push(name)
      names[1].push(name)
    }
  }
  lines.push('', 'pipeline:')
  names.forEach((channelNames, channel) => {
    lines.push('  - type: Filter', `    channels: [${channel}]`, '    names:', '      - preamp')
    for (const name of channelNames) lines.push(`      - ${name}`)
  })
  return `${lines.join('\n')}\n`
}

interface Coeffs {
  b0: number
  b1: number
  b2: number
  a1: number
  a2: number
}

function shelves(kind: FilterKind, a: number, cos: number, beta: number) {
  if (kind === 'lowShelf') {
    return {
      b0: a * (a + 1 - (a - 1) * cos + beta),
      b1: 2 * a * (a - 1 - (a + 1) * cos),
      b2: a * (a + 1 - (a - 1) * cos - beta),
      a0: a + 1 + (a - 1) * cos + beta,
      a1: -2 * (a - 1 + (a + 1) * cos),
      a2: a + 1 + (a - 1) * cos - beta,
    }
  }
  return {
    b0: a * (a + 1 + (a - 1) * cos + beta),
    b1: -2 * a * (a - 1 + (a + 1) * cos),
    b2: a * (a + 1 + (a - 1) * cos - beta),
    a0: a + 1 - (a - 1) * cos + beta,
    a1: 2 * (a - 1 - (a + 1) * cos),
    a2: a + 1 - (a - 1) * cos - beta,
  }
}

function biquadCoeffs(band: ParametricBand, sampleRate: number): Coeffs {
  const frequency = Math.min(Math.max(band.frequencyHz, 1), Math.max(1, sampleRate * 0.5 - 1))
  const w0 = (2 * Math.PI * frequency) / sampleRate
  const sin = Math.sin(w0)
  const cos = Math.cos(w0)
  const q = Math.min(18, Math.max(0.1, band.q))
  const alpha = sin / (2 * q)
  const a = 10 ** (band.gainDb / 40)
  let b0 = 1
  let b1 = 0
  let b2 = 0
  let a0 = 1
  let a1 = 0
  let a2 = 0
  if (band.kind === 'peaking') {
    b0 = 1 + alpha * a
    b1 = -2 * cos
    b2 = 1 - alpha * a
    a0 = 1 + alpha / a
    a1 = -2 * cos
    a2 = 1 - alpha / a
  } else if (band.kind === 'lowShelf' || band.kind === 'highShelf') {
    const beta = 2 * Math.sqrt(a) * alpha
    const shelf = shelves(band.kind, a, cos, beta)
    ;({ b0, b1, b2, a0, a1, a2 } = shelf)
  }
  if (!Number.isFinite(a0) || Math.abs(a0) < 1e-12) {
    return { b0: 1, b1: 0, b2: 0, a1: 0, a2: 0 }
  }
  return { b0: b0 / a0, b1: b1 / a0, b2: b2 / a0, a1: a1 / a0, a2: a2 / a0 }
}

/** 32-bit float WAV impulse response of the saved filters at `sampleRate`. */
export function impulseWavBytes(profile: Profile, sampleRate: number): Uint8Array {
  const bands = bandsOf(profile).filter((band) => band.enabled)
  const stereo = bands.some((band) => band.channel !== 'both')
  const plans: [ParametricBand[], ParametricBand[]] = [[], []]
  for (const band of bands) {
    if (band.channel === 'left') plans[0].push(band)
    else if (band.channel === 'right') plans[1].push(band)
    else {
      plans[0].push(band)
      plans[1].push(band)
    }
  }
  const count = stereo ? 2 : 1
  const length = Math.max(1024, Math.floor(sampleRate / 2))
  const gain = 10 ** (preampOf(profile) / 20)
  const dataSize = length * count * 4
  const buffer = new ArrayBuffer(44 + dataSize)
  const view = new DataView(buffer)
  const writeTag = (offset: number, text: string) => {
    for (let index = 0; index < 4; index += 1) {
      view.setUint8(offset + index, text.charCodeAt(index))
    }
  }
  writeTag(0, 'RIFF')
  view.setUint32(4, 36 + dataSize, true)
  writeTag(8, 'WAVE')
  writeTag(12, 'fmt ')
  view.setUint32(16, 16, true)
  view.setUint16(20, 3, true)
  view.setUint16(22, count, true)
  view.setUint32(24, sampleRate, true)
  view.setUint32(28, sampleRate * count * 4, true)
  view.setUint16(32, count * 4, true)
  view.setUint16(34, 32, true)
  writeTag(36, 'data')
  view.setUint32(40, dataSize, true)
  const outputs: Float32Array[] = []
  for (let channel = 0; channel < count; channel += 1) {
    const coeffs = plans[channel].map((band) => biquadCoeffs(band, sampleRate))
    const state = coeffs.map(() => ({ z1: 0, z2: 0 }))
    const output = new Float32Array(length)
    for (let frame = 0; frame < length; frame += 1) {
      let value = frame === 0 ? 1 : 0
      coeffs.forEach((coeff, index) => {
        const next = coeff.b0 * value + state[index].z1
        state[index].z1 = coeff.b1 * value - coeff.a1 * next + state[index].z2
        state[index].z2 = coeff.b2 * value - coeff.a2 * next
        value = next
      })
      output[frame] = value * gain
    }
    outputs.push(output)
  }
  let offset = 44
  for (let frame = 0; frame < length; frame += 1) {
    for (let channel = 0; channel < count; channel += 1) {
      view.setFloat32(offset, outputs[channel][frame], true)
      offset += 4
    }
  }
  return new Uint8Array(buffer)
}
