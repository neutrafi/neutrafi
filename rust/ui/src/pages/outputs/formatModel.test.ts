import { describe, expect, it } from 'vitest'
import type { AudioDevice, OutputFormat } from '@/lib/outputsApi'
import {
  bufferChoices,
  bufferMs,
  channelLabel,
  depthChoices,
  disabledNote,
  formatDb,
  rateChoices,
  withSystemDefault,
} from './formatModel'

const device = {
  id: 'out-main',
  name: 'Main Output',
  kind: 'output',
  transport: 'usb',
  sampleRate: 48_000,
  volume: 'hardware',
  connected: true,
  channels: 2,
  sampleRates: [44_100, 48_000, 88_200, 96_000, 192_000],
} as AudioDevice

const format: OutputFormat = {
  channels: 2,
  bufferFrames: 256,
  bufferFramesRange: { min: 64, max: 1024 },
  bufferWritable: true,
  bitDepth: 24,
  availableBitDepths: [16, 24],
  bitDepthWritable: true,
  readOnlyReason: null,
}

const NOT_OFFERED = 'Greyed-out values are not offered by this device.'

describe('format model', () => {
  it('shows buffer length in milliseconds at the current rate', () => {
    expect(bufferMs(256, 48_000)).toBe('5.3 ms')
    expect(bufferMs(512, 96_000)).toBe('5.3 ms')
  })

  it('marks a rate the device does not report as disabled, with the reason', () => {
    const rates = rateChoices(device, false)
    const offered = rates.find((choice) => choice.value === 48_000)
    const missing = rates.find((choice) => choice.value === 176_400)
    expect(offered?.disabledReason).toBeNull()
    expect(missing?.disabledReason).toBe(NOT_OFFERED)
  })

  it('disables every rate with one reason while a measurement runs', () => {
    const rates = rateChoices(device, true)
    expect(
      rates.every((choice) => choice.disabledReason === 'Finish or exit the measurement first.'),
    ).toBe(true)
  })

  it('explains a device that reports no rates at all', () => {
    const silent = { ...device, sampleRates: [] } as AudioDevice
    expect(rateChoices(silent, false)[0].disabledReason).toBe(
      'This device does not report its rates.',
    )
  })

  it('disables buffer sizes outside the device range and bit depths it lacks', () => {
    const buffers = bufferChoices(format, false)
    expect(buffers.find((choice) => choice.value === 32)?.disabledReason).toMatch(/64–1024/)
    expect(buffers.find((choice) => choice.value === 128)?.disabledReason).toBeNull()
    const depths = depthChoices(format, false)
    expect(depths.find((choice) => choice.value === 32)?.disabledReason).toBe(NOT_OFFERED)
  })

  it('leaves buffer sizes open when the device reports no range', () => {
    const open = bufferChoices({ ...format, bufferFramesRange: null }, false)
    expect(open.every((choice) => choice.disabledReason === null)).toBe(true)
  })

  it('says a shared reason once under a group, or returns null', () => {
    const two = { ...device, sampleRates: [44_100, 48_000] } as AudioDevice
    expect(rateChoices(two, false).filter((choice) => choice.disabledReason).length).toBe(4)
    expect(disabledNote(rateChoices(two, false))).toBe(NOT_OFFERED)
    expect(disabledNote(depthChoices(format, false))).toBe(NOT_OFFERED)
    expect(
      disabledNote(depthChoices({ ...format, availableBitDepths: [16, 24, 32] }, false)),
    ).toBeNull()
  })

  it('names channels and formats dB with a true minus sign', () => {
    expect(channelLabel(2)).toBe('Stereo')
    expect(channelLabel(1)).toBe('Mono')
    expect(channelLabel(8)).toBe('8 channels')
    expect(formatDb(-4)).toBe('−4.0 dB')
    expect(formatDb(0)).toBe('0.0 dB')
  })
})

describe('withSystemDefault', () => {
  const base = [{ value: 48_000, label: '48.0 kHz', disabledReason: null }]

  it('adds a Default choice that is enabled outside a measurement', () => {
    expect(withSystemDefault(base, false)).toEqual([
      ...base,
      { value: 0, label: 'Default', disabledReason: null },
    ])
  })

  it('disables Default while a measurement runs, and says why', () => {
    const choices = withSystemDefault(base, true)
    expect(choices.at(-1)?.disabledReason).toMatch(/measurement/)
  })
})
