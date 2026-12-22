import { defaultSettings } from '../eq'
import type {
  GlobalEq,
  HeadphoneCorrection,
  HeadphoneCorrectionKind,
  ParametricBand,
  ResponsePoint,
} from '../../types'
import { GRAPHIC_FREQUENCIES } from '../../types'
import { mockError } from './index'

export function parseMockApo(text: string): GlobalEq {
  if (!text.trim()) throw new Error('APO config is empty')
  const next = defaultSettings()
  let found = false
  let graphicSection = false
  for (const rawLine of text.split(/\r?\n/)) {
    if (rawLine.trim() === '# Graphic bands') graphicSection = true
    if (rawLine.trim() === '# Parametric bands') graphicSection = false
    const line = rawLine.replace(/#.*/, '').trim()
    if (!line) continue
    const preamp = /^preamp:\s*(-?\d+(?:\.\d+)?)/i.exec(line)
    if (preamp) {
      next.preampDb = Math.max(-24, Math.min(24, Number(preamp[1])))
      found = true
      continue
    }
    const graphic = /^graphiceq:\s*(.+)$/i.exec(line)
    if (graphic) {
      for (const point of graphic[1].split(';')) {
        const [hzRaw, gainRaw] = point.trim().split(/\s+/)
        const hz = Number(hzRaw)
        const gain = Number(gainRaw)
        if (!Number.isFinite(hz) || !Number.isFinite(gain)) continue
        let nearest = 0
        for (let index = 1; index < GRAPHIC_FREQUENCIES.length; index += 1) {
          if (
            Math.abs(Math.log2(hz / GRAPHIC_FREQUENCIES[index])) <
            Math.abs(Math.log2(hz / GRAPHIC_FREQUENCIES[nearest]))
          ) {
            nearest = index
          }
        }
        next.graphic.bandsDb[nearest] = Math.max(-12, Math.min(12, gain))
      }
      found = true
      continue
    }
    const filter = /^filter\s*(?:\d+)?:\s*(on|off)?\s*(\w+)?(.*)$/i.exec(line)
    if (filter) {
      const type = (filter[2] ?? 'PK').toUpperCase()
      const kind =
        type === 'PEQ' || type === 'PK'
          ? 'peaking'
          : type === 'LS' || type === 'LSC'
            ? 'lowShelf'
            : type === 'HS' || type === 'HSC'
              ? 'highShelf'
              : type === 'LP' || type === 'LPQ'
                ? 'lowPass'
                : type === 'HP' || type === 'HPQ'
                  ? 'highPass'
                  : type === 'NO'
                    ? 'notch'
                    : type === 'BP'
                      ? 'bandPass'
                      : type === 'AP'
                        ? 'allPass'
                        : null
      if (!kind) throw new Error(`unsupported filter type ${type}`)
      const rest = filter[3] ?? ''
      const freq = /Fc\s+(\d+(?:\.\d+)?)/i.exec(rest)
      const gain = /Gain\s+(-?\d+(?:\.\d+)?)/i.exec(rest)
      const q = /Q\s+(\d+(?:\.\d+)?)/i.exec(rest)
      const band: ParametricBand = {
        enabled: filter[1]?.toLowerCase() !== 'off',
        kind,
        frequencyHz: freq ? Number(freq[1]) : 1000,
        gainDb: gain ? Number(gain[1]) : 0,
        q: q ? Number(q[1]) : 0.707,
        channel: 'both',
      }
      const slot = (GRAPHIC_FREQUENCIES as readonly number[]).indexOf(band.frequencyHz)
      if (graphicSection && slot >= 0) next.graphic.bandsDb[slot] = band.gainDb
      else next.parametric.bands.push(band)
      found = true
    }
  }
  if (!found) throw new Error('No supported Equalizer APO commands found')
  return next
}

export function clone<T>(value: T): T {
  return structuredClone(value)
}

export function fakeSha256(text: string): string {
  let hash = 0x811c9dc5
  let output = ''
  for (let round = 0; round < 8; round += 1) {
    for (let index = 0; index < text.length; index += 1) {
      hash ^= text.charCodeAt(index) ^ (round * 0x9e3779b9)
      hash = Math.imul(hash, 0x01000193) >>> 0
    }
    output += hash.toString(16).padStart(8, '0')
  }
  return output.slice(0, 64)
}

export function parseHeadphoneCorrection(text: string, name: string): HeadphoneCorrection {
  if (!name.trim()) mockError('headphone.import', 'model name must not be empty')

  const bands: ParametricBand[] = []
  const points: ResponsePoint[] = []
  let preampDb = 0
  let hasFilter = false
  let hasGraphic = false
  let hasCsv = false

  const lines = text.split(/\r?\n/)
  lines.forEach((raw, index) => {
    const lineNumber = index + 1
    const line = raw.replace(/#.*/, '').trim()
    if (!line) return

    const preamp = /^preamp\s*:\s*(-?\d+(?:\.\d+)?)/i.exec(line)
    if (preamp) {
      preampDb = Math.max(-24, Math.min(0, Number(preamp[1])))
      return
    }

    const graphic = /^graphiceq\s*:\s*(.+)$/i.exec(line)
    if (graphic) {
      hasGraphic = true
      for (const rawPoint of graphic[1].split(';')) {
        const [hzRaw, gainRaw] = rawPoint.trim().split(/\s+/)
        const hz = Number(hzRaw)
        const gain = Number(gainRaw)
        if (!Number.isFinite(hz) || !Number.isFinite(gain) || hz <= 0) {
          mockError('headphone.import.line', 'invalid GraphicEQ point', lineNumber)
        }
        if (points.length > 0 && hz <= points[points.length - 1].hz) {
          mockError('headphone.import.line', 'frequencies must be strictly increasing', lineNumber)
        }
        if (gain < -20 || gain > 20) {
          mockError(
            'headphone.import.line',
            `gain ${gain} dB is outside the headphone correction range -20..+20 dB`,
            lineNumber,
          )
        }
        points.push({ hz, db: gain })
      }
      return
    }

    if (/^filter\b/i.test(line)) {
      const match = /^filter\s*\d*\s*:\s*(on|off)?\s*([a-z]+)?(.*)$/i.exec(line)
      if (!match) mockError('headphone.import.line', 'malformed Filter line', lineNumber)
      hasFilter = true
      const type = (match[2] ?? '').toUpperCase()
      const kind =
        type === 'PK' || type === 'PEQ'
          ? 'peaking'
          : type === 'LS' || type === 'LSC'
            ? 'lowShelf'
            : type === 'HS' || type === 'HSC'
              ? 'highShelf'
              : type === 'LP'
                ? 'lowPass'
                : type === 'HP'
                  ? 'highPass'
                  : type === 'NO'
                    ? 'notch'
                    : type === 'BP'
                      ? 'bandPass'
                      : type === 'AP'
                        ? 'allPass'
                        : null
      if (!kind) {
        mockError(
          'headphone.import.line',
          `unsupported filter type ${type || '(missing)'}`,
          lineNumber,
        )
      }
      const rest = match[3] ?? ''
      const frequency = /fc\s+(-?\d+(?:\.\d+)?)/i.exec(rest)
      if (!frequency || Number(frequency[1]) <= 0) {
        mockError('headphone.import.line', 'missing or invalid Fc frequency', lineNumber)
      }
      const gain = /gain\s+(-?\d+(?:\.\d+)?)/i.exec(rest)
      const q = /q\s+(-?\d+(?:\.\d+)?)/i.exec(rest)
      const gainDb = gain ? Number(gain[1]) : 0
      if (gainDb < -20 || gainDb > 20) {
        mockError(
          'headphone.import.line',
          `gain ${gainDb} dB is outside the headphone correction range -20..+20 dB`,
          lineNumber,
        )
      }
      bands.push({
        enabled: match[1]?.toLowerCase() !== 'off',
        kind,
        frequencyHz: Number(frequency[1]),
        gainDb,
        q: q ? Number(q[1]) : 0.707,
        channel: 'both',
      })
      return
    }

    const csv = line.split(/[,\s]+/).filter(Boolean)
    if (csv.length >= 2 && Number.isFinite(Number(csv[0])) && Number.isFinite(Number(csv[1]))) {
      hasCsv = true
      const hz = Number(csv[0])
      const db = Number(csv[1])
      if (points.length > 0 && hz <= points[points.length - 1].hz) {
        mockError('headphone.import.line', 'frequencies must be strictly increasing', lineNumber)
      }
      if (db < -20 || db > 20) {
        mockError(
          'headphone.import.line',
          `gain ${db} dB is outside the headphone correction range -20..+20 dB`,
          lineNumber,
        )
      }
      points.push({ hz, db })
      return
    }

    mockError('headphone.import.line', 'unsupported command', lineNumber)
  })

  if (hasGraphic && hasFilter) {
    mockError('headphone.import', 'file mixes GraphicEQ and parametric Filter commands')
  }
  if (!hasFilter && !hasGraphic && !hasCsv) {
    mockError(
      'headphone.import',
      'unrecognized file: expected AutoEQ ParametricEQ, GraphicEQ, or two-column CSV/text',
    )
  }
  if (hasFilter) {
    if (bands.length === 0) mockError('headphone.import', 'no parametric bands found')
    return {
      modelName: name.trim(),
      source: 'imported file',
      fileSha256: fakeSha256(text),
      kind: 'parametric',
      bands,
      points: [],
      preampDb,
    }
  }
  if (points.length < 2) mockError('headphone.import', 'response table needs at least 2 points')
  return {
    modelName: name.trim(),
    source: 'imported file',
    fileSha256: fakeSha256(text),
    kind: (hasGraphic ? 'graphic' : 'response') as HeadphoneCorrectionKind,
    bands: [],
    points,
    preampDb,
  }
}
