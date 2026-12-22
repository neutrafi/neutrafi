import type { FilterKind, ParametricBand, Profile } from '../types'
import { biquadCoeffs } from './biquad'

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
