/**
 * Name this phone reports to the desktop: the Android model, iPhone or iPad on
 * iOS, and Phone when the platform cannot tell. Kept within the protocol's
 * 64-character client and device name limit.
 */
import { Platform } from 'react-native';

export interface PhonePlatformInfo {
  OS?: string;
  isPad?: boolean;
  constants?: { Model?: unknown };
}

export function phoneNameFor(info: PhonePlatformInfo): string {
  try {
    if (info.OS === 'ios') return info.isPad ? 'iPad' : 'iPhone';
    if (info.OS === 'android') {
      const model = info.constants?.Model;
      if (typeof model === 'string') {
        const trimmed = model.trim();
        if (trimmed) return trimmed.slice(0, 64);
      }
    }
  } catch {
    // A platform that hides its constants still has the plain fallback.
  }
  return 'Phone';
}

export function phoneName(): string {
  return phoneNameFor(Platform as unknown as PhonePlatformInfo);
}
