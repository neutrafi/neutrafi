import { approximateResponse, defaultSettings, responseFrequencies } from './eq'
import type { HeadphoneCorrection, ResponsePoint } from '../types'

/** Log-frequency interpolation inside an imported response table. */
function interpolate(dbPoints: ResponsePoint[], hz: number): number {
  if (dbPoints.length === 0) return 0
  if (hz <= dbPoints[0].hz) return dbPoints[0].db
  if (hz >= dbPoints[dbPoints.length - 1].hz) return dbPoints[dbPoints.length - 1].db
  for (let index = 1; index < dbPoints.length; index += 1) {
    const previous = dbPoints[index - 1]
    const current = dbPoints[index]
    if (hz <= current.hz) {
      const span = Math.log(current.hz / previous.hz) || 1
      const t = Math.log(hz / previous.hz) / span
      return previous.db + (current.db - previous.db) * t
    }
  }
  return dbPoints[dbPoints.length - 1].db
}

/**
 * Preview curve for an imported headphone correction.
 *
 * Parametric imports use the same lightweight biquad approximation as the EQ
 * canvas; table imports are interpolated only inside their imported range, so
 * the preview never invents data outside the file.
 */
export function correctionPreviewPoints(
  correction: HeadphoneCorrection,
  count = 160,
): ResponsePoint[] {
  if (correction.kind === 'parametric') {
    const settings = defaultSettings()
    settings.preampDb = correction.preampDb
    settings.graphic.enabled = false
    settings.parametric = { enabled: true, bands: correction.bands }
    return responseFrequencies(count).map((hz) => ({
      hz,
      db: approximateResponse(settings, hz),
    }))
  }

  const first = correction.points[0]
  const last = correction.points[correction.points.length - 1]
  if (!first || !last) return []
  const inside = responseFrequencies(count).filter((hz) => hz >= first.hz && hz <= last.hz)
  const frequencies = inside.length >= 2 ? inside : correction.points.map((point) => point.hz)
  return frequencies.map((hz) => ({ hz, db: interpolate(correction.points, hz) }))
}

export function correctionFrequencyRange(correction: HeadphoneCorrection): string {
  if (correction.kind === 'parametric') {
    const frequencies = correction.bands.map((band) => band.frequencyHz)
    if (frequencies.length === 0) return 'No bands'
    return `${Math.min(...frequencies).toFixed(0)} Hz – ${Math.max(...frequencies).toFixed(0)} Hz`
  }
  const first = correction.points[0]
  const last = correction.points[correction.points.length - 1]
  if (!first || !last) return 'No points'
  return `${first.hz.toFixed(0)} Hz – ${last.hz.toFixed(0)} Hz`
}

export function correctionKindLabel(correction: HeadphoneCorrection): string {
  switch (correction.kind) {
    case 'parametric':
      return `${correction.bands.length} parametric ${correction.bands.length === 1 ? 'band' : 'bands'}`
    case 'graphic':
      return `${correction.points.length} GraphicEQ points`
    case 'response':
      return `${correction.points.length} response points`
  }
}
