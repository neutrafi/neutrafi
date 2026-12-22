import { bandResponseDb } from './biquad'
import {
  GRAPHIC_FREQUENCIES,
  type GlobalEq,
  type ParametricBand,
  type ResponsePoint,
  type UiState,
} from '../types'

export function defaultSettings(): GlobalEq {
  return {
    enabled: true,
    preampDb: 0,
    graphic: { enabled: true, bandsDb: new Array(10).fill(0) },
    parametric: { enabled: true, bands: [] },
  }
}

export function defaultUiState(): UiState {
  return {
    output: '',
    settings: defaultSettings(),
    entryId: null,
    suggestedPreampDb: 0,
    sampleRate: 48000,
    response: [],
    stageCount: 0,
    bandCount: 0,
    graphicBandCount: 10,
  }
}

function clamp(value: number, low: number, high: number): number {
  return Math.min(high, Math.max(low, value))
}

export function suggestedPreamp(settings: GlobalEq): number {
  let maxBoost = 0
  if (settings.graphic.enabled) {
    for (const gain of settings.graphic.bandsDb) {
      maxBoost = Math.max(maxBoost, Number.isFinite(gain) ? gain : 0)
    }
  }
  if (settings.parametric.enabled) {
    for (const band of settings.parametric.bands) {
      if (!band.enabled || !usesGain(band.kind)) continue
      maxBoost = Math.max(maxBoost, Number.isFinite(band.gainDb) ? band.gainDb : 0)
    }
  }
  return maxBoost <= 0 ? 0 : clamp(-maxBoost, -24, 0)
}

export function usesGain(kind: ParametricBand['kind']): boolean {
  return kind === 'peaking' || kind === 'lowShelf' || kind === 'highShelf'
}

/**
 * Response of an EQ at 48 kHz, preamp included: a stand-in between debounced
 * IPC calls, and for curves the Rust backend is not asked about.
 */
export function approximateResponse(settings: GlobalEq, hz: number): number {
  if (!settings.enabled) return 0
  let db = Number.isFinite(settings.preampDb) ? settings.preampDb : 0
  const { graphic, parametric } = settings
  if (graphic.enabled) {
    graphic.bandsDb.forEach((gainDb, index) => {
      if (!Number.isFinite(gainDb) || !gainDb) return
      const frequencyHz = GRAPHIC_FREQUENCIES[index]
      // `defaultBand` is a graphic band: peaking, Q 1.
      db += bandResponseDb({ ...defaultBand(), frequencyHz, gainDb }, hz)
    })
  }
  if (parametric.enabled) {
    for (const band of parametric.bands) {
      if (!band.enabled || (usesGain(band.kind) && !band.gainDb)) continue
      db += bandResponseDb(band, hz)
    }
  }
  return db
}

export function responseFrequencies(points = 192, min = 20, max = 20000): number[] {
  const result: number[] = []
  for (let index = 0; index < points; index += 1) {
    const t = index / (points - 1)
    result.push(min * Math.pow(max / min, t))
  }
  return result
}

export function responsePoints(settings: GlobalEq, points = 192): ResponsePoint[] {
  return responseFrequencies(points).map((hz) => ({ hz, db: approximateResponse(settings, hz) }))
}

export function sameEq(left: GlobalEq, right: GlobalEq): boolean {
  return JSON.stringify(left) === JSON.stringify(right)
}

export function formatDb(value: number, digits = 1): string {
  const rounded = Math.round(value * 10 ** digits) / 10 ** digits
  return rounded.toFixed(digits)
}

export function formatHz(hz: number): string {
  return hz >= 1000 ? `${hz / 1000}k` : String(hz)
}

export function defaultBand(): ParametricBand {
  return {
    enabled: true,
    kind: 'peaking',
    frequencyHz: 1000,
    gainDb: 0,
    q: 1,
    channel: 'both',
  }
}
