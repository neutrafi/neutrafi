import { PermissionsAndroid, Platform } from 'react-native'
import { Camera } from 'expo-camera'

import { micPermissionLabel, readMicPermission } from '../micPermission'

describe('microphone permission label', () => {
  test('shows a checking state before the permission resolves', () => {
    expect(micPermissionLabel(null)).toEqual({ value: 'Checking…', allowed: false })
  })

  test('reports a granted microphone as allowed', () => {
    expect(micPermissionLabel({ granted: true, canAskAgain: false })).toEqual({
      value: 'Allowed',
      allowed: true,
    })
  })

  test('prompts on join while the permission can still be asked', () => {
    expect(micPermissionLabel({ granted: false, canAskAgain: true })).toEqual({
      value: 'Asked when you join',
      allowed: false,
    })
  })

  test('sends the user to Settings when the permission cannot be asked again', () => {
    expect(micPermissionLabel({ granted: false, canAskAgain: false })).toEqual({
      value: 'Off. Turn it on in Settings',
      allowed: false,
    })
  })
})

describe('readMicPermission reads the API that asked', () => {
  const originalOs = Platform.OS

  afterEach(() => {
    Platform.OS = originalOs
    jest.restoreAllMocks()
  })

  test('Android reads PermissionsAndroid after a request', async () => {
    Platform.OS = 'android'
    const check = jest.spyOn(PermissionsAndroid, 'check').mockResolvedValue(false)
    const camera = jest.spyOn(Camera, 'getMicrophonePermissionsAsync')
    await expect(readMicPermission()).resolves.toEqual({ granted: false, canAskAgain: true })
    expect(check).toHaveBeenCalled()
    expect(camera).not.toHaveBeenCalled()
  })

  test('iOS reads the expo-camera microphone status', async () => {
    Platform.OS = 'ios'
    jest
      .spyOn(Camera, 'getMicrophonePermissionsAsync')
      .mockResolvedValue({ granted: true, canAskAgain: false } as never)
    await expect(readMicPermission()).resolves.toEqual({ granted: true, canAskAgain: false })
  })
})
