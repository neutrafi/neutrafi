import {
  angleToVolume,
  applyKnobDrag,
  clampVolume,
  formatVolume,
  MAX_VOLUME,
  MIN_VOLUME,
  quantizeVolume,
  stepVolume,
  volumeToAngle,
} from '../knob';

describe('master volume knob math', () => {
  test('clamps to 0..100 and tolerates non-finite values', () => {
    expect(clampVolume(-5)).toBe(MIN_VOLUME);
    expect(clampVolume(105)).toBe(MAX_VOLUME);
    expect(clampVolume(Number.NaN)).toBe(MIN_VOLUME);
    expect(clampVolume(68.4)).toBe(68.4);
  });

  test('maps 0..100 to the 135°..405° arc', () => {
    expect(volumeToAngle(0)).toBe(135);
    expect(volumeToAngle(50)).toBe(270);
    expect(volumeToAngle(100)).toBe(405);
    expect(volumeToAngle(150)).toBe(405);
  });

  test('maps the arc back to volume, including wrapped angles', () => {
    expect(angleToVolume(135)).toBe(0);
    expect(angleToVolume(270)).toBe(50);
    expect(angleToVolume(405)).toBe(100);
    expect(angleToVolume(45)).toBe(100);
    expect(angleToVolume(0)).toBeCloseTo(83.333, 2);
    expect(angleToVolume(90)).toBe(100);
  });

  test('vertical drag moves 100 % over 200 points', () => {
    expect(applyKnobDrag(50, 0)).toBe(50);
    expect(applyKnobDrag(50, -100)).toBe(100);
    expect(applyKnobDrag(50, 100)).toBe(0);
    expect(applyKnobDrag(90, -100)).toBe(100);
    expect(applyKnobDrag(10, 100)).toBe(0);
  });

  test('quantizes to one percent and formats the readout', () => {
    expect(quantizeVolume(68.4)).toBe(68);
    expect(quantizeVolume(68.6)).toBe(69);
    expect(quantizeVolume(105)).toBe(100);
    expect(formatVolume(68.4)).toBe('68');
    expect(stepVolume(99, 5)).toBe(100);
    expect(stepVolume(1, -5)).toBe(0);
  });
});
