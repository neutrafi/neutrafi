/**
 * Platform gating for the browser mock.
 *
 * The desktop host reports the real platform. In browser preview the same page
 * can demonstrate the platform-honest states with `?platform=mac|win|linux`.
 * Default is macOS because that is the only tier that currently implements the
 * per-app tap, exclusions, sample-rate writes and output groups.
 */
export type Platform = 'mac' | 'win' | 'linux'

const PLATFORM_QUERY = 'platform'

/** The window frame shown in the browser preview (`?frame=win|linux`). */
export type FramePlatform = 'win' | 'linux'
const FRAME_QUERY = 'frame'

export function parseFrame(value: string | null | undefined): FramePlatform | null {
  switch ((value ?? '').trim().toLowerCase()) {
    case 'win':
    case 'windows':
      return 'win'
    case 'linux':
      return 'linux'
    default:
      return null
  }
}

export function resolvePreviewFrame(search?: string): FramePlatform | null {
  const query = search ?? (typeof window === 'undefined' ? '' : window.location.search)
  return parseFrame(new URLSearchParams(query).get(FRAME_QUERY))
}

export const PLATFORMS: ReadonlyArray<{ id: Platform; label: string; short: string }> = [
  { id: 'mac', label: 'macOS', short: 'mac' },
  { id: 'win', label: 'Windows', short: 'win' },
  { id: 'linux', label: 'Linux', short: 'linux' },
]

export function parsePlatform(value: string | null | undefined): Platform | null {
  switch ((value ?? '').trim().toLowerCase()) {
    case 'mac':
    case 'macos':
    case 'osx':
      return 'mac'
    case 'win':
    case 'windows':
      return 'win'
    case 'linux':
      return 'linux'
    default:
      return null
  }
}

export function resolvePlatform(search?: string): Platform {
  const query = search ?? (typeof window === 'undefined' ? '' : window.location.search)
  return parsePlatform(new URLSearchParams(query).get(PLATFORM_QUERY)) ?? 'mac'
}

export function platformLabel(platform: Platform): string {
  return PLATFORMS.find((entry) => entry.id === platform)?.label ?? 'macOS'
}

/** DAW bypass needs a private process tap, which is macOS-only in v1. */
export function supportsExclusions(platform: Platform): boolean {
  return platform === 'mac'
}

/** Rate writes are a Core Audio flow on macOS and a sound server setting on Linux. */
export function supportsSampleRateChange(platform: Platform): boolean {
  return platform === 'mac' || platform === 'linux'
}

/**
 * Why buffer size or bit depth is read-only here. The desktop backend refuses
 * a write with the same sentence, so the page and the refusal agree.
 */
export function formatReadOnlyNote(platform: Platform, field: 'buffer' | 'bitDepth'): string {
  if (platform === 'linux') return 'PipeWire does not let Neutrafi change this output here.'
  if (platform === 'win') {
    return field === 'buffer'
      ? "Windows sets the buffer size. Change it in the device's Sound settings (Advanced)."
      : "Windows sets the format the device receives. Change it in the device's Sound settings (Advanced)."
  }
  return 'This device does not let Neutrafi change it.'
}

/** Multi-device aggregates are macOS-only and experimental. */
export function supportsGroups(platform: Platform): boolean {
  return platform === 'mac'
}

/** One plain sentence on how this platform applies per-app levels. */
export function perAppCaptureSummary(platform: Platform): string {
  if (platform === 'mac') return 'Per-app levels are applied by a Core Audio tap.'
  if (platform === 'win') return 'Per-app levels use the Windows audio session volume.'
  return 'Per-app levels use the PipeWire node volume.'
}

export function perAppNote(platform: Platform): string | null {
  if (platform === 'mac') return null
  if (platform === 'win') {
    return 'A level you set here is the one in the Windows volume mixer too.'
  }
  return 'A level you set here changes the app for the whole system, not only in Neutrafi.'
}

export function exclusionsNote(platform: Platform): string | null {
  if (platform === 'mac') return null
  if (platform === 'win') {
    return 'Neutrafi cannot leave out single apps on Windows.'
  }
  return 'Neutrafi cannot leave out single apps on Linux yet.'
}

export function groupsNote(platform: Platform): string | null {
  if (platform === 'mac') return null
  if (platform === 'win') {
    return 'Groups work on macOS only.'
  }
  return 'Groups work on macOS only.'
}

export function sampleRateNote(platform: Platform): string {
  if (platform === 'mac') return 'Changing the rate here affects every app using the device.'
  if (platform === 'linux') return 'PipeWire does not report the rates this output offers.'
  return 'Change this in the OS sound settings.'
}

export function hardwareVolumeLabel(
  volume: 'hardware' | 'system' | 'software' | 'read-only' | 'none',
): string {
  switch (volume) {
    case 'hardware':
      return 'Hardware volume'
    case 'system':
      return 'System volume'
    case 'software':
      return 'Software only'
    case 'read-only':
      return 'Read-only level'
    default:
      return 'No volume control'
  }
}
