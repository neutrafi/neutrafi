import { call, subscribe } from './api'

/** Payload of `volume://changed`: the active output after any volume change. */
export interface VolumeChange {
  /** 0–1. */
  level: number
  muted: boolean
  /** `hardware`, `virtualMain`, `usb` or `software`. */
  path: string
  deviceName: string | null
  /** The active output, or null when a playing group owns the volume. */
  deviceId: string | null
  /** False when the output has no volume of its own and Neutrafi processes no audio. */
  adjustable: boolean
}

/**
 * The macOS permission for the volume keys, by the name System Settings gives
 * it. Listening needs the first one, and taking the keys over one of the others.
 */
export const VOLUME_KEYS_PERMISSION = {
  inputMonitoring: 'Input Monitoring',
  accessibility: 'Accessibility',
  // macOS 27.0 to 27.2.
  deviceControl: 'Device Control and Data Access',
  // macOS 27.3 and newer.
  override: 'System & App Protection Override',
} as const

export type VolumeKeysPermission = keyof typeof VOLUME_KEYS_PERMISSION

export interface MediaKeysStatus {
  enabled: boolean
  /** Neutrafi takes the keys from macOS instead of listening to them; always true on Windows. */
  takeOver: boolean
  /** The macOS permission is given; always true on Windows. */
  trusted: boolean
  /** The permission needed now. Its name and steps depend on the macOS version. */
  permission: VolumeKeysPermission
  /** The key tap is installed and receiving keys. */
  active: boolean
  /** `macos`, `windows`, `linux`, or `browser` in the preview. */
  platform: string
}

const VOLUME_EVENT = 'volume://changed'
const MEDIA_KEYS_EVENT = 'media-keys://changed'
/** The OSD starts fading its content before the window hides. */
const OSD_FADE_EVENT = 'volume://fade'
/** A failed volume key or shortcut, shown in the OSD in place of the volume. */
const OSD_NOTICE_EVENT = 'volume://notice'

/** Subscribe to the OSD fade start. */
export async function subscribeOsdFade(onFade: () => void): Promise<() => void> {
  try {
    return await subscribe(OSD_FADE_EVENT, () => onFade())
  } catch {
    return () => {}
  }
}

/** Subscribe to an error message for the OSD. */
export async function subscribeOsdNotice(onNotice: (message: string) => void): Promise<() => void> {
  try {
    return await subscribe<string>(OSD_NOTICE_EVENT, onNotice)
  } catch {
    return () => {}
  }
}

/** Subscribe to volume changes from every source (keys, knob, other windows). */
export async function subscribeVolumeChanges(
  onChange: (change: VolumeChange) => void,
): Promise<() => void> {
  try {
    return await subscribe<VolumeChange>(VOLUME_EVENT, onChange)
  } catch {
    return () => {}
  }
}

export async function getVolume(): Promise<VolumeChange | null> {
  return call<VolumeChange | null>('volume_get')
}

/**
 * Set the active output's level. The backend picks the active output, and
 * changes nothing when that is no longer `deviceId`, the one the level is for.
 */
export async function setVolume(level: number, deviceId: string | null): Promise<VolumeChange> {
  return call<VolumeChange>('volume_set', { level, deviceId })
}

/** Toggle mute on the active output. */
export async function toggleMute(): Promise<VolumeChange> {
  return call<VolumeChange>('volume_toggle_mute')
}

export async function getMediaKeysStatus(): Promise<MediaKeysStatus> {
  return call<MediaKeysStatus>('media_keys_status')
}

/** Subscribe to volume-key permission or tap status changes. */
export async function subscribeMediaKeysChanges(
  onChange: (status: MediaKeysStatus) => void,
): Promise<() => void> {
  try {
    return await subscribe<MediaKeysStatus>(MEDIA_KEYS_EVENT, onChange)
  } catch {
    return () => {}
  }
}

export async function setMediaKeysEnabled(enabled: boolean): Promise<MediaKeysStatus> {
  return call<MediaKeysStatus>('media_keys_set_enabled', { enabled })
}

/** macOS: take the volume keys from the system, or only listen to them. */
export async function setMediaKeysTakeOver(takeOver: boolean): Promise<MediaKeysStatus> {
  return call<MediaKeysStatus>('media_keys_set_take_over', { takeOver })
}

/**
 * macOS: ask for the volume keys and open the settings pane that allows them.
 * Show `VolumeKeysAccess` first: it says what this is and which steps follow.
 */
export async function requestVolumeKeys(): Promise<MediaKeysStatus> {
  return call<MediaKeysStatus>('media_keys_request_trust')
}

/**
 * Label for the volume path shown in the OSD. `system` is the sound server
 * scaling the samples, so it counts as software volume.
 */
export function volumePathLabel(path: string): string {
  if (path === 'usb') return 'USB'
  if (path === 'software' || path === 'system') return 'Software'
  return 'Hardware'
}
