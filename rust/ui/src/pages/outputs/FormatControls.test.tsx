import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { AudioDevice, OutputFormat, OutputsState } from '@/lib/outputsApi'
import { changeSampleRate, getOutputFormat, setBitDepth, setBufferFrames } from '@/lib/outputsApi'
import { hostOpenSystemSettings } from '@/lib/hostApi'
import type { Platform } from '@/lib/platform'
import { FormatControls, FormatDisclosure } from './FormatControls'
import type { OutputFormatModel } from './useOutputFormat'

vi.mock('@/lib/outputsApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/outputsApi')>()),
  changeSampleRate: vi.fn(),
  getOutputFormat: vi.fn(),
  setBufferFrames: vi.fn(),
  setBitDepth: vi.fn(),
}))
vi.mock('@/lib/hostApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/hostApi')>()),
  hostOpenSystemSettings: vi.fn(),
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
  sampleRates: [44_100, 48_000, 88_200, 96_000, 192_000],
  capabilities: { volume: true, mute: true, sampleRate: true, defaultOutput: true },
}

const macFormat: OutputFormat = {
  channels: 2,
  bufferFrames: 256,
  bufferFramesRange: { min: 16, max: 4096 },
  bufferWritable: true,
  bitDepth: 24,
  availableBitDepths: [16, 24, 32],
  bitDepthWritable: true,
  readOnlyReason: null,
}

const unreported: OutputFormat = {
  channels: 2,
  bufferFrames: null,
  bufferFramesRange: null,
  bufferWritable: false,
  bitDepth: null,
  availableBitDepths: [],
  bitDepthWritable: false,
  readOnlyReason: null,
}

function model(
  format: OutputFormat | null,
  error: string | null = null,
): OutputFormatModel & {
  apply: ReturnType<typeof vi.fn>
} {
  return { format, error, apply: vi.fn(async () => undefined) }
}

function renderControls(options: {
  platform?: Platform
  format?: OutputFormat | null
  surveyActive?: boolean
  dev?: AudioDevice
  compact?: boolean
}) {
  const onState = vi.fn()
  const onNotice = vi.fn()
  const state = model(options.format === undefined ? macFormat : options.format)
  render(
    <FormatControls
      device={options.dev ?? device}
      platform={options.platform ?? 'mac'}
      surveyActive={options.surveyActive ?? false}
      model={state}
      compact={options.compact}
      onState={onState}
      onNotice={onNotice}
    />,
  )
  return { state, onState, onNotice }
}

