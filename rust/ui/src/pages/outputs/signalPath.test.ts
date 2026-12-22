import { describe, expect, it } from 'vitest'
import type { AudioDevice, OutputFormat } from '@/lib/outputsApi'
import type { VolumeChange } from '@/lib/volumeApi'
import type { CorrectionSnapshot } from '@/types'
import { signalSteps as steps_, type SignalInputs } from './signalPath'

const device = { id: 'out-main', name: 'Main Output', sampleRate: 48_000 } as AudioDevice

const format: OutputFormat = {
  channels: 2,
  bufferFrames: 256,
  bufferFramesRange: null,
  bufferWritable: true,
  bitDepth: 24,
  availableBitDepths: [16, 24, 32],
  bitDepthWritable: true,
  readOnlyReason: null,
}

function correction(enabled: boolean, extra: Partial<CorrectionSnapshot> = {}): CorrectionSnapshot {
  return {
    settings: { enabled, source: 'room', bands: [], preampDb: 0 },
    bypassed: false,
    compareOffsetDb: 0,
    headroomDb: enabled ? -4 : 0,
    eqHeard: enabled,
    eqActive: false,
    targetActive: false,
    preampDb: 0,
    peakGainDb: 3,
    peakFrequencyHz: 80,
    stageCount: 9,
    sampleRate: 48_000,
    channelDelayMs: [0, 0],
    ...extra,
  } as CorrectionSnapshot
}

type Optional = 'running' | 'faulted'

/** With system audio running and no fault unless a test says otherwise. */
const signalSteps = (
  inputs: Omit<SignalInputs, Optional> & Partial<Pick<SignalInputs, Optional>>,
) => steps_({ running: true, faulted: false, ...inputs })

function step(steps: ReturnType<typeof signalSteps>, id: string) {
  const found = steps.find((entry) => entry.id === id)
  if (!found) throw new Error(`no step ${id}`)
  return found
}

describe('signal path steps', () => {
  it('lists the five steps in order', () => {
    const steps = signalSteps({ device, format, correction: correction(true), volume: null })
    expect(steps.map((entry) => entry.id)).toEqual([
      'source',
      'mixer',
      'correction',
      'volume',
      'output',
    ])
  })

  it('reports Correction on with its filter count and headroom, and flags the edge', () => {
    const steps = signalSteps({ device, format, correction: correction(true), volume: null })
    const stage = step(steps, 'correction')
    expect(stage.value).toBe('On')
    expect(stage.line).toBe('9 filters · −4.0 dB headroom')
    expect(stage.changesSamples).toBe(true)
  })

  it('reports Correction off as untouched sound', () => {
    const steps = signalSteps({ device, format, correction: correction(false), volume: null })
    const stage = step(steps, 'correction')
    expect(stage.value).toBe('Off')
    expect(stage.line).toBe('Sound is not changed.')
    expect(stage.changesSamples).toBe(false)
  })

  it('does not claim Correction while nothing processes the sound', () => {
    const inputs = { device, format, correction: correction(true), volume: null }
    expect(step(signalSteps({ ...inputs, running: false }), 'correction')).toMatchObject({
      value: 'Not running',
      changesSamples: false,
    })
    expect(step(signalSteps({ ...inputs, faulted: true }), 'correction')).toMatchObject({
      value: 'Stopped',
      changesSamples: false,
    })
  })

  it('shows no volume on an output without one that nothing applies', () => {
    const steps = signalSteps({
      device,
      format,
      correction: null,
      volume: { level: 0.5, muted: false, path: 'software', adjustable: false } as VolumeChange,
    })
    expect(step(steps, 'volume')).toMatchObject({ value: 'None', changesSamples: false })
  })

  it('names the EQ and the headroom only while they change the samples', () => {
    const line = (extra: Partial<CorrectionSnapshot>, running = true) => {
      const steps = signalSteps({
        device,
        format,
        correction: correction(true, extra),
        running,
        volume: null,
      })
      const { value, line: text, changesSamples } = step(steps, 'correction')
      return [value, text, changesSamples]
    }
    expect(line({ eqActive: true })).toEqual(['On', '9 filters · your EQ · −4.0 dB headroom', true])
    expect(line({ eqActive: true, targetActive: true, headroomDb: 0 })[1]).toBe(
      '9 filters · target · your EQ',
    )
    expect(line({ stageCount: 0, headroomDb: 0 })).toEqual([
      'On',
      'Nothing to apply. Sound is not changed.',
      false,
    ])
    // A bypass keeps the level of the correction, so it is not untouched.
    const bypassed = { bypassed: true, eqHeard: false, eqActive: true }
    expect(line(bypassed)).toEqual(['Bypassed', 'level −4.0 dB', true])
    expect(line({ ...bypassed, headroomDb: 0 })[2]).toBe(false)
    // Compare holds the correction and leaves the EQ.
    expect(line({ ...bypassed, eqHeard: true, headroomDb: 0 })[1]).toBe('your EQ')
    expect(line({}, false)).toEqual(['Not running', 'Sound is not changed.', false])
  })

  it('says Unknown for the source rate and for anything not yet read', () => {
    const steps = signalSteps({ device, format: null, correction: null, volume: null })
    expect(step(steps, 'source').value).toBe('Unknown')
    expect(step(steps, 'correction').value).toBe('Unknown')
    expect(step(steps, 'volume').value).toBe('Unknown')
    expect(step(steps, 'output').value).toBe('48.0 kHz · Unknown')
    expect(step(steps, 'output').line).toContain('Buffer: Unknown.')
  })

  it('flags software volume as a sample change and hardware volume as not', () => {
    const hardware = signalSteps({
      device,
      format,
      correction: null,
      volume: {
        level: 0.68,
        muted: false,
        path: 'hardware',
        deviceName: 'Main Output',
        deviceId: 'out-main',
        adjustable: true,
      },
    })
    expect(step(hardware, 'volume').value).toBe('68%')
    expect(step(hardware, 'volume').changesSamples).toBe(false)
    const software = signalSteps({
      device,
      format,
      correction: null,
      volume: {
        level: 0.5,
        muted: true,
        path: 'software',
        deviceName: null,
        deviceId: null,
        adjustable: true,
      },
    })
    expect(step(software, 'volume').value).toBe('Muted')
    expect(step(software, 'volume').changesSamples).toBe(true)
    const system = signalSteps({
      device,
      format,
      correction: null,
      volume: {
        level: 0.4,
        muted: false,
        path: 'system',
        deviceName: 'Audient iD14',
        deviceId: 'usb-id14',
        adjustable: true,
      },
    })
    expect(step(system, 'volume').changesSamples).toBe(true)
    expect(step(system, 'volume').line).toContain('system mixer')
  })

  it('shows the device bit depth and buffer when they are read', () => {
    const steps = signalSteps({ device, format, correction: null, volume: null })
    expect(step(steps, 'output').value).toBe('48.0 kHz · 24-bit')
    expect(step(steps, 'output').line).toContain('Buffer: 256 frames.')
  })
})
