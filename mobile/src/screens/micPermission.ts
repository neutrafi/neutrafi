import type { PermissionResponse } from 'expo-camera';

export interface MicPermissionLabel {
  value: string;
  allowed: boolean;
}

/** Text for the Microphone permission row on the Calibrate screen. */
export function micPermissionLabel(
  permission: Pick<PermissionResponse, 'granted' | 'canAskAgain'> | null,
): MicPermissionLabel {
  if (permission === null) return { value: 'Checking…', allowed: false };
  if (permission.granted) return { value: 'Allowed', allowed: true };
  if (permission.canAskAgain) return { value: 'Asked when you join', allowed: false };
  return { value: 'Off. Turn it on in Settings', allowed: false };
}
