import { resolveTransport } from '../../config';

describe('resolveTransport', () => {
  test('real transport is the default when the native module is present', () => {
    expect(resolveTransport(undefined, true)).toEqual({ mode: 'pinned', real: true });
    expect(resolveTransport('pinned', true)).toEqual({ mode: 'pinned', real: true });
  });

  test('mock forces the demo only even with the native module', () => {
    expect(resolveTransport('mock', true)).toEqual({ mode: 'mock', real: false });
    expect(resolveTransport(' MOCK ', true)).toEqual({ mode: 'mock', real: false });
  });

  test('without the native module the build can only show the demo', () => {
    expect(resolveTransport(undefined, false)).toEqual({ mode: 'pinned', real: false });
    expect(resolveTransport('pinned', false)).toEqual({ mode: 'pinned', real: false });
  });
});
