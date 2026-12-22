import { bandResponseDb } from './biquad'
import {
  GRAPHIC_FREQUENCIES,
  type Channel,
  type GlobalEq,
  type ParametricBand,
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
    responseRight: null,
    stageCount: 0,
    bandCount: 0,
    graphicBandCount: 10,
  }
}

function clamp(value: number, low: number, high: number): number {
  return Math.min(high, Math.max(low, value))
}

export function usesGain(kind: ParametricBand['kind']): boolean {
  return kind === 'peaking' || kind === 'lowShelf' || kind === 'highShelf'
}

/**
 * Response of an EQ at 48 kHz on one side, preamp included: a stand-in between
 * debounced IPC calls, and for curves the Rust backend is not asked about.
 */
export function approximateResponse(
  settings: GlobalEq,
  hz: number,
  side: Exclude<Channel, 'both'> = 'left',
): number {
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
      if (band.channel !== 'both' && band.channel !== side) continue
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

/** Whether a filter for one side makes left and right differ. */
function sidesDiffer({ enabled, parametric }: GlobalEq): boolean {
  return (
    enabled &&
    parametric.enabled &&
    parametric.bands.some(
      (band) =>
        band.enabled && band.channel !== 'both' && (!usesGain(band.kind) || band.gainDb !== 0),
    )
  )
}

/** The curves of an EQ, as the backend sends them: one, or one for each side. */
export function responseCurves(settings: GlobalEq): Pick<UiState, 'response' | 'responseRight'> {
  const side = (channel: 'left' | 'right') =>
    responseFrequencies().map((hz) => ({ hz, db: approximateResponse(settings, hz, channel) }))
  return { response: side('left'), responseRight: sidesDiffer(settings) ? side('right') : null }
}

/**
 * The preamp (0 or less, in 0.1 dB steps) that keeps an EQ on its own from going
 * over full scale: its real peak on either side, whatever preamp it has now. For
 * an EQ that belongs to no output yet; an output gets the number for everything
 * it plays from the backend.
 */
export function suggestedPreamp(settings: GlobalEq): number {
  const eq = { ...settings, preampDb: 0 }
  const peaks = [
    ...responseFrequencies(480),
    ...GRAPHIC_FREQUENCIES,
    ...eq.parametric.bands.map((band) => band.frequencyHz),
  ].flatMap((hz) => [approximateResponse(eq, hz, 'left'), approximateResponse(eq, hz, 'right')])
  // As the backend: a hundredth of a decibel over is not a step more.
  const preampDb = Math.floor((0.01 - Math.max(0, ...peaks)) * 10) / 10
  return clamp(preampDb, -24, 0)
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
