/**
 * Microphone permission for a real survey and its live locating.
 *
 * iOS: asks the system microphone permission through expo-camera, which uses
 * the same AVAudioSession record permission the native module later checks.
 * Android: requests `RECORD_AUDIO` through React Native before the native
 * stream starts. No audio leaves this function.
 */
import { Camera } from 'expo-camera'
import { PermissionsAndroid, Platform } from 'react-native'

import { logError, logEvent } from '../log/eventLog'

export async function ensureMicPermission(): Promise<boolean> {
  const granted = await requestMicPermission()
  void logEvent(
    granted ? 'info' : 'warn',
    granted ? 'mic.permission.granted' : 'mic.permission.denied',
  )
  return granted
}

async function requestMicPermission(): Promise<boolean> {
  void logEvent('info', 'mic.permission.asked')
  if (Platform.OS === 'android') {
    try {
      const result = await PermissionsAndroid.request(PermissionsAndroid.PERMISSIONS.RECORD_AUDIO, {
        title: 'Microphone for room measurement',
        message:
          'Neutrafi Remote uses the phone microphone while you join a room measurement, for spots and live locating.',
        buttonPositive: 'Allow',
        buttonNegative: 'Not now',
      })
      return result === PermissionsAndroid.RESULTS.GRANTED
    } catch (error) {
      void logError('mic.permission.failed', error)
      return false
    }
  }
  try {
    const result = await Camera.requestMicrophonePermissionsAsync()
    return result.granted
  } catch (error) {
    void logError('mic.permission.failed', error)
    return false
  }
}
