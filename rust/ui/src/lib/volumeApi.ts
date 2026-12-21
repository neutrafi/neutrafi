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

export interface MediaKeysStatus {
  enabled: boolean
  /** macOS Accessibility trust; always true on Windows. */
  trusted: boolean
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

/** Set the active output's level. The backend picks the active output. */
export async function setVolume(level: number): Promise<VolumeChange> {
  return call<VolumeChange>('volume_set', { level })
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

/**
 * Label for the volume path shown in the OSD. `system` is the sound server
 * scaling the samples, so it counts as software volume.
 */
export function volumePathLabel(path: string): string {
  if (path === 'usb') return 'USB'
  if (path === 'software' || path === 'system') return 'Software'
  return 'Hardware'
}
