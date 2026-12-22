import { describe, expect, it } from 'vitest'
import {
  approximateResponse,
  defaultBand,
  defaultSettings,
  formatHz,
  responseCurves,
  responseFrequencies,
  suggestedPreamp,
} from './eq'
import { mockInvoke } from './mock'

describe('make_band mock', () => {
  it('builds a band from a filter name or a short APO name', async () => {
    expect(
      await mockInvoke('make_band', { typeName: 'lowShelf', frequencyHz: 80, gainDb: 3, q: 0.707 }),
    ).toEqual({
      enabled: true,
      kind: 'lowShelf',
      frequencyHz: 80,
      gainDb: 3,
      q: 0.707,
      channel: 'both',
    })
    expect(await mockInvoke('make_band', { typeName: 'HP' })).toEqual({
      enabled: true,
      kind: 'highPass',
      frequencyHz: 1000,
      gainDb: 0,
      q: 1,
      channel: 'both',
    })
  })

  it('names an unknown filter type as the desktop does', async () => {
    await expect(mockInvoke('make_band', { typeName: 'nope' })).rejects.toThrow(
      'unknown filter type nope',
    )
  })
})

describe('EQ helpers', () => {
  it('reports flat response and zero headroom for the default EQ', () => {
    const settings = defaultSettings()
    expect(approximateResponse(settings, 1000)).toBe(0)
    expect(suggestedPreamp(settings)).toBe(0)
  })

  it('draws a shelf as a shelf, not as a bump at its frequency', () => {
    const settings = defaultSettings()
    settings.parametric.bands.push({
      ...defaultBand(),
      kind: 'lowShelf',
      frequencyHz: 105,
      gainDb: 6,
      q: 0.7,
    })
    expect(approximateResponse(settings, 20)).toBeCloseTo(6, 0)
    expect(approximateResponse(settings, 105)).toBeCloseTo(3, 1)
    expect(approximateResponse(settings, 2000)).toBeCloseTo(0, 1)
  })

  it('draws the low cut of a high-pass filter', () => {
    const settings = defaultSettings()
    settings.parametric.bands.push({
      ...defaultBand(),
      kind: 'highPass',
      frequencyHz: 80,
      q: 0.707,
    })
    expect(approximateResponse(settings, 80)).toBeCloseTo(-3, 1)
    expect(approximateResponse(settings, 20)).toBeLessThan(-20)
  })

  it('suggests a preamp from the real peak, with bands that overlap added up', () => {
    const settings = defaultSettings()
    settings.preampDb = -3
    const boost = { ...defaultBand(), frequencyHz: 2000, gainDb: 6 }
    settings.parametric.bands = [boost]
    expect(suggestedPreamp(settings)).toBe(-6)
    settings.parametric.bands = [boost, boost]
    expect(suggestedPreamp(settings)).toBe(-12)
    // One side each: nobody hears both.
    settings.parametric.bands = [
      { ...boost, channel: 'left' },
      { ...boost, channel: 'right' },
    ]
    expect(suggestedPreamp(settings)).toBe(-6)
    settings.parametric.bands = [{ ...boost, gainDb: -6 }]
    expect(suggestedPreamp(settings)).toBe(0)
  })

  it('gives each side its own curve only when a filter makes them differ', () => {
    const settings = defaultSettings()
    settings.parametric.bands = [{ ...defaultBand(), gainDb: 6 }]
    expect(responseCurves(settings).responseRight).toBeNull()
    settings.parametric.bands = [{ ...defaultBand(), gainDb: 6, channel: 'left' }]
    const { response, responseRight } = responseCurves(settings)
    expect(Math.max(...response.map((point) => point.db))).toBeCloseTo(6, 1)
    expect(responseRight?.every((point) => point.db === 0)).toBe(true)
    settings.parametric.enabled = false
    expect(responseCurves(settings).responseRight).toBeNull()
  })

  it('produces a log-spaced response grid', () => {
    const frequencies = responseFrequencies(5)
    expect(frequencies).toHaveLength(5)
    expect(frequencies[0]).toBeCloseTo(20)
    expect(frequencies[4]).toBeCloseTo(20000)
    expect(frequencies[1]).toBeGreaterThan(frequencies[0])
  })

  it('formats ISO frequencies', () => {
    expect(formatHz(31)).toBe('31')
    expect(formatHz(1000)).toBe('1k')
    expect(formatHz(16000)).toBe('16k')
  })

  it('is bypassed exactly when disabled', () => {
    const settings = defaultSettings()
    settings.enabled = false
    settings.graphic.bandsDb[5] = 12
    expect(approximateResponse(settings, 1000)).toBe(0)
  })
})
