import { createMockSurveyEngine } from '@/lib/mock'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { useSyncExternalStore } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { TargetStep } from './TargetStep'
import { AppearanceProvider } from '@/components/AppearanceProvider'
import * as api from '@/lib/api'
import * as roomApi from '@/lib/roomApi'
import { createDraft, type SurveyDraft, type SurveyEngine } from '@/lib/survey'
import { newSound } from '@/lib/outputView'
import { outputSounds } from '@/lib/soundsApi'
import { buildRoomTarget, type SavedRoomTarget } from '@/lib/roomTargets'
import type { Profile } from '@/types'

vi.mock('@/lib/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/api')>()),
  profileGet: vi.fn(),
}))

vi.mock('@/lib/soundsApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/soundsApi')>()),
  outputSounds: vi.fn(),
}))

vi.mock('@/lib/roomApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/roomApi')>()),
  roomTargetCatalog: vi.fn(),
}))

function card(
  id: string,
  name: string,
  group: roomApi.RoomCurveInfo['group'],
  extra: Partial<roomApi.RoomCurveInfo> = {},
): roomApi.RoomCurveInfo {
  return {
    id,
    name,
    group,
    description: `${name} description`,
    evidence: '',
    bestFor: '',
    watchOut: '',
    pro: false,
    default: false,
    ...extra,
  }
}

const catalog = [
  card('livingRoomWarm', 'Living-room warm', 'research', { default: true }),
  card('naturalSlope', 'Natural slope', 'research'),
  card('studioFlat', 'Studio flat', 'standards'),
  card('cinemaLarge', 'Cinema, large room', 'standards', { pro: true }),
  card('night', 'Night', 'addOn'),
  card('dialogue', 'Dialogue', 'addOn'),
]

function Harness({ engine }: { engine: SurveyEngine }) {
  const state = useSyncExternalStore(engine.subscribe, engine.getState)
  return <TargetStep state={state} engine={engine} />
}

function renderStep(options: Parameters<typeof createMockSurveyEngine>[0] = {}) {
  const engine = createMockSurveyEngine({ persist: false, ...options })
  if (options.refine) engine.refineSurvey()
  render(
    <AppearanceProvider>
      <Harness engine={engine} />
    </AppearanceProvider>,
  )
  return engine
}

beforeEach(() => {
  vi.mocked(roomApi.roomTargetCatalog).mockResolvedValue(catalog)
  vi.mocked(outputSounds).mockResolvedValue({ playing: null, sounds: {} })
})

/** The speakers play room-speakers, the monitors room-monitors; the speakers play now. */
function twoRooms(targets: Record<string, SavedRoomTarget[]>) {
  vi.mocked(outputSounds).mockResolvedValue({
    playing: 'speakers',
    sounds: {
      speakers: { ...newSound(), correction: 'room-speakers' },
      monitors: { ...newSound(), correction: 'room-monitors' },
    },
  })
  vi.mocked(api.profileGet).mockImplementation(
    async (id) =>
      ({ id, correction: { mode: 'room', savedTargets: targets[id] } }) as unknown as Profile,
  )
}

function measuredOn(outputUid: string): SurveyDraft {
  const draft = createDraft()
  return { ...draft, setup: { ...draft.setup, outputUid } }
}

