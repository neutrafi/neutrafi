/**
 * Microphone permission for real survey capture.
 *
 * iOS: the native recorder activates `AVAudioSession` with the record
 * category, which presents the system prompt using the Info.plist string.
 * Android: request `RECORD_AUDIO` through React Native before the native
 * `AudioRecord` starts. No audio leaves this function.
 */
import { PermissionsAndroid, Platform } from 'react-native'

export async function ensureMicPermission(): Promise<boolean> {
  if (Platform.OS !== 'android') return true
  try {
    const result = await PermissionsAndroid.request(
      PermissionsAndroid.PERMISSIONS.RECORD_AUDIO,
      {
        title: 'Microphone for room measurement',
        message:
          'Neutrafi Remote records the room sweep while you capture a survey point. Captures stay on your local network.',
        buttonPositive: 'Allow',
        buttonNegative: 'Not now',
      },
    )
    return result === PermissionsAndroid.RESULTS.GRANTED
  } catch {
    return false
  }
}
