import { describe, expect, it } from 'vitest'
import { createInitialState, type CorrectionDesign, type SurveyState } from '@/lib/survey'
import { filterRows, rangeText } from './filterSummary'

describe('filterRows', () => {
  it('describes the designed filter in the Listen card order', () => {
    const base = createInitialState()
    const state: SurveyState = {
      ...base,
      design: {
        ...(base.design as unknown as CorrectionDesign),
        bands: 12,
        latencyMs: 2.06,
        safetyGainDb: -4.5,
      } as CorrectionDesign,
    }
    expect(filterRows(state)).toEqual([
      ['Target', 'Living-room warm'],
      ['Strength', 'Normal'],
      ['Range', '20 Hz–10 kHz'],
      ['Bands', '12'],
      ['Latency', '2.1 ms'],
      ['Safety gain', '−4.5 dB'],
    ])
  })

  it('shows dashes before the design and the bass range for a phone without a file', () => {
    const base = createInitialState()
    const state: SurveyState = {
      ...base,
      draft: { ...base.draft, setup: { ...base.draft.setup, micSource: 'phone' } },
    }
    const rows = Object.fromEntries(filterRows(state))
    expect(rows.Range).toBe('20 Hz–350 Hz')
    expect(rows.Bands).toBe('—')
    expect(rangeText({ minHz: 20, maxHz: 350 })).toBe('20 Hz–350 Hz')
  })
})
