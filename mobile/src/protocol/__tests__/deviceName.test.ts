import { phoneNameFor, type PhonePlatformInfo } from '../deviceName';

describe('phoneNameFor', () => {
  test('uses the Android model and keeps the protocol limit', () => {
    expect(phoneNameFor({ OS: 'android', constants: { Model: 'Pixel 8' } })).toBe('Pixel 8');
    expect(phoneNameFor({ OS: 'android', constants: { Model: ` ${'m'.repeat(70)} ` } })).toBe('m'.repeat(64));
  });

  test('uses iPhone or iPad on iOS', () => {
    expect(phoneNameFor({ OS: 'ios', isPad: false })).toBe('iPhone');
    expect(phoneNameFor({ OS: 'ios', isPad: true })).toBe('iPad');
  });

  test('falls back to Phone when the platform cannot tell', () => {
    expect(phoneNameFor({ OS: 'android' })).toBe('Phone');
    expect(phoneNameFor({ OS: 'android', constants: { Model: '  ' } })).toBe('Phone');
    expect(phoneNameFor({ OS: 'web' })).toBe('Phone');
    const broken: PhonePlatformInfo = { OS: 'android' };
    Object.defineProperty(broken, 'constants', {
      get() {
        throw new Error('unavailable');
      },
    });
    expect(phoneNameFor(broken)).toBe('Phone');
  });
});