describe('TargetStep', () => {
  it('renders the cards from the catalog with Living-room warm chosen by default', async () => {
    renderStep()
    const warm = await screen.findByRole('button', { name: /Living-room warm/ })
    expect(warm).toHaveAttribute('aria-pressed', 'true')
    expect(within(warm).getByText('Default')).toBeInTheDocument()
    expect(screen.getByRole('group', { name: 'Research' })).toBeInTheDocument()
    expect(screen.getByRole('group', { name: 'Standards' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: /Natural slope/ })).toHaveAttribute(
      'aria-pressed',
      'false',
    )
    expect(screen.getByTestId('target-graph-title')).toHaveTextContent('Living-room warm')
    expect(screen.getByRole('button', { name: /Custom target/ })).toBeEnabled()
  })

  it('a saved custom target drives the design like a card', async () => {
    const engine = renderStep()
    await userEvent.click(await screen.findByRole('button', { name: /Custom target/ }))
    expect(await screen.findByText('Based on Living-room warm')).toBeInTheDocument()
    const points = await screen.findAllByTestId('custom-target-point')
    fireEvent.keyDown(points[2], { key: 'ArrowUp' })
    await userEvent.type(screen.getByRole('textbox', { name: 'Name' }), 'My room')
    await userEvent.click(screen.getByRole('button', { name: 'Save target' }))
    const target = engine.getState().draft.roomTarget
    expect(target.preset).toBe('livingRoomWarm')
    expect(target.custom?.points).toHaveLength(8)
    expect(await screen.findByTestId('target-graph-title')).toHaveTextContent('Custom')
    expect(screen.getByRole('button', { name: /Living-room warm/ })).toHaveAttribute(
      'aria-pressed',
      'false',
    )
  })

  it('shows Pro cards only with Pro curves on', async () => {
    renderStep()
    await screen.findByRole('button', { name: /Living-room warm/ })
    expect(screen.queryByRole('button', { name: /Cinema, large room/ })).toBeNull()
    await userEvent.click(screen.getByRole('switch', { name: 'Pro curves' }))
    expect(screen.getByRole('button', { name: /Cinema, large room/ })).toBeInTheDocument()
    expect(
      screen.getByText(
        'Pro curves add studio, cinema and QA overlay curves. Measuring works the same.',
      ),
    ).toBeInTheDocument()
  })

  it('choosing a card or an add-on updates the draft', async () => {
    const engine = renderStep()
    await userEvent.click(await screen.findByRole('button', { name: /Studio flat/ }))
    expect(engine.getState().draft.roomTarget.preset).toBe('studioFlat')
    expect(screen.getByRole('button', { name: /Studio flat/ })).toHaveAttribute(
      'aria-pressed',
      'true',
    )

    await userEvent.click(screen.getByRole('button', { name: 'Night' }))
    expect(engine.getState().draft.roomTarget.nightAmount).toBe(1)
    expect(screen.getByTestId('target-graph-title')).toHaveTextContent('Your target')
  })

  it('clamps fine-tune to the validated range', async () => {
    const engine = renderStep()
    await screen.findByRole('button', { name: /Living-room warm/ })
    const bass = screen.getByRole('slider', { name: 'Bass' })
    expect(bass).toHaveAttribute('aria-valuemax', '6')
    expect(bass).toHaveAttribute('aria-valuemin', '-6')
    fireEvent.keyDown(bass, { key: 'End' })
    expect(engine.getState().draft.roomTarget.fineTune.bassDb).toBe(6)
    fireEvent.keyDown(bass, { key: 'ArrowRight' })
    expect(engine.getState().draft.roomTarget.fineTune.bassDb).toBe(6)
    expect(screen.getByText('+6.0 dB')).toBeInTheDocument()
  })

  it('lists the saved targets of the room of the measured output and picks one', async () => {
    const saved = {
      name: 'Movie night',
      target: buildRoomTarget('naturalSlope', { bassDb: 3, trebleDb: 0 }),
    }
    const other = { ...saved, name: 'Other room' }
    twoRooms({ 'room-speakers': [other], 'room-monitors': [saved] })
    const engine = renderStep({ initialDraft: measuredOn('monitors') })
    await userEvent.click(await screen.findByRole('button', { name: 'Movie night' }))
    expect(engine.getState().draft.roomTarget).toEqual(saved.target)
    expect(screen.queryByRole('button', { name: 'Other room' })).not.toBeInTheDocument()
  })

  it('lists the saved targets of the room a refine adds to', async () => {
    const target = buildRoomTarget('naturalSlope')
    twoRooms({
      'room-speakers': [{ name: 'Other room', target }],
      'room-old': [{ name: 'Refined room', target }],
    })
    renderStep({ initialDraft: measuredOn('speakers'), refine: { profileId: 'room-old' } })
    expect(await screen.findByRole('button', { name: 'Refined room' })).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Other room' })).not.toBeInTheDocument()
  })
})

describe('TargetStep named targets during the survey', () => {
  it('saves the current target under a name in the draft and shows it', async () => {
    const engine = renderStep()
    await screen.findByRole('button', { name: /Living-room warm/ })
    await userEvent.click(screen.getByRole('button', { name: 'Night' }))
    await userEvent.click(screen.getByRole('button', { name: 'Save as…' }))
    await userEvent.type(screen.getByRole('textbox', { name: 'Target name' }), 'Movie night')
    await userEvent.click(screen.getByRole('button', { name: 'Save target' }))
    await waitFor(() =>
      expect(engine.getState().draft.savedTargets).toMatchObject([
        { name: 'Movie night', target: { nightAmount: 1 } },
      ]),
    )
    expect(await screen.findByRole('button', { name: 'Movie night' })).toBeInTheDocument()
  })

  it('refuses a new name when the refined room holds all the targets it can', async () => {
    const target = buildRoomTarget('naturalSlope')
    const full = Array.from({ length: 16 }, (_, index) => ({ name: `T${index}`, target }))
    twoRooms({ 'room-old': full })
    const engine = renderStep({ refine: { profileId: 'room-old' }, initialDraft: createDraft() })
    await screen.findByRole('button', { name: 'T15' })
    expect(screen.getByRole('button', { name: 'Save as…' })).toBeDisabled()
    await userEvent.click(screen.getByRole('button', { name: /Custom target/ }))
    const points = await screen.findAllByTestId('custom-target-point')
    fireEvent.keyDown(points[2], { key: 'ArrowUp' })
    await userEvent.type(screen.getByRole('textbox', { name: 'Name' }), 'One more')
    await userEvent.click(screen.getByRole('button', { name: 'Save target' }))
    expect(await screen.findByText('A room keeps at most 16 saved targets.')).toBeInTheDocument()
    expect(engine.getState().draft.savedTargets).toBeUndefined()
  })
})
