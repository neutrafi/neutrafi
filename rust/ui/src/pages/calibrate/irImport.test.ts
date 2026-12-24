import { describe, expect, it } from 'vitest'
import { parseIrFile } from '@/pages/calibrate/irImport'

function wavFile(options: {
  channels: number
  sampleRate: number
  samples: number[]
  bits?: number
  format?: number
}): File {
  const bits = options.bits ?? 16
  const format = options.format ?? 1
  const blockAlign = (bits / 8) * options.channels
  const dataSize = options.samples.length * (bits / 8)
  const buffer = new ArrayBuffer(44 + dataSize)
  const view = new DataView(buffer)
  const write = (offset: number, text: string) => {
    for (let index = 0; index < text.length; index += 1) {
      view.setUint8(offset + index, text.charCodeAt(index))
    }
  }
  write(0, 'RIFF')
  view.setUint32(4, 36 + dataSize, true)
  write(8, 'WAVE')
  write(12, 'fmt ')
  view.setUint32(16, 16, true)
  view.setUint16(20, format, true)
  view.setUint16(22, options.channels, true)
  view.setUint32(24, options.sampleRate, true)
  view.setUint32(28, options.sampleRate * blockAlign, true)
  view.setUint16(32, blockAlign, true)
  view.setUint16(34, bits, true)
  write(36, 'data')
  view.setUint32(40, dataSize, true)
  options.samples.forEach((sample, index) => {
    if (format === 3 && bits === 32) view.setFloat32(44 + index * 4, sample, true)
    else view.setInt16(44 + index * 2, sample, true)
  })
  return new File([buffer], 'studio.ir.wav', { type: 'audio/wav' })
}

describe('parseIrFile', () => {
  it('reads a mono 16-bit WAV header and peak', async () => {
    const result = await parseIrFile(
      wavFile({ channels: 1, sampleRate: 48000, samples: [0, 16384, -16384] }),
    )
    expect(result.ok).toBe(true)
    if (!result.ok) return
    expect(result.summary.format).toBe('wav')
    expect(result.summary.channels).toBe(1)
    expect(result.summary.sampleRate).toBe(48000)
    expect(result.summary.bitDepth).toBe(16)
    expect(result.summary.peakDbfs).toBeCloseTo(-6.02, 1)
  })

  it('reads float32 stereo without treating it as NaN', async () => {
    const result = await parseIrFile(
      wavFile({
        channels: 2,
        sampleRate: 96000,
        samples: [0.1, -0.2, 0.5, 0.25],
        bits: 32,
        format: 3,
      }),
    )
    expect(result.ok).toBe(true)
    if (!result.ok) return
    expect(result.summary.channels).toBe(2)
    expect(result.summary.sampleRate).toBe(96000)
    expect(result.summary.peakDbfs).toBeCloseTo(-6.02, 1)
  })

  it('reads a 32-bit float WAV that names its format in the extension', async () => {
    // The app exports its own impulse WAV this way.
    const plain = await wavFile({
      channels: 1,
      sampleRate: 48000,
      samples: [0.5, -0.25],
      bits: 32,
      format: 3,
    }).arrayBuffer()
    const extended = new Uint8Array(plain.byteLength + 24)
    extended.set(new Uint8Array(plain, 0, 36))
    extended.set(new Uint8Array(plain, 36), 60)
    const view = new DataView(extended.buffer)
    view.setUint32(4, extended.byteLength - 8, true)
    view.setUint32(16, 40, true)
    view.setUint16(20, 0xfffe, true)
    view.setUint16(36, 22, true)
    view.setUint16(44, 3, true)
    const result = await parseIrFile(new File([extended], 'impulse.wav', { type: 'audio/wav' }))
    expect(result).toMatchObject({ ok: true, summary: { format: 'wav', bitDepth: 32 } })
    expect(result.ok && result.summary.peakDbfs).toBeCloseTo(-6.02, 1)
  })

  it('rejects more than two channels', async () => {
    const result = await parseIrFile(
      wavFile({ channels: 4, sampleRate: 48000, samples: [0, 0, 0, 0] }),
    )
    expect(result.ok).toBe(false)
    if (result.ok) return
    expect(result.errors[0]).toContain('4-channel')
  })

  it('rejects a NaN float sample with the exact reason', async () => {
    const file = wavFile({
      channels: 1,
      sampleRate: 48000,
      samples: [0, Number.NaN, 0],
      bits: 32,
      format: 3,
    })
    const result = await parseIrFile(file)
    expect(result.ok).toBe(false)
    if (result.ok) return
    expect(result.errors[0]).toBe('The WAV file contains a non-finite sample.')
  })

  it('reports an empty WAV file', async () => {
    const result = await parseIrFile(wavFile({ channels: 1, sampleRate: 48000, samples: [] }))
    expect(result.ok).toBe(false)
    if (result.ok) return
    expect(result.errors[0]).toBe('The WAV file has no audio data.')
  })

  it('reports a text file that is not readable as WAV', async () => {
    const file = new File(['hello'], 'broken.txt', { type: 'text/plain' })
    const result = await parseIrFile(file)
    expect(result.ok).toBe(false)
  })

  it('reads a REW text export through the two-column parser', async () => {
    const file = new File(['20 -0.2\n100 0\n20000 -1.1'], 'room.txt', { type: 'text/plain' })
    const result = await parseIrFile(file)
    expect(result.ok).toBe(true)
    if (!result.ok) return
    expect(result.summary.format).toBe('rew-text')
    expect(result.summary.points).toBe(3)
    expect(result.summary.rangeLabel).toBe('20 Hz – 20 kHz')
  })

  it('reports a line-numbered error for malformed REW text', async () => {
    const file = new File(['20 -0.2\n100 0\n100 1'], 'room.txt', { type: 'text/plain' })
    const result = await parseIrFile(file)
    expect(result.ok).toBe(false)
    if (result.ok) return
    expect(result.errors[0]).toContain('Line 3')
  })
})
