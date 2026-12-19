import { Camera, type PermissionResponse } from 'expo-camera'
import { PermissionsAndroid, Platform } from 'react-native'

export interface MicPermissionLabel {
  value: string
  allowed: boolean
}

export type MicReading = Pick<PermissionResponse, 'granted' | 'canAskAgain'>

/** Text for the Microphone permission row on the Calibrate screen. */
export function micPermissionLabel(permission: MicReading | null): MicPermissionLabel {
  if (permission === null) return { value: 'Checking…', allowed: false }
  if (permission.granted) return { value: 'Allowed', allowed: true }
  if (permission.canAskAgain) return { value: 'Asked when you join', allowed: false }
  return { value: 'Off. Turn it on in Settings', allowed: false }
}

/**
 * Reads the microphone status from the API that asked for it on this platform,
 * so the row matches what the request changed. Android asks with
 * PermissionsAndroid (see `protocol/audio.ts`), so it reads from there too.
 */
export async function readMicPermission(): Promise<MicReading> {
  if (Platform.OS === 'android') {
    const granted = await PermissionsAndroid.check(PermissionsAndroid.PERMISSIONS.RECORD_AUDIO)
    return { granted, canAskAgain: true }
  }
  const status = await Camera.getMicrophonePermissionsAsync()
  return { granted: status.granted, canAskAgain: status.canAskAgain }
}
