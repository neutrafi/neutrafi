import { render as renderBare, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { ReactElement } from 'react'
import { CorrectionProvider } from '@/hooks/useCorrection'
import { OutputViewProvider, type OutputView } from '@/hooks/useOutputView'
import * as api from '@/lib/api'
import { previewSettings } from '@/lib/listen'
import { newSound, type OutputEntry } from '@/lib/outputView'
import type { SurveyRoomDesign } from '@/lib/survey/types'
import { createInitialState, type SurveyEngine, type SurveyState } from '@/lib/survey'
import type { CorrectionSettings, CorrectionSnapshot } from '@/types'
import { ListenStep } from './ListenStep'

vi.mock('@/lib/api', async (importOriginal) => ({
  ...(await importOriginal()),
  correctionSetPreview: vi.fn(),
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
  // Drawn without the 2 dB of level trim that the correction plays.
  corrected: [
    { hz: 100, db: 61 },
    { hz: 200, db: 58.5 },
  ],
  correction: [
    { hz: 100, db: -1 },
    { hz: 200, db: -1.5 },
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

const render = (ui: ReactElement, enabled = true) =>
  renderBare(ui, {
    wrapper: ({ children }) => (
      <CorrectionProvider enabled={enabled} onEnabledChange={onEnabledChange}>
        {children}
      </CorrectionProvider>
    ),
  })
const onEnabledChange = vi.fn()

const engine = {
  setBlindTest: vi.fn(),
  setRoomTarget: vi.fn(),
  designCorrection: vi.fn().mockResolvedValue(undefined),
}

function props(roomDesign: SurveyRoomDesign | null): { state: SurveyState; engine: SurveyEngine } {
  const state = {
    ...createInitialState(),
    design: { room: roomDesign, bands: 12, latencyMs: 2.1, safetyGainDb: -4.5 },
  } as unknown as SurveyState
  return { state, engine: engine as unknown as SurveyEngine }
}

beforeEach(() => {
  engine.setBlindTest.mockReset()
  engine.setRoomTarget.mockReset()
  engine.designCorrection.mockClear()
  vi.mocked(api.correctionSetPreview).mockResolvedValue(snapshot(keptSettings))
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
    expect(await screen.findByText('Levels matched (−1.2 dB)')).toBeInTheDocument()
    expect(api.correctionSetPreview).toHaveBeenCalledWith(previewSettings(room))
    expect(api.correctionCompareOffsetDb).toHaveBeenCalledWith([100, 200], [60, 58], [59, 56.5])
    expect(api.correctionSetCompareOffset).toHaveBeenCalledWith(-1.2)
    expect(vi.mocked(api.correctionSetPreview).mock.invocationCallOrder[0]).toBeLessThan(
      vi.mocked(api.correctionSetCompareOffset).mock.invocationCallOrder[0],
    )
  })

  it('bypasses the correction on Before and restores it on After', async () => {
    const user = userEvent.setup()
    render(<ListenStep {...props(room)} />)
    await user.click(await screen.findByRole('button', { name: 'Before' }))
    expect(api.correctionSetBypass).toHaveBeenLastCalledWith(true, true)
    expect(screen.getByRole('button', { name: 'Before' })).toHaveAttribute('aria-pressed', 'true')
    await user.click(screen.getByRole('button', { name: 'After' }))
    expect(api.correctionSetBypass).toHaveBeenLastCalledWith(false, true)
    expect(screen.getByRole('button', { name: 'After' })).toHaveAttribute('aria-pressed', 'true')
  })

  it('compares the chosen target with the other one by redesigning', async () => {
    const user = userEvent.setup()
    render(<ListenStep {...props(room)} />)
    const group = await screen.findByRole('group', { name: 'Compare targets' })
    expect(group).toHaveTextContent('Living-room warm')
    expect(screen.getByRole('button', { name: 'Living-room warm' })).toHaveAttribute(
      'aria-pressed',
      'true',
    )
    expect(
      screen.getByText(
        'Switching targets redesigns the filter from your measurement. It does not measure again.',
      ),
    ).toBeInTheDocument()
    // The browser catalog's other card is Studio flat.
    await user.click(screen.getByRole('button', { name: 'Studio flat' }))
    expect(engine.setRoomTarget).toHaveBeenCalledWith(
      expect.objectContaining({ preset: 'studioFlat' }),
    )
    expect(engine.designCorrection).toHaveBeenCalled()
  })

  it('ends the preview, the offset and the bypass on unmount', async () => {
    const { unmount } = render(<ListenStep {...props(room)} />)
    await screen.findByText('Levels matched (−1.2 dB)')
    unmount()
    await waitFor(() => {
      expect(api.correctionSetCompareOffset).toHaveBeenLastCalledWith(null)
      expect(api.correctionSetBypass).toHaveBeenLastCalledWith(false, true)
      expect(api.correctionSetPreview).toHaveBeenLastCalledWith(null)
    })
  })

  it('keeps playing the new design after a redesign', async () => {
    const { rerender } = render(<ListenStep {...props(room)} />)
    await screen.findByText('Levels matched (−1.2 dB)')
    const next = { ...room, preampDb: -4 } as SurveyRoomDesign
    vi.mocked(api.correctionCompareOffsetDb).mockResolvedValue(-2.5)
    rerender(<ListenStep {...props(next)} />)
    await screen.findByText('Levels matched (−2.5 dB)')
    expect(api.correctionSetPreview).toHaveBeenLastCalledWith(previewSettings(next))
  })

  it('says why both sides sound the same while Correction is off', async () => {
    const user = userEvent.setup()
    render(<ListenStep {...props(room)} />, false)
    expect(await screen.findByTestId('not-heard-notice')).toHaveTextContent(
      'Correction is off, so Before and After sound the same.',
    )
    await user.click(screen.getByRole('button', { name: 'Turn Correction on' }))
    expect(onEnabledChange).toHaveBeenCalledWith(true)
  })

  it('walks 5 blind rounds and reveals each pick', async () => {
    vi.spyOn(Math, 'random').mockReturnValue(0.9)
    const user = userEvent.setup()
    render(<ListenStep {...props(room)} />)
    await user.click(await screen.findByRole('button', { name: 'Start blind test' }))
    for (let index = 1; index <= 5; index += 1) {
      expect(await screen.findByText(`Round ${index} of 5`)).toBeInTheDocument()
      expect(engine.setBlindTest).toHaveBeenLastCalledWith({ round: index, rounds: 5, done: false })
      // Each round opens on X; both must be heard before picking.
      expect(screen.getByRole('button', { name: 'X' })).toHaveAttribute('aria-pressed', 'true')
      expect(screen.getByRole('button', { name: 'I prefer X' })).toBeDisabled()
      await user.click(screen.getByRole('button', { name: 'Y' }))
      expect(screen.getByRole('button', { name: 'Y' })).toHaveAttribute('aria-pressed', 'true')
      expect(screen.getByRole('button', { name: 'I prefer X' })).toBeEnabled()
      await user.click(screen.getByRole('button', { name: 'I prefer X' }))
    }
    expect(await screen.findByText('You preferred After in 5 of 5 rounds')).toBeInTheDocument()
    expect(screen.getByTestId('blind-rounds')).toHaveTextContent('Round 1You picked XX was After')
    expect(engine.setBlindTest).toHaveBeenLastCalledWith({ round: 5, rounds: 5, done: true })
    await user.click(screen.getByRole('button', { name: 'Back to compare' }))
    expect(screen.getByRole('button', { name: 'After' })).toHaveAttribute('aria-pressed', 'true')
    expect(engine.setBlindTest).toHaveBeenLastCalledWith(null)
  })

  it('stops a blind test part way and goes back to compare', async () => {
    const user = userEvent.setup()
    render(<ListenStep {...props(room)} />)
    await user.click(await screen.findByRole('button', { name: 'Start blind test' }))
    expect(screen.getByText('How it works')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Stop blind test' }))
    expect(screen.getByRole('button', { name: 'After' })).toHaveAttribute('aria-pressed', 'true')
    expect(api.correctionSetBypass).toHaveBeenLastCalledWith(false, true)
    expect(engine.setBlindTest).toHaveBeenLastCalledWith(null)
  })

  it('ends a blind test when another output plays, and offers the way back', async () => {
    const user = userEvent.setup()
    const listen = vi.fn(() => Promise.resolve())
    const { state, engine: surveyEngine } = props(room)
    state.draft.setup.outputUid = 'speakers'
    const playingOn = (id: string) => {
      const outputs = ['speakers', 'headphones'].map((entry): OutputEntry => ({
        id: entry,
        name: entry === 'speakers' ? 'Speakers' : 'Headphones',
        kind: 'device',
        connected: true,
        playing: entry === id,
        sound: newSound(),
      }))
      const playing = outputs.find((output) => output.playing) ?? null
      return { outputs, playing, shown: playing, live: true, listen } as unknown as OutputView
    }
    const page = (view: OutputView) => (
      <OutputViewProvider value={view}>
        <ListenStep state={state} engine={surveyEngine} />
      </OutputViewProvider>
    )
    const { rerender } = render(page(playingOn('speakers')))
    await user.click(await screen.findByRole('button', { name: 'Start blind test' }))
    expect(screen.getByText('Round 1 of 5')).toBeInTheDocument()
    vi.mocked(api.correctionSetPreview).mockClear()

    rerender(page(playingOn('headphones')))
    expect(
      screen.getByText('The blind test ended because another output plays now.'),
    ).toBeInTheDocument()
    expect(engine.setBlindTest).toHaveBeenLastCalledWith(null)
    expect(screen.getByRole('button', { name: 'Before' })).toBeDisabled()
    // The filter for the speakers is never tried on the headphones.
    expect(api.correctionSetPreview).not.toHaveBeenCalled()

    await user.click(screen.getByRole('button', { name: 'Listen on Speakers' }))
    expect(listen).toHaveBeenCalledWith('speakers')
    rerender(page(playingOn('speakers')))
    await waitFor(() =>
      expect(api.correctionSetPreview).toHaveBeenCalledWith(previewSettings(room)),
    )
  })

  it('describes the filter that Apply will save', async () => {
    render(<ListenStep {...props(room)} />)
    await screen.findByText('Levels matched (−1.2 dB)')
    expect(screen.getByText('Not saved yet')).toBeInTheDocument()
    expect(screen.getByText('12')).toBeInTheDocument()
    expect(screen.getByText('−4.5 dB')).toBeInTheDocument()
  })

  it('disables the controls until a room design exists', () => {
    render(<ListenStep {...props(null)} />)
    expect(
      screen.getByText('Design the correction in the strength step first.'),
    ).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Before' })).toBeDisabled()
    expect(screen.getByRole('button', { name: 'Start blind test' })).toBeDisabled()
    expect(api.correctionSetPreview).not.toHaveBeenCalled()
  })
})
