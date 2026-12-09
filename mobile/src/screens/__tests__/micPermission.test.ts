import { micPermissionLabel } from '../micPermission';

describe('microphone permission label', () => {
  test('shows a checking state before the permission resolves', () => {
    expect(micPermissionLabel(null)).toEqual({ value: 'Checking…', allowed: false });
  });

  test('reports a granted microphone as allowed', () => {
    expect(micPermissionLabel({ granted: true, canAskAgain: false })).toEqual({
      value: 'Allowed',
      allowed: true,
    });
  });

  test('prompts on join while the permission can still be asked', () => {
    expect(micPermissionLabel({ granted: false, canAskAgain: true })).toEqual({
      value: 'Asked when you join',
      allowed: false,
    });
  });

  test('sends the user to Settings when the permission cannot be asked again', () => {
    expect(micPermissionLabel({ granted: false, canAskAgain: false })).toEqual({
      value: 'Off. Turn it on in Settings',
      allowed: false,
    });
  });
});
