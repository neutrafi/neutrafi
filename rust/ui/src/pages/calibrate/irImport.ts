/**
 * Minimal IR / REW text reader for the import screen.
 *
 * WAV files are inspected from their RIFF header: channels, sample rate,
 * duration and peak. More than two channels, zero-length and NaN files are rejected.
 * REW text exports reuse the microphone parser's two-column validation.
 */
import { parseMicCalibration } from '@/lib/micFile'

export interface IrSummary {
  format: 'wav' | 'rew-text'
  fileName: string
  channels: number
  sampleRate: number
  durationS: number
  peakDbfs: number | null
  points: number | null
  rangeLabel: string | null
  bitDepth: number | null
}

export type IrParseResult = { ok: true; summary: IrSummary } | { ok: false; errors: string[] }

function ascii(view: DataView, offset: number, length: number): string {
  let value = ''
  for (let index = 0; index < length; index += 1) {
    value += String.fromCharCode(view.getUint8(offset + index))
  }
  return value
}

function dbFromPeak(peak: number): number | null {
  if (!Number.isFinite(peak) || peak <= 0) return null
  return 20 * Math.log10(peak)
}

function readPeak(
  view: DataView,
  offset: number,
  size: number,
  channels: number,
  bits: number,
  format: number,
): { db: number | null; nonFinite: boolean } {
  if (channels <= 0) return { db: null, nonFinite: false }
  let peak = 0
  const frameBytes = Math.max(1, Math.floor((bits * channels) / 8))
  const frames = Math.min(Math.floor(size / frameBytes), 250_000)
  for (let frame = 0; frame < frames; frame += 1) {
    for (let channel = 0; channel < channels; channel += 1) {
      const at = offset + frame * frameBytes + channel * (bits / 8)
      if (at + bits / 8 > offset + size) return { db: dbFromPeak(peak), nonFinite: false }
      let value: number
      if (format === 3 && bits === 32) {
        value = view.getFloat32(at, true)
      } else if (format === 1 && bits === 16) {
        value = view.getInt16(at, true) / 32768
      } else if (format === 1 && bits === 8) {
        value = (view.getUint8(at) - 128) / 128
      } else if (format === 1 && bits === 24) {
        const low = view.getUint8(at)
        const mid = view.getUint8(at + 1)
        const high = view.getInt8(at + 2)
        value = ((high << 16) | (mid << 8) | low) / 8388608
      } else if (format === 1 && bits === 32) {
        value = view.getInt32(at, true) / 2147483648
      } else {
        return { db: null, nonFinite: false }
      }
      if (!Number.isFinite(value)) return { db: null, nonFinite: true }
      peak = Math.max(peak, Math.abs(value))
    }
  }
  return { db: dbFromPeak(peak), nonFinite: false }
}

export async function parseIrFile(file: File): Promise<IrParseResult> {
  if (/\.wav$/i.test(file.name) || file.type === 'audio/wav' || file.type === 'audio/x-wav') {
    try {
      const buffer = await file.arrayBuffer()
      const view = new DataView(buffer)
      if (view.byteLength < 44 || ascii(view, 0, 4) !== 'RIFF' || ascii(view, 8, 4) !== 'WAVE') {
        return { ok: false, errors: ['That file is not a RIFF/WAVE file.'] }
      }
      let cursor = 12
      let channels = 0
      let sampleRate = 0
      let bits = 0
      let audioFormat = 0
      let byteRate = 0
      let dataOffset = 0
      let dataSize = 0
      while (cursor + 8 <= view.byteLength) {
        const id = ascii(view, cursor, 4)
        const size = view.getUint32(cursor + 4, true)
        const body = cursor + 8
        if (id === 'fmt ' && size >= 16 && body + 16 <= view.byteLength) {
          audioFormat = view.getUint16(body, true)
          channels = view.getUint16(body + 2, true)
          sampleRate = view.getUint32(body + 4, true)
          byteRate = view.getUint32(body + 8, true)
          bits = view.getUint16(body + 14, true)
          // Files above 16 bits often name their format in the extension.
          if (audioFormat === 0xfffe && size >= 26 && body + 26 <= view.byteLength) {
            audioFormat = view.getUint16(body + 24, true)
          }
        } else if (id === 'data') {
          dataOffset = body
          dataSize = Math.min(size, view.byteLength - body)
        }
        cursor = body + size + (size % 2)
      }
      if (!channels || !sampleRate) {
        return { ok: false, errors: ['The WAV header has no format or sample-rate chunk.'] }
      }
      if (channels > 2) {
        return {
          ok: false,
          errors: [`${channels}-channel WAV is not supported. Choose a mono or stereo file.`],
        }
      }
      if (dataSize <= 0) return { ok: false, errors: ['The WAV file has no audio data.'] }
      if (![1, 3].includes(audioFormat)) {
        return { ok: false, errors: ['That WAV encoding is not supported. Use PCM or float.'] }
      }
      const durationS = byteRate > 0 ? dataSize / byteRate : 0
      const peak = readPeak(view, dataOffset, dataSize, channels, bits, audioFormat)
      if (peak.nonFinite) {
        return { ok: false, errors: ['The WAV file contains a non-finite sample.'] }
      }
      return {
        ok: true,
        summary: {
          format: 'wav',
          fileName: file.name,
          channels,
          sampleRate,
          durationS,
          peakDbfs: peak.db,
          points: null,
          rangeLabel: null,
          bitDepth: bits,
        },
      }
    } catch {
      return { ok: false, errors: ['That WAV file could not be read.'] }
    }
  }

  try {
    const text = await file.text()
    const parsed = parseMicCalibration(text, file.name)
    if (!parsed.ok) {
      return {
        ok: false,
        errors: parsed.errors.map((error) => `Line ${error.line}: ${error.message}`),
      }
    }
    return {
      ok: true,
      summary: {
        format: 'rew-text',
        fileName: file.name,
        channels: 1,
        sampleRate: 48000,
        durationS: 0,
        peakDbfs: null,
        points: parsed.calibration.pointCount,
        rangeLabel: parsed.calibration.rangeLabel,
        bitDepth: null,
      },
    }
  } catch {
    return { ok: false, errors: ['That file could not be read as WAV or REW text.'] }
  }
}
