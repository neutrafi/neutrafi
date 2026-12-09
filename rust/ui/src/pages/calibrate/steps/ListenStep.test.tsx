import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import * as api from '@/lib/api'
import { previewSettings } from '@/lib/listen'
import type { SurveyRoomDesign } from '@/lib/survey/types'
import type { SurveyEngine, SurveyState } from '@/lib/survey'
import type { CorrectionSettings, CorrectionSnapshot } from '@/types'
import { ListenStep } from './ListenStep'

vi.mock('@/lib/api', async (importOriginal) => ({
  ...(await importOriginal()),
  getCorrection: vi.fn(),
  setCorrection: vi.fn(),
  correctionSetBypass: vi.fn(),
  correctionSetCompareOffset: vi.fn(),
  correctionCompareOffsetDb: vi.fn(),
}))

const room = {
  preampDb: -2,
  bands: [{ hz: 120, gainDb: 2.5, q: 1.1 }],
  measured: [
    { hz: 100, db: 60 },
    { hz: 200, db: 58 },
  ],
  corrected: [
    { hz: 100, db: 59 },
    { hz: 200, db: 56.5 },
  ],
} as unknown as SurveyRoomDesign

const keptSettings: CorrectionSettings = {
  enabled: true,
  source: 'headphone',
  bands: [],
  preampDb: 0,
}

function snapshot(settings: CorrectionSettings): CorrectionSnapshot {
  return { settings } as CorrectionSnapshot
}

const engine = {} as SurveyEngine

function props(roomDesign: SurveyRoomDesign | null): { state: SurveyState; engine: SurveyEngine } {
  return { state: { design: { room: roomDesign } } as unknown as SurveyState, engine }
}

beforeEach(() => {
  vi.mocked(api.getCorrection).mockResolvedValue(snapshot(keptSettings))
  vi.mocked(api.setCorrection).mockResolvedValue(snapshot(keptSettings))
  vi.mocked(api.correctionSetBypass).mockResolvedValue(snapshot(keptSettings))
  vi.mocked(api.correctionSetCompareOffset).mockResolvedValue(snapshot(keptSettings))
  vi.mocked(api.correctionCompareOffsetDb).mockResolvedValue(-1.2)
})

afterEach(() => {
  vi.restoreAllMocks()
})

describe('ListenStep', () => {
  it('applies the preview settings and then the matched offset on mount', async () => {
    render(<ListenStep {...props(room)} />)
    expect(await screen.findByText('Levels matched (-1.2 dB)')).toBeInTheDocument()
    expect(api.setCorrection).toHaveBeenCalledWith(previewSettings(room))
    expect(api.correctionCompareOffsetDb).toHaveBeenCalledWith([100, 200], [60, 58], [59, 56.5])
    expect(api.correctionSetCompareOffset).toHaveBeenCalledWith(-1.2)
    expect(vi.mocked(api.setCorrection).mock.invocationCallOrder[0]).toBeLessThan(
      vi.mocked(api.correctionSetCompareOffset).mock.invocationCallOrder[0],
    )
  })

  it('bypasses the correction on Before and restores it on After', async () => {
    const user = userEvent.setup()
    render(<ListenStep {...props(room)} />)
    await user.click(await screen.findByRole('button', { name: 'Before' }))
    expect(api.correctionSetBypass).toHaveBeenLastCalledWith(true)
    expect(screen.getByRole('button', { name: 'Before' })).toHaveAttribute('aria-pressed', 'true')
    await user.click(screen.getByRole('button', { name: 'After' }))
    expect(api.correctionSetBypass).toHaveBeenLastCalledWith(false)
    expect(screen.getByRole('button', { name: 'After' })).toHaveAttribute('aria-pressed', 'true')
  })

  it('clears the offset and restores the kept settings on unmount', async () => {
    const { unmount } = render(<ListenStep {...props(room)} />)
    await screen.findByText('Levels matched (-1.2 dB)')
    unmount()
    await waitFor(() => {
      expect(api.correctionSetCompareOffset).toHaveBeenLastCalledWith(null)
      expect(api.correctionSetBypass).toHaveBeenLastCalledWith(false)
      expect(api.setCorrection).toHaveBeenLastCalledWith(keptSettings)
    })
  })

  it('walks 5 blind trials and reveals the verdict', async () => {
    vi.spyOn(Math, 'random').mockReturnValue(0.9)
    const user = userEvent.setup()
    render(<ListenStep {...props(room)} />)
    await user.click(await screen.findByRole('button', { name: 'Try a blind test' }))
    for (let index = 1; index <= 5; index += 1) {
      expect(await screen.findByText(`Trial ${index} of 5`)).toBeInTheDocument()
      expect(screen.getByRole('button', { name: 'I prefer X' })).toBeDisabled()
      await user.click(screen.getByRole('button', { name: 'Play X' }))
      expect(screen.getByRole('button', { name: 'Play X' })).toHaveAttribute('aria-pressed', 'true')
      await user.click(screen.getByRole('button', { name: 'Play Y' }))
      expect(screen.getByRole('button', { name: 'Play Y' })).toHaveAttribute('aria-pressed', 'true')
      expect(screen.getByRole('button', { name: 'I prefer X' })).toBeEnabled()
      await user.click(screen.getByRole('button', { name: 'I prefer X' }))
    }
    expect(
      await screen.findByText(
        'You preferred the corrected sound in 5 of 5 trials. The correction is doing its job.',
      ),
    ).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Done' }))
    expect(screen.getByRole('button', { name: 'After' })).toHaveAttribute('aria-pressed', 'true')
  })

  it('disables the controls until a room design exists', () => {
    render(<ListenStep {...props(null)} />)
    expect(
      screen.getByText('Design the correction in the strength step first.'),
    ).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Before' })).toBeDisabled()
    expect(screen.getByRole('button', { name: 'Try a blind test' })).toBeDisabled()
    expect(api.setCorrection).not.toHaveBeenCalled()
  })
})
