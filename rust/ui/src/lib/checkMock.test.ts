import { describe, expect, it } from 'vitest'
import {
  MAX_TRANSLATION_DEVICES,
  TRANSLATION_DEVICES,
  activeTranslationDevice,
  buildCompareReport,
  cycleTranslationDevice,
  toggleTranslationDevice,
} from '@/lib/checkMock'

describe('translation device selection', () => {
  it('adds and removes a device', () => {
    const added = toggleTranslationDevice([], 'laptop')
    expect(added.selection).toEqual(['laptop'])
    expect(added.accepted).toBe(true)
    const removed = toggleTranslationDevice(added.selection, 'laptop')
    expect(removed.selection).toEqual([])
    expect(removed.accepted).toBe(true)
  })

  it('caps the selection at four and explains why the fifth was rejected', () => {
    let selection: string[] = []
    for (const device of TRANSLATION_DEVICES.slice(0, MAX_TRANSLATION_DEVICES)) {
      const result = toggleTranslationDevice(selection, device.id)
      expect(result.accepted).toBe(true)
      selection = result.selection
    }
    expect(selection).toHaveLength(MAX_TRANSLATION_DEVICES)
    const rejected = toggleTranslationDevice(selection, 'club')
    expect(rejected.accepted).toBe(false)
    expect(rejected.selection).toEqual(selection)
    expect(rejected.message).toContain('Up to 4 devices')
  })

  it('ignores unknown devices', () => {
    const result = toggleTranslationDevice(['laptop'], 'nope')
    expect(result.accepted).toBe(false)
    expect(result.selection).toEqual(['laptop'])
  })

  it('cycles the active device and wraps', () => {
    const selection = ['laptop', 'phone', 'car']
    expect(activeTranslationDevice(selection, 0)?.id).toBe('laptop')
    expect(cycleTranslationDevice(selection, 2, 1)).toBe(0)
    expect(cycleTranslationDevice(selection, 0, -1)).toBe(2)
    expect(activeTranslationDevice([], 0)).toBeNull()
  })
})

describe('compare report', () => {
  it('includes settings and the note but no audio metadata', () => {
    const report = buildCompareReport({
      mono: true,
      solo: 'left',
      referenceLevel: true,
      referenceSpl: 85,
      note: 'Bass is tighter',
    })
    const text = report.lines.join('\n')
    expect(text).toContain('Mono: on')
    expect(text).toContain('Solo: Left')
    expect(text).toContain('85 dB SPL')
    expect(text).toContain('Bass is tighter')
    expect(text).not.toContain('Track name')
  })
})
