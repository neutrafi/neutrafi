import { invokeReal, isTauri } from './api'

/** Payload of `volume://changed`: the active output after any volume change. */
export interface VolumeChange {
  /** 0–1. */
  level: number
  muted: boolean
  /** `hardware`, `virtualMain`, `usb` or `software`. */
  path: string
  deviceName: string | null
}

export interface MediaKeysStatus {
  enabled: boolean
  /** macOS Accessibility trust; always true on Windows. */
  trusted: boolean
  /** The key tap is installed and receiving keys. */
  active: boolean
  /** `macos`, `windows`, `linux`, or `browser` in the preview. */
  platform: string
}

export const VOLUME_EVENT = 'volume://changed'
/** The OSD starts fading its content before the window hides. */
export const OSD_FADE_EVENT = 'volume://fade'

/** Subscribe to the OSD fade start. */
export async function subscribeOsdFade(onFade: () => void): Promise<() => void> {
  if (!isTauri) return () => {}
  try {
    const { listen } = await import('@tauri-apps/api/event')
    return await listen(OSD_FADE_EVENT, () => onFade())
  } catch {
    return () => {}
  }
}

/** Subscribe to volume changes from every source (keys, knob, other windows). */
export async function subscribeVolumeChanges(
  onChange: (change: VolumeChange) => void,
): Promise<() => void> {
  if (!isTauri) return () => {}
  try {
    const { listen } = await import('@tauri-apps/api/event')
    return await listen<VolumeChange>(VOLUME_EVENT, (event) => onChange(event.payload))
  } catch {
    return () => {}
  }
}

export async function getVolume(): Promise<VolumeChange | null> {
  if (!isTauri) return null
  return invokeReal<VolumeChange>('volume_get')
}

let mockEnabled = true

export async function getMediaKeysStatus(): Promise<MediaKeysStatus> {
  if (isTauri) return invokeReal<MediaKeysStatus>('media_keys_status')
  return { enabled: mockEnabled, trusted: false, active: false, platform: 'browser' }
}

export async function setMediaKeysEnabled(enabled: boolean): Promise<MediaKeysStatus> {
  if (isTauri) return invokeReal<MediaKeysStatus>('media_keys_set_enabled', { enabled })
  mockEnabled = enabled
  return getMediaKeysStatus()
}

/** Label for the volume path shown in the OSD. */
export function volumePathLabel(path: string): string {
  if (path === 'usb') return 'USB'
  if (path === 'software') return 'Software'
  return 'Hardware'
}