describe('FormatControls on macOS', () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })

  it('disables a rate the device does not offer and says why', () => {
    renderControls({})
    const rate = screen.getByRole('button', { name: 'Sample rate 192.0 kHz' })
    expect(rate).toBeEnabled()
    const missing = screen.getByRole('button', { name: 'Sample rate 176.4 kHz' })
    const reason = 'Greyed-out values are not offered by this device.'
    expect(missing).toBeDisabled()
    expect(missing).toHaveAttribute('title', reason)
    expect(screen.getAllByText(reason).length).toBeGreaterThan(0)
  })

  it('opens the rate confirmation with the chosen rate, then applies it', async () => {
    const { onState, onNotice } = renderControls({})
    vi.mocked(changeSampleRate).mockResolvedValue({ devices: [] } as unknown as OutputsState)
    fireEvent.click(screen.getByRole('button', { name: 'Sample rate 96.0 kHz' }))
    const dialog = await screen.findByTestId('sample-rate-dialog')
    expect(within(dialog).getByRole('combobox', { name: 'New sample rate' })).toHaveValue('96000')
    fireEvent.click(within(dialog).getByRole('button', { name: 'Change' }))
    await waitFor(() => expect(changeSampleRate).toHaveBeenCalledWith('out-main', 96_000))
    await waitFor(() => expect(onState).toHaveBeenCalled())
    expect(onNotice).toHaveBeenCalledWith(
      'Main Output is now 96.0 kHz. Every app using it changed.',
    )
  })

  it('asks before a bit-depth change and says the depth stays on the device', async () => {
    const { state } = renderControls({})
    fireEvent.click(screen.getByRole('button', { name: 'Bit depth 16-bit' }))
    expect(state.apply).not.toHaveBeenCalled()
    expect(setBitDepth).not.toHaveBeenCalled()
    const dialog = await screen.findByTestId('bit-depth-dialog')
    expect(within(dialog).getByText('Change Main Output from 24-bit to 16-bit?')).toBeVisible()
    expect(
      within(dialog).getByText(
        /The bit depth stays on the device for every app after Neutrafi quits/,
      ),
    ).toBeVisible()
    fireEvent.click(within(dialog).getByRole('button', { name: 'Change' }))
    await waitFor(() => expect(setBitDepth).toHaveBeenCalledWith('out-main', 16))
    await waitFor(() => expect(state.apply).toHaveBeenCalledTimes(1))
  })

  it('cancelling a bit-depth change writes nothing', async () => {
    const { state } = renderControls({})
    fireEvent.click(screen.getByRole('button', { name: 'Bit depth 32-bit' }))
    const dialog = await screen.findByTestId('bit-depth-dialog')
    fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }))
    expect(screen.queryByTestId('bit-depth-dialog')).not.toBeInTheDocument()
    expect(setBitDepth).not.toHaveBeenCalled()
    expect(state.apply).not.toHaveBeenCalled()
  })

  it('does not ask when the chosen bit depth is already in use', () => {
    renderControls({})
    fireEvent.click(screen.getByRole('button', { name: 'Bit depth 24-bit' }))
    expect(screen.queryByTestId('bit-depth-dialog')).not.toBeInTheDocument()
  })

  it('applies a buffer size through the model', () => {
    const { state } = renderControls({})
    fireEvent.click(screen.getByRole('button', { name: 'Buffer 512' }))
    expect(state.apply).toHaveBeenCalledTimes(1)
    expect(setBufferFrames).toHaveBeenCalledWith('out-main', 512)
  })

  it('shows the buffer length in milliseconds at the current rate', () => {
    renderControls({})
    expect(screen.getByText('5.3 ms')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Buffer 256' })).toHaveAttribute(
      'aria-pressed',
      'true',
    )
  })

  it('disables buffer sizes outside the device range with the range as the reason', () => {
    renderControls({ format: { ...macFormat, bufferFramesRange: { min: 64, max: 1024 } } })
    expect(screen.getByRole('button', { name: 'Buffer 32' })).toBeDisabled()
    expect(screen.getByText(/Outside this device's range \(64–1024 frames\)/)).toBeInTheDocument()
  })

  it('lists only the bit depths the device offers and shows channels as read-only', () => {
    renderControls({ format: { ...macFormat, availableBitDepths: [16, 24] } })
    expect(screen.getByRole('button', { name: 'Bit depth 16-bit' })).toBeEnabled()
    expect(screen.getByRole('button', { name: 'Bit depth 32-bit' })).toBeDisabled()
    expect(screen.getByText('Stereo')).toBeInTheDocument()
    expect(screen.getByText('read-only')).toBeInTheDocument()
  })

  it('disables every write with the measurement reason while a survey runs', () => {
    renderControls({ surveyActive: true })
    expect(screen.getByRole('button', { name: 'Buffer 256' })).toBeDisabled()
    expect(screen.getAllByText('Finish or exit the measurement first.').length).toBeGreaterThan(0)
  })

  it('shows an error from the last write beside the controls', () => {
    renderControls({ format: macFormat })
    const { unmount } = render(
      <FormatControls
        device={device}
        platform="mac"
        surveyActive={false}
        model={model(macFormat, 'Core Audio rejected the buffer size change')}
        onState={vi.fn()}
        onNotice={vi.fn()}
      />,
    )
    expect(screen.getByRole('alert')).toHaveTextContent(
      'Core Audio rejected the buffer size change',
    )
    unmount()
  })
})

