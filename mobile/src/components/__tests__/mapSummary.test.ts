import { mapSummary } from '../TopDownMap'

describe('mapSummary', () => {
  test('names the point, the direction and the uncertainty in centimetres', () => {
    expect(
      mapSummary({ id: 'p1', label: 'Seat 2', xM: 1, yM: 2, status: 'current' as never }, 90, 0.12),
    ).toBe(
      'Top-down map. Current point Seat 2. Direction 90 degrees. Position uncertainty plus or minus 12 cm.',
    )
  })

  test('says so when there is no point or direction yet', () => {
    expect(mapSummary(undefined, undefined, 0.05)).toBe(
      'Top-down map. No current point. Position uncertainty plus or minus 5 cm.',
    )
  })
})
