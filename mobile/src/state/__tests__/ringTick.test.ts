import { insideNextRing, shouldTick, type TickRing } from '../ringTick';

const rings: TickRing[] = [
  { xM: 3.0, yM: 2.9, radiusM: 0.13, state: 'done' },
  { xM: 3.0, yM: 2.55, radiusM: 0.13, state: 'next' },
  { xM: 2.7, yM: 2.75, radiusM: 0.13, state: 'todo' },
];

describe('ring tick', () => {
  test('a tracked dot inside a next ring counts, other rings do not', () => {
    expect(insideNextRing({ xM: 3.05, yM: 2.6, tracking: 'ok' }, rings)).toBe(true);
    expect(insideNextRing({ xM: 3.0, yM: 2.9, tracking: 'ok' }, rings)).toBe(false);
    expect(insideNextRing({ xM: 2.7, yM: 2.75, tracking: 'ok' }, rings)).toBe(false);
    expect(insideNextRing({ xM: 3.0, yM: 2.55, tracking: 'lost' }, rings)).toBe(false);
    expect(insideNextRing(null, rings)).toBe(false);
  });

  test('ticks once on entering, never while recording', () => {
    expect(shouldTick(false, true, false)).toBe(true);
    expect(shouldTick(true, true, false)).toBe(false);
    expect(shouldTick(true, false, false)).toBe(false);
    expect(shouldTick(false, true, true)).toBe(false);
  });
});