describe('FormatControls on platforms that cannot set the format', () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })

  it('says why a Linux output that is not ALSA cannot be written', () => {
    renderControls({
      platform: 'linux',
      format: {
        ...unreported,
        bitDepth: 16,
        availableBitDepths: [16, 32],
        readOnlyReason:
          'This output is not an ALSA device. PipeWire chooses its rate and format, so Neutrafi cannot write them.',
      },
    })
    // Sample rate, buffer and bit depth each say why they cannot be written.
    expect(screen.getAllByText(/This output is not an ALSA device/)).toHaveLength(3)
    expect(screen.queryByRole('button', { name: /Buffer/ })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /Bit depth/ })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Open Sound settings' })).not.toBeInTheDocument()
  })

  it('writes the Linux controls and offers Default on each', () => {
    renderControls({
      platform: 'linux',
      format: {
        ...macFormat,
        bufferFramesRange: null,
        bufferFrames: null,
        bitDepth: 16,
        availableBitDepths: [16, 32],
      },
    })
    expect(screen.getByRole('button', { name: 'Sample rate 96.0 kHz' })).toBeEnabled()
    expect(screen.getByRole('button', { name: 'Sample rate Default' })).toBeEnabled()
    expect(screen.getByRole('button', { name: 'Buffer 256' })).toBeEnabled()
    expect(screen.getByRole('button', { name: 'Buffer Default' })).toBeEnabled()
    expect(screen.getByRole('button', { name: 'Bit depth 32-bit' })).toBeEnabled()
    expect(screen.getByRole('button', { name: 'Bit depth Default' })).toBeEnabled()
  })

  it('confirms a Linux sample rate change with the restart warning, then applies it', async () => {
    const { onState, onNotice } = renderControls({ platform: 'linux' })
    vi.mocked(changeSampleRate).mockResolvedValue({ devices: [] } as unknown as OutputsState)
    fireEvent.click(screen.getByRole('button', { name: 'Sample rate 96.0 kHz' }))
    const dialog = await screen.findByTestId('sample-rate-dialog')
    expect(
      within(dialog).getByText(
        'Changing this restarts the sound server. All sound stops for a moment.',
      ),
    ).toBeInTheDocument()
    expect(
      within(dialog).getByText(
        "Neutrafi saves this in the sound server's settings, so it stays after Neutrafi quits.",
      ),
    ).toBeInTheDocument()
    fireEvent.click(within(dialog).getByRole('button', { name: 'Change' }))
    await waitFor(() => expect(changeSampleRate).toHaveBeenCalledWith('out-main', 96_000))
    await waitFor(() => expect(onState).toHaveBeenCalled())
    expect(onNotice).toHaveBeenCalledWith(
      'Main Output is now 96.0 kHz. Every app using it changed.',
    )
  })

  it("removes Neutrafi's Linux rate setting when Default is chosen", async () => {
    const { onNotice } = renderControls({ platform: 'linux' })
    vi.mocked(changeSampleRate).mockResolvedValue({ devices: [] } as unknown as OutputsState)
    fireEvent.click(screen.getByRole('button', { name: 'Sample rate Default' }))
    const dialog = await screen.findByTestId('sample-rate-dialog')
    expect(
      within(dialog).getByText("Default removes Neutrafi's setting for this output."),
    ).toBeInTheDocument()
    fireEvent.click(within(dialog).getByRole('button', { name: 'Change' }))
    await waitFor(() => expect(changeSampleRate).toHaveBeenCalledWith('out-main', 0))
    await waitFor(() =>
      expect(onNotice).toHaveBeenCalledWith('Main Output uses the system rate again.'),
    )
  })

  it('confirms a Linux buffer change before it is applied', async () => {
    vi.mocked(setBufferFrames).mockResolvedValue({ ...macFormat, bufferFrames: 512 })
    renderControls({ platform: 'linux', format: { ...macFormat, bufferFramesRange: null } })
    fireEvent.click(screen.getByRole('button', { name: 'Buffer 512' }))
    const dialog = await screen.findByTestId('buffer-dialog')
    expect(
      within(dialog).getByText(
        'Changing this restarts the sound server. All sound stops for a moment.',
      ),
    ).toBeInTheDocument()
    expect(setBufferFrames).not.toHaveBeenCalled()
    fireEvent.click(within(dialog).getByRole('button', { name: 'Change' }))
    await waitFor(() => expect(setBufferFrames).toHaveBeenCalledWith('out-main', 512))
  })

  it('shows the Windows formats read-only and opens the Sound settings page', () => {
    vi.mocked(hostOpenSystemSettings).mockResolvedValue(undefined)
    const { onNotice } = renderControls({
      platform: 'win',
      format: { ...unreported, channels: 2 },
      dev: {
        ...device,
        capabilities: { volume: false, mute: false, sampleRate: false, defaultOutput: true },
      },
    })
    expect(screen.getAllByText(/Change it in the device's Sound settings/)).toHaveLength(2)
    expect(screen.getByText('Change this in the OS sound settings.')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Open Sound settings' }))
    expect(hostOpenSystemSettings).toHaveBeenCalledWith('sound')
    expect(onNotice).not.toHaveBeenCalled()
  })

  it('reports a failed Sound settings open as a notice', async () => {
    vi.mocked(hostOpenSystemSettings).mockRejectedValue(new Error('the system opener exited'))
    const { onNotice } = renderControls({ platform: 'win', format: unreported })
    fireEvent.click(screen.getByRole('button', { name: 'Open Sound settings' }))
    await waitFor(() => expect(onNotice).toHaveBeenCalledWith('the system opener exited'))
  })
})

describe('FormatControls as lists', () => {
  const options = (name: string) =>
    within(screen.getByRole('combobox', { name }))
      .getAllByRole('option')
      .map((option) => option.textContent)

  it('lists only what the device offers', () => {
    renderControls({ compact: true, format: { ...macFormat, availableBitDepths: [24, 32] } })
    expect(options('Sample rate')).toEqual([
      '44.1 kHz',
      '48.0 kHz',
      '88.2 kHz',
      '96.0 kHz',
      '192.0 kHz',
    ])
    expect(options('Bit depth')).toEqual(['24-bit', '32-bit'])
  })

  it('names a value in use that is not among the choices', () => {
    renderControls({
      compact: true,
      dev: { ...device, sampleRate: 16_000 },
      format: { ...macFormat, bufferFrames: 471, bitDepth: null },
    })
    expect(screen.getByRole('combobox', { name: 'Sample rate' })).toHaveDisplayValue('16.0 kHz')
    expect(screen.getByRole('combobox', { name: 'Buffer' })).toHaveDisplayValue(
      '471 frames (29.4 ms)',
    )
    expect(screen.getByRole('combobox', { name: 'Bit depth' })).toHaveDisplayValue('Unknown')
  })

  it('shows Default on Linux when nothing is set, and asks before a change', async () => {
    renderControls({
      compact: true,
      platform: 'linux',
      format: { ...macFormat, bufferFrames: null },
    })
    const buffer = screen.getByRole('combobox', { name: 'Buffer' })
    expect(buffer).toHaveDisplayValue('Default')
    fireEvent.change(buffer, { target: { value: '512' } })
    expect(await screen.findByTestId('buffer-dialog')).toBeVisible()
    expect(setBufferFrames).not.toHaveBeenCalled()
  })
})

describe('FormatDisclosure', () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })

  it('reads the format only once it is opened', async () => {
    vi.mocked(getOutputFormat).mockResolvedValue(macFormat)
    render(
      <FormatDisclosure
        device={{ ...device, id: 'out-hdmi', name: 'HDMI Display Audio' }}
        platform="mac"
        surveyActive={false}
        onState={vi.fn()}
        onNotice={vi.fn()}
      />,
    )
    expect(getOutputFormat).not.toHaveBeenCalled()
    fireEvent.click(screen.getByText('Format'))
    await waitFor(() => expect(getOutputFormat).toHaveBeenCalledWith('out-hdmi'))
    expect(await screen.findByTestId('format-controls')).toBeInTheDocument()
  })

  it('says to connect the output instead of reading a disconnected one', async () => {
    render(
      <FormatDisclosure
        device={{ ...device, connected: false }}
        platform="mac"
        surveyActive={false}
        onState={vi.fn()}
        onNotice={vi.fn()}
      />,
    )
    fireEvent.click(screen.getByText('Format'))
    expect(await screen.findByText('Connect this output to change its format.')).toBeInTheDocument()
    expect(getOutputFormat).not.toHaveBeenCalled()
  })
})
