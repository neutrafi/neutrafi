import { describe, expect, it } from 'vitest'
import type { AudioDevice, OutputFormat } from '@/lib/outputsApi'
import type { CorrectionSnapshot } from '@/types'
import { correctionOn, pathStatus, signalSteps, type SignalInputs } from './signalPath'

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
    headroomDb: -4,
    activeHeadroomDb: -4,
    bypassHeadroomDb: 0,
    preampDb: 0,
    peakGainDb: 3,
    peakFrequencyHz: 80,
    stageCount: 9,
    sampleRate: 48_000,
    channelDelayMs: [0, 0],
    ...extra,
  } as CorrectionSnapshot
}

const running = { running: true, faulted: false }
const idle = { running: false, faulted: false }

/** The steps while the live path runs. */
function runningSteps(inputs: Omit<SignalInputs, 'audio'>) {
  return signalSteps({ ...inputs, audio: running })
}

function step(steps: ReturnType<typeof signalSteps>, id: string) {
  const found = steps.find((entry) => entry.id === id)
  if (!found) throw new Error(`no step ${id}`)
  return found
}

describe('signal path steps', () => {
  it('lists the five steps in order', () => {
    const steps = runningSteps({ device, format, correction: correction(true), volume: null })
    expect(steps.map((entry) => entry.id)).toEqual([
      'source',
      'mixer',
      'correction',
      'volume',
      'output',
    ])
  })

  it('reports Correction on with its filter count and headroom, and flags the edge', () => {
    const steps = runningSteps({ device, format, correction: correction(true), volume: null })
    const stage = step(steps, 'correction')
    expect(stage.value).toBe('On')
    expect(stage.line).toBe('9 filters · −4.0 dB headroom')
    expect(stage.changesSamples).toBe(true)
  })

  it('reports Correction off as untouched sound', () => {
    const steps = runningSteps({ device, format, correction: correction(false), volume: null })
    const stage = step(steps, 'correction')
    expect(stage.value).toBe('Off')
    expect(stage.line).toBe('Sound is not changed.')
    expect(stage.changesSamples).toBe(false)
  })

  it('does not flag Correction while it is bypassed', () => {
    const steps = runningSteps({
      device,
      format,
      correction: correction(true, { bypassed: true }),
      volume: null,
    })
    const stage = step(steps, 'correction')
    expect(stage.value).toBe('Bypassed')
    expect(stage.changesSamples).toBe(false)
  })

  it('says Unknown for the source rate and for anything not yet read', () => {
    const steps = runningSteps({ device, format: null, correction: null, volume: null })
    expect(step(steps, 'source').value).toBe('Unknown')
    expect(step(steps, 'correction').value).toBe('Unknown')
    expect(step(steps, 'volume').value).toBe('Unknown')
    expect(step(steps, 'output').value).toBe('48.0 kHz · Unknown')
    expect(step(steps, 'output').line).toContain('Buffer: Unknown.')
  })

  it('flags software volume as a sample change and hardware volume as not', () => {
    const hardware = runningSteps({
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
    const software = runningSteps({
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
    const system = runningSteps({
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

  it('does not claim Correction while nothing processes the sound', () => {
    const off = signalSteps({
      device,
      format,
      correction: correction(true),
      volume: null,
      audio: idle,
    })
    expect(step(off, 'correction').value).toBe('Not running')
    expect(step(off, 'correction').line).toContain('Sound is not changed.')
    expect(step(off, 'correction').changesSamples).toBe(false)
    const stopped = signalSteps({
      device,
      format,
      correction: correction(true),
      volume: null,
      audio: { running: true, faulted: true },
    })
    expect(step(stopped, 'correction').value).toBe('Stopped')
    expect(step(stopped, 'correction').changesSamples).toBe(false)
  })

  it('does not claim a software volume that nothing applies', () => {
    const steps = signalSteps({
      device,
      format,
      correction: correction(false),
      volume: {
        level: 0.4,
        muted: false,
        path: 'software',
        deviceName: 'Main Output',
        deviceId: 'out-main',
        adjustable: false,
      },
      audio: idle,
    })
    expect(step(steps, 'volume').value).toBe('None')
    expect(step(steps, 'volume').line).toContain('Samples are not changed.')
    expect(step(steps, 'volume').changesSamples).toBe(false)
  })

  it('shows the device bit depth and buffer when they are read', () => {
    const steps = runningSteps({ device, format, correction: null, volume: null })
    expect(step(steps, 'output').value).toBe('48.0 kHz · 24-bit')
    expect(step(steps, 'output').line).toContain('Buffer: 256 frames.')
  })
})

describe('status line', () => {
  it('reads Corrected only while Correction really changes the sound', () => {
    expect(pathStatus(correction(true), running, false)).toBe('Corrected')
    expect(pathStatus(correction(true), idle, false)).toBe('Not running')
    expect(pathStatus(correction(true), { running: true, faulted: true }, false)).toBe('Stopped')
    expect(pathStatus(correction(true, { bypassed: true }), running, false)).toBe('Bypassed')
    expect(pathStatus(correction(false), running, false)).toBe('Correction off')
    expect(pathStatus(correction(false), idle, true)).toBe('Direct to device')
    expect(pathStatus(null, running, false)).toBe('Status unknown')
    expect(correctionOn(null)).toBeNull()
    expect(correctionOn(correction(true))).toBe(true)
  })
})
