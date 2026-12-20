import { describe, expect, it } from 'vitest'
import {
  exclusionsNote,
  groupsNote,
  parseFrame,
  parsePlatform,
  perAppCaptureSummary,
  perAppNote,
  platformLabel,
  resolvePlatform,
  resolvePreviewFrame,
  sampleRateNote,
  supportsExclusions,
  supportsGroups,
  supportsSampleRateChange,
} from './platform'

describe('parsePlatform', () => {
  it('accepts the query aliases and rejects everything else', () => {
    expect(parsePlatform('mac')).toBe('mac')
    expect(parsePlatform('macOS')).toBe('mac')
    expect(parsePlatform('osx')).toBe('mac')
    expect(parsePlatform('win')).toBe('win')
    expect(parsePlatform('Windows')).toBe('win')
    expect(parsePlatform('linux')).toBe('linux')
    expect(parsePlatform('bsd')).toBeNull()
    expect(parsePlatform(null)).toBeNull()
    expect(parsePlatform('')).toBeNull()
  })
})

describe('resolvePlatform', () => {
  it('defaults to macOS when the query is missing or malformed', () => {
    expect(resolvePlatform('')).toBe('mac')
    expect(resolvePlatform('?platform=plan9')).toBe('mac')
    expect(resolvePlatform('?foo=bar')).toBe('mac')
  })

  it('reads ?platform= from the search string', () => {
    expect(resolvePlatform('?platform=win')).toBe('win')
    expect(resolvePlatform('?platform=linux&x=1')).toBe('linux')
    expect(resolvePlatform('?platform=macos')).toBe('mac')
  })
  it('reads ?frame= for the browser preview window frame', () => {
    expect(parseFrame('win')).toBe('win')
    expect(parseFrame('windows')).toBe('win')
    expect(parseFrame('linux')).toBe('linux')
    expect(parseFrame('mac')).toBeNull()
    expect(resolvePreviewFrame('')).toBeNull()
    expect(resolvePreviewFrame('?frame=win')).toBe('win')
    expect(resolvePreviewFrame('?frame=linux&buttons=left')).toBe('linux')
  })
})

describe('platform gating', () => {
  it('only enables tap-dependent features on macOS', () => {
    for (const platform of ['mac', 'win', 'linux'] as const) {
      expect(supportsExclusions(platform)).toBe(platform === 'mac')
      expect(supportsSampleRateChange(platform)).toBe(platform === 'mac' || platform === 'linux')
      expect(supportsGroups(platform)).toBe(platform === 'mac')
    }
  })

  it('describes per-app capture honestly per platform', () => {
    expect(perAppCaptureSummary('mac')).toBe('Per-app levels are applied by a Core Audio tap.')
    expect(perAppCaptureSummary('win')).toBe('Per-app levels use the Windows audio session volume.')
    expect(perAppCaptureSummary('linux')).toBe('Per-app levels use the PipeWire node volume.')
    expect(perAppNote('mac')).toBeNull()
    expect(perAppNote('win')).toMatch(/session volume/i)
    expect(perAppNote('linux')).toMatch(/system-wide/i)
  })

  it('explains why exclusions and groups are unavailable', () => {
    expect(exclusionsNote('mac')).toBeNull()
    expect(exclusionsNote('win')).toMatch(/Tier C/)
    expect(exclusionsNote('linux')).toMatch(/PipeWire/)
    expect(groupsNote('mac')).toMatch(/Experimental/)
    expect(groupsNote('win')).toMatch(/macOS-only/)
    expect(groupsNote('linux')).toMatch(/macOS-only/)
  })

  it('sends non-macOS rate changes to the OS settings', () => {
    expect(sampleRateNote('mac')).toMatch(/affects every app/)
    expect(sampleRateNote('win')).toMatch(/OS sound settings/)
    expect(sampleRateNote('linux')).toMatch(/does not report the rates/)
    expect(platformLabel('mac')).toBe('macOS')
    expect(platformLabel('linux')).toBe('Linux')
  })
})
