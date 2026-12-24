import { render, screen, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { audioStatus, getCorrection, subscribe } from '@/lib/api'
import type { AudioDevice, OutputFormat, OutputRoute } from '@/lib/outputsApi'
import { getOutputFormat, setBitPerfectWhenOff } from '@/lib/outputsApi'
import { getVolume, subscribeVolumeChanges, type VolumeChange } from '@/lib/volumeApi'
import type { CorrectionSnapshot } from '@/types'
import { SignalPathCard } from './SignalPathCard'

vi.mock('@/lib/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/api')>()),
  audioStatus: vi.fn(),
  getCorrection: vi.fn(),
  subscribe: vi.fn(),
}))
vi.mock('@/lib/outputsApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/outputsApi')>()),
  getOutputFormat: vi.fn(),
}))
vi.mock('@/lib/volumeApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/volumeApi')>()),
  getVolume: vi.fn(),
  subscribeVolumeChanges: vi.fn(),
}))

const device: AudioDevice = {
  id: 'out-main',
  name: 'Main Output',
  kind: 'output',
  transport: 'usb',
  sampleRate: 48_000,
  volume: 'hardware',
  connected: true,
  channels: 2,
  sampleRates: [44_100, 48_000, 96_000],
  capabilities: { volume: true, mute: true, sampleRate: true, defaultOutput: true },
}

const format: OutputFormat = {
  channels: 2,
  bufferFrames: 256,
  bufferFramesRange: { min: 16, max: 4096 },
  bufferWritable: true,
  bitDepth: 24,
  availableBitDepths: [16, 24, 32],
  bitDepthWritable: true,
  readOnlyReason: null,
}

function snapshot(enabled: boolean): CorrectionSnapshot {
  return {
    output: 'out-main',
    plays: enabled ? 'Studio room' : 'Original sound',
    correctionError: null,
    settings: { enabled, source: 'room', bands: [], preampDb: 0 },
    bypassed: false,
    compareOffsetDb: 0,
    headroomDb: -4,
    eqHeard: enabled,
    eqActive: false,
    targetActive: false,
    preampDb: 0,
    peakGainDb: 3,
    peakFrequencyHz: 80,
    stageCount: 9,
    sampleRate: 48_000,
    channelDelayMs: [0, 0],
  }
}

function renderCard(
  switchOn: boolean | null,
  volume: VolumeChange | null = {
    level: 0.68,
    muted: false,
    path: 'hardware',
    deviceName: 'Main Output',
    deviceId: 'out-main',
    adjustable: true,
  },
  platform: 'mac' | 'linux' | 'win' = 'mac',
  running = true,
  route: OutputRoute | null = null,
  output = device,
) {
  vi.mocked(audioStatus).mockResolvedValue({
    running,
    sampleRate: 48_000,
    bufferFrames: 256,
    message: '',
  })
  vi.mocked(getCorrection).mockResolvedValue(
    switchOn === null ? (undefined as unknown as CorrectionSnapshot) : snapshot(switchOn),
  )
  vi.mocked(getOutputFormat).mockResolvedValue(format)
  vi.mocked(subscribe).mockResolvedValue(() => {})
  vi.mocked(subscribeVolumeChanges).mockResolvedValue(() => {})
  vi.mocked(getVolume).mockResolvedValue(volume)
  return render(
    <SignalPathCard
      device={output}
      route={route}
      platform={platform}
      surveyActive={false}
      onState={vi.fn()}
      onNotice={vi.fn()}
    />,
  )
}

function step(id: string): HTMLElement {
  const element = document.querySelector<HTMLElement>(`[data-step="${id}"]`)
  if (!element) throw new Error(`no step ${id}`)
  return element
}

