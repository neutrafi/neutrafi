import { render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { AppLevelRow } from './apps/AppLevelRow'
import { DeviceRow } from './outputs/DeviceRow'
import type { AppLevel } from '@/lib/appsApi'
import type { AudioDevice } from '@/lib/outputsApi'

const readonlyDevice: AudioDevice = {
  id: 'dev-readonly',
  name: 'Read-only monitors',
  kind: 'output',
  transport: 'usb',
  sampleRate: 48_000,
  volume: 'read-only',
  connected: true,
  channels: 2,
  defaultProfileId: null,
  volumeLevel: 0.42,
  volumeWritable: false,
  muteWritable: false,
  muted: false,
  sampleRates: [44_100, 48_000],
  capabilities: { volume: false, mute: false, sampleRate: false, defaultOutput: true },
}

const app: AppLevel = {
  id: 'com.example.player',
  name: 'Player',
  identifier: 'com.example.player',
  initial: 'P',
  color: '#2F4A63',
  level: 80,
  muted: false,
  status: 'active',
  activity: 0,
  playing: true,
  pinned: false,
  changed: true,
}

describe('capability rendering', () => {
  it('disables read-only device volume, mute and sample-rate controls with a reason', () => {
    render(
      <ul>
        <DeviceRow
          device={readonlyDevice}
          selected
          platform="mac"
          surveyActive={false}
          profiles={[]}
          onUse={vi.fn()}
          onProfileChange={vi.fn()}
          onSampleRate={vi.fn()}
          onVolumeInput={vi.fn()}
          onVolumeSettled={vi.fn()}
          onMuteChange={vi.fn()}
          onState={vi.fn()}
          onNotice={vi.fn()}
        />
      </ul>,
    )

    const volume = screen.getByRole('slider', { name: 'Read-only monitors volume' })
    expect(volume).toBeDisabled()
    expect(volume).toHaveAttribute(
      'aria-valuetext',
      'The device exposes a level, but it is read-only.',
    )
    expect(screen.getByRole('button', { name: 'Mute Read-only monitors' })).toBeDisabled()
    expect(
      screen.getByRole('button', { name: /Change sample rate for Read-only monitors/ }),
    ).toBeDisabled()
    expect(screen.getByText('The device exposes a level, but it is read-only.')).toBeInTheDocument()
    expect(screen.getByText('The device reports its sample rate read-only.')).toBeInTheDocument()
  })

  it('disables per-app levels when the host reports no per-app gain', () => {
    render(
      <ul>
        <AppLevelRow
          app={app}
          disabled
          disabledReason="Per-app gain is not available on this system."
          supportsExclusions
          onLevelChange={vi.fn()}
          onMutedChange={vi.fn()}
          onTogglePin={vi.fn()}
          onHide={vi.fn()}
          onRemove={vi.fn()}
          onOpenExclusions={vi.fn()}
        />
      </ul>,
    )

    expect(screen.getByRole('slider', { name: 'Player level' })).toBeDisabled()
    expect(screen.getByRole('button', { name: 'Mute Player' })).toBeDisabled()
    expect(screen.getByText('Per-app gain is not available on this system.')).toBeInTheDocument()
  })
})
