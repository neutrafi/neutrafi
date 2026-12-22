import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it } from 'vitest'
import { AppearanceProvider } from '@/components/AppearanceProvider'
import { CorrectionProvider } from '@/hooks/useCorrection'
import { OutputViewProvider, type OutputView } from '@/hooks/useOutputView'
import { defaultSettings } from '@/lib/eq'
import { resetMockBackend } from '@/lib/mock'
import { newSound } from '@/lib/outputView'
import { saveRoomProfile, type SavedRoomProfile } from '@/lib/survey'
import { DEFAULT_TARGET_VALUES } from '@/lib/target'
import { HomePage } from './HomePage'

const room: SavedRoomProfile = {
  version: 1,
  name: 'Room',
  points: 7,
  activePoints: 7,
  verifiedAt: Date.now(),
  rmsDb: 2,
  rt60S: null,
  latencyMs: null,
  safetyGainDb: null,
  stale: false,
}

function showing(id: string, correction: string | null): OutputView {
  const nothing = () => {}
  const shown = {
    id,
    name: id,
    kind: 'device' as const,
    connected: true,
    playing: true,
    sound: { ...newSound(), correction },
  }
  return {
    outputs: [shown],
    shown,
    playing: shown,
    live: true,
    viewed: null,
    error: null,
    view: nothing,
    listen: () => Promise.resolve(),
    adopt: nothing,
    refresh: nothing,
  }
}

function renderHome(view: OutputView) {
  render(
    <AppearanceProvider>
      <CorrectionProvider enabled onEnabledChange={() => {}}>
        <OutputViewProvider value={view}>
          <HomePage
            settings={defaultSettings()}
            correction={null}
            targetValues={DEFAULT_TARGET_VALUES}
            targetPoints={[]}
            targetPreset="preference"
            profileName="Room"
            profileMeta="Speaker & room"
            onTabChange={() => {}}
          />
        </OutputViewProvider>
      </CorrectionProvider>
    </AppearanceProvider>,
  )
}

describe('Home room strip with two measured outputs', () => {
  beforeEach(() => {
    resetMockBackend()
    window.localStorage.clear()
    saveRoomProfile({ ...room, profileId: 'room-desk', output: 'monitors' })
    // Measured last, and its check failed.
    saveRoomProfile({ ...room, profileId: 'room-tv', output: 'speakers', stale: true })
  })

  it('reports and checks the room of the output on screen', async () => {
    renderHome(showing('monitors', 'room-desk'))
    expect(screen.getByTestId('home-room-strip')).toHaveTextContent('Room verified just now')
    await userEvent.click(screen.getByRole('button', { name: 'Verify' }))
    expect(window.location.search).toBe('?profile=room-desk')
  })

  it('reports no room for an output that was never measured', () => {
    renderHome(showing('headphones', null))
    expect(screen.getByTestId('home-room-strip')).toHaveTextContent('No room measured yet')
  })
})