describe('SignalPathCard', () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })

  it('shows Neutrafi on with the filter count and headroom', async () => {
    renderCard(true)
    expect(await screen.findByText('On · Studio room')).toBeInTheDocument()
    const correction = await within(step('neutrafi')).findByText('9 filters · −4.0 dB headroom')
    expect(correction).toBeInTheDocument()
    expect(step('neutrafi')).toHaveAttribute('data-changes', 'true')
    expect(within(step('neutrafi')).getByText('On')).toBeInTheDocument()
  })

  it('does not claim to correct while system audio is not running', async () => {
    renderCard(true, undefined, 'mac', false)
    expect(await screen.findAllByText('Not running')).toHaveLength(2)
    expect(step('neutrafi')).toHaveAttribute('data-changes', 'false')
    expect(screen.queryByText('On · Studio room')).not.toBeInTheDocument()
  })

  it('shows untouched sound when Neutrafi is off', async () => {
    renderCard(false)
    expect(await screen.findByText('Off · Original sound')).toBeInTheDocument()
    expect(screen.queryByText('Direct to device')).not.toBeInTheDocument()
    expect(await within(step('neutrafi')).findByText('Sound is not changed.')).toBeInTheDocument()
    expect(step('neutrafi')).toHaveAttribute('data-changes', 'false')
    expect(screen.queryByText('On · Studio room')).not.toBeInTheDocument()
  })

  it('shows Direct to device only when bit-perfect takes Neutrafi out of the path', async () => {
    await setBitPerfectWhenOff(true)
    try {
      renderCard(false)
      expect(await screen.findByText('Direct to device')).toBeInTheDocument()
      expect(screen.queryByText('Off · Original sound')).not.toBeInTheDocument()
    } finally {
      await setBitPerfectWhenOff(false)
    }
  })

  it('shows Direct to device on Linux too, when bit-perfect takes Neutrafi out of the path', async () => {
    await setBitPerfectWhenOff(true)
    try {
      renderCard(false, undefined, 'linux')
      expect(await screen.findByText('Direct to device')).toBeInTheDocument()
    } finally {
      await setBitPerfectWhenOff(false)
    }
  })

  it('says why Neutrafi stays in the path when the route changes the sound', async () => {
    await setBitPerfectWhenOff(true)
    try {
      renderCard(false, undefined, 'mac', true, {
        id: 'route-desk',
        name: 'Desk Speakers',
        deviceId: 'out-main',
        leftChannel: 1,
        rightChannel: 2,
        mode: 'stereo',
        trimDb: -3,
        balance: 0,
      })
      expect(
        await screen.findByText(
          'Desk Speakers changes the channels or the level, so Neutrafi stays in the audio path.',
        ),
      ).toBeInTheDocument()
      expect(screen.getByText('Off · Original sound')).toBeInTheDocument()
      expect(screen.queryByText('Direct to device')).not.toBeInTheDocument()
      expect(within(step('route')).getByText('trim −3.0 dB')).toBeInTheDocument()
    } finally {
      await setBitPerfectWhenOff(false)
    }
  })

  it('says that Neutrafi stays in the path while only it applies the volume or the mute', async () => {
    const reason =
      'Only Neutrafi can turn down or mute this output, so it stays in the audio path until the volume is at 100% and not muted.'
    const plain: AudioDevice = {
      ...device,
      capabilities: { volume: false, mute: false, sampleRate: true, defaultOutput: true },
    }
    const software = { path: 'software', deviceName: null, deviceId: 'out-main', adjustable: true }
    await setBitPerfectWhenOff(true)
    try {
      for (const { output, level, muted, path, stays } of [
        { output: plain, level: 0.4, muted: false, path: 'software', stays: true },
        { output: plain, level: 1, muted: true, path: 'software', stays: true },
        { output: plain, level: 1, muted: false, path: 'software', stays: false },
        { output: device, level: 0.4, muted: true, path: 'hardware', stays: false },
      ]) {
        const { unmount } = renderCard(
          false,
          { ...software, level, muted, path },
          'mac',
          true,
          null,
          output,
        )
        expect(
          await screen.findByText(stays ? 'Off · Original sound' : 'Direct to device'),
        ).toBeInTheDocument()
        expect(screen.queryByText(reason) !== null).toBe(stays)
        unmount()
      }
    } finally {
      await setBitPerfectWhenOff(false)
    }
  })

  it('shows the device volume and output format it has read', async () => {
    renderCard(true)
    expect(await within(step('volume')).findByText('68%')).toBeInTheDocument()
    expect(step('volume')).toHaveAttribute('data-changes', 'false')
    expect(await within(step('output')).findByText('48.0 kHz · 24-bit')).toBeInTheDocument()
    expect(within(step('output')).getByText(/Buffer: 256 frames/)).toBeInTheDocument()
  })

  it('marks every fact it cannot read as Unknown and never guesses the source rate', async () => {
    renderCard(null, null)
    expect(await screen.findByText('Status unknown')).toBeInTheDocument()
    expect(within(step('source')).getByText('Unknown')).toBeInTheDocument()
    expect(within(step('neutrafi')).getByText('Unknown')).toBeInTheDocument()
    expect(within(step('volume')).getByText('Unknown')).toBeInTheDocument()
    expect(
      within(screen.getByRole('list', { name: 'Signal path' })).queryByText(/bit-perfect/i),
    ).toBeNull()
  })

  it('shows the bit-perfect switch in the slot under the path, above the format controls', async () => {
    renderCard(true)
    const slot = screen.getByTestId('signal-path-bit-perfect-slot')
    expect(within(slot).getByTestId('bit-perfect-switch')).toBeInTheDocument()
    expect(within(slot).getByText('Bit-perfect when Neutrafi is off')).toBeInTheDocument()
    expect(await screen.findByTestId('format-controls')).toBeInTheDocument()
    expect(screen.getByRole('list', { name: 'Signal path' }).children).toHaveLength(5)
  })
})
