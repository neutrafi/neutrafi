import { describe, expect, it } from 'vitest'
import { micFileSha256, parseMicCalibration } from '@/lib/micFile'

const VALID = `# UMIK-1 serial 7012345, 90 degrees
# Sensitivity: -38.0 dB
20 -0.42
50 -0.28
100 -0.11
1000 0.00
20000 -1.02`

describe('parseMicCalibration', () => {
  it('parses a vendor file with header metadata', () => {
    const result = parseMicCalibration(VALID, 'umik-1_90deg.txt')
    expect(result.ok).toBe(true)
    if (!result.ok) return
    expect(result.calibration.model).toBe('UMIK-1')
    expect(result.calibration.serial).toBe('7012345')
    expect(result.calibration.orientation).toBe(90)
    expect(result.calibration.sensitivityDb).toBe(-38)
    expect(result.calibration.rangeLabel).toBe('20 Hz – 20 kHz')
    expect(result.calibration.pointCount).toBe(5)
    expect(result.calibration.points[0]).toEqual({ hz: 20, db: -0.42 })
  })

  it('reads the serial of a miniDSP file and leaves its Sens Factor out', () => {
    const text = '"Sens Factor =-1.2dB, SERNO: 7000001"\n20 -0.5\n20000 -1'
    const result = parseMicCalibration(text, '7000001_90deg.txt')
    expect(result.ok && result.calibration.serial).toBe('7000001')
    expect(result.ok && result.calibration.sensitivityDb).toBeNull()
  })

  it('supports comma and tab columns and Windows newlines', () => {
    const result = parseMicCalibration('20,-0.5\r\n100\t0.2\r\n20000,-1.1', 'mic.csv')
    expect(result.ok).toBe(true)
    if (!result.ok) return
    expect(result.calibration.pointCount).toBe(3)
    expect(result.calibration.orientation).toBeNull()
    expect(result.calibration.polarity).toBe('ambiguous')
    expect(result.calibration.model).toBe('mic')
  })

  it.each([
    '20,5\t-1,25\n1000\t0,5\n20000\t3',
    '20,5;-1,25;12,0\n1000;0,5;0\n20000;3;0',
    '20.5;-1.25\n1000;0.5\n20000;3',
    '20.5, -1.25\n1000, 0.5\n20000, 3',
  ])('reads decimal commas and semicolons as spreadsheets write them: %j', (text) => {
    const result = parseMicCalibration(text, 'mic.csv')
    expect(result.ok && result.calibration.points).toEqual([
      { hz: 20.5, db: -1.25 },
      { hz: 1000, db: 0.5 },
      { hz: 20_000, db: 3 },
    ])
  })

  it('reports a duplicate frequency with its line number', () => {
    const result = parseMicCalibration('20 -0.5\n100 0.2\n100 0.1\n200 -1', 'mic.txt')
    expect(result.ok).toBe(false)
    if (result.ok) return
    expect(result.errors).toEqual([{ line: 3, message: 'Duplicate 100 Hz.' }])
  })

  it('reports a non-monotonic frequency with its line number', () => {
    const result = parseMicCalibration('20 -0.5\n100 0.2\n50 0.1', 'mic.txt')
    expect(result.ok).toBe(false)
    if (result.ok) return
    expect(result.errors[0].line).toBe(3)
    expect(result.errors[0].message).toContain('below the previous')
  })

  it('ignores a phase column, as REW exports have', () => {
    const parsed = parseMicCalibration(
      '* Freq(Hz) SPL(dB) Phase(degrees)\n20 -1.5 12.0\n1000 0 -3\n20000 -2 40',
      'rew.txt',
    )
    expect(parsed.ok).toBe(true)
    if (!parsed.ok) return
    expect(parsed.calibration.points.map((point) => [point.hz, point.db])).toEqual([
      [20, -1.5],
      [1000, 0],
      [20000, -2],
    ])

    const tooMany = parseMicCalibration('20 -1 0 9\n1000 0 0 9', 'mic.txt')
    expect(tooMany.ok).toBe(false)
  })

  it('reports malformed data rows and fewer than two points', () => {
    const malformed = parseMicCalibration('20 -0.5\n100\n300 0.1', 'mic.txt')
    expect(malformed.ok).toBe(false)
    if (malformed.ok) return
    expect(malformed.errors.some((error) => error.line === 2)).toBe(true)

    const short = parseMicCalibration('20 -0.5', 'mic.txt')
    expect(short.ok).toBe(false)
    if (short.ok) return
    expect(short.errors[0].message).toContain('at least two points')
  })

  it('rejects a file with no Hz/dB pairs', () => {
    const result = parseMicCalibration('Just a note about a microphone', 'notes.txt')
    expect(result.ok).toBe(false)
    if (result.ok) return
    expect(result.errors[0].message).toContain('not a frequency response')
  })

  it('refuses a file marked as inverted, with the reason and what to do', () => {
    for (const header of ['# Inverted polarity', 'Response, inverted', 'Invert sign: yes']) {
      const result = parseMicCalibration(`# Model: Test mic\n${header}\n20 0\n1000 1`, 'x.txt')
      expect(result.ok).toBe(false)
      if (result.ok) return
      expect(result.errors).toHaveLength(1)
      expect(result.errors[0].line).toBe(2)
      expect(result.errors[0].message).toContain('its values are a correction')
      expect(result.errors[0].message).toContain('reverse the sign of every value')
    }
    for (const header of ['# Not inverted', 'Inverted: no', '# non-inverted response']) {
      expect(parseMicCalibration(`${header}\n20 0\n1000 1`, 'x.txt').ok).toBe(true)
    }
  })

  it('hashes the calibration text as lowercase SHA-256 hex', async () => {
    expect(await micFileSha256('abc')).toBe(
      'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad',
    )
  })
})
