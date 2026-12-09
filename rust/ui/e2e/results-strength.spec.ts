import { expect, test } from '@playwright/test'
import { captureSpots, continueTo, startSurvey } from './survey-helpers'

test.beforeEach(async ({ page }) => {
  await page.goto('/')
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible()
  await page.getByRole('tab', { name: 'Calibrate' }).click()
  await expect(page.getByRole('heading', { name: 'Calibrate', exact: true })).toBeVisible()
})

test('shows the full results and the strength choices with their copy', async ({ page }) => {
  await startSurvey(page)
  await continueTo(page, 'Find your speakers')
  await continueTo(page, 'Set your levels')
  await page.getByRole('button', { name: 'Check level' }).click()
  await expect(page.getByTestId('level-state')).toContainText('Good')
  await continueTo(page, 'Where do you listen?')
  await continueTo(page, 'Measure')
  await captureSpots(page, 0, 5)
  await page.getByTestId('stop-here').click()

  // Results: every graph and the room facts, at the same weight per spot.
  await expect(page.getByRole('heading', { level: 1, name: 'Results' })).toBeVisible()
  await expect(page.getByTestId('results-meta')).toHaveText('5 spots · 5 included')
  await expect(page.getByText('Response at your spots')).toBeVisible()
  await expect(page.getByText('1/6 octave smoothing')).toBeVisible()
  await expect(page.getByText('Left average')).toBeVisible()
  await expect(page.getByText('Right average')).toBeVisible()
  await expect(page.getByText('Graphs show every spot the same weight.')).toBeVisible()
  await expect(page.getByText('Room modes')).toBeVisible()
  await expect(page.getByText(/Hz · [+\u2212]\d+\.\d dB/).first()).toBeVisible()
  await expect(
    page.getByText('Peaks are corrected first. Narrow dips are left alone.'),
  ).toBeVisible()
  await expect(page.getByText('RT60 (500 Hz–2 kHz)')).toBeVisible()
  await expect(page.getByText('Arrival difference')).toBeVisible()
  await expect(page.getByText(/(Left|Right) [\d.]+ ms later/)).toBeVisible()
  await expect(page.getByText('Level difference')).toBeVisible()
  await expect(page.getByText(/(Left|Right) \+\d+\.\d dB/)).toBeVisible()
  await expect(page.getByText('Mic', { exact: true })).toBeVisible()

  // Spots: unticking is the person's choice; Undo restores the average.
  await expect(page.getByText('5 of 5 included')).toBeVisible()
  await expect(page.getByTestId('spot-row-p0')).toHaveText('Spot 1 · seat')
  await expect(page.getByText('Unticked spots are left out of the average.')).toBeVisible()
  await page.getByRole('checkbox', { name: 'Include spot 4' }).uncheck()
  await expect(page.getByText('Spot 4 left out. Average updated.')).toBeVisible()
  await expect(page.getByText('4 of 5 included')).toBeVisible()
  await page.getByRole('button', { name: 'Undo' }).click()
  await expect(page.getByText('Spot 4 left out. Average updated.')).toHaveCount(0)
  await expect(page.getByText('5 of 5 included')).toBeVisible()

  await continueTo(page, 'Choose your target')
  await continueTo(page, 'Correction strength')

  // Correction strength: the three choices with their descriptions and caps.
  const strength = page.getByRole('group', { name: 'Correction strength' })
  await expect(strength.getByRole('button', { name: 'Gentle' })).toHaveAttribute(
    'aria-pressed',
    'false',
  )
  await expect(strength.getByRole('button', { name: 'Normal' })).toHaveAttribute(
    'aria-pressed',
    'true',
  )
  await expect(strength.getByText('Default')).toBeVisible()
  await expect(strength.getByText('Balanced correction for most rooms.')).toBeVisible()
  await expect(strength.getByText('Up to +1.5 dB boost, −6 dB cut')).toBeVisible()
  await expect(strength.getByText('Up to +3 dB boost, −12 dB cut')).toBeVisible()
  await expect(strength.getByText('Up to +6 dB boost, −12 dB cut')).toBeVisible()

  await strength.getByRole('button', { name: 'Strong' }).click()
  await expect(strength.getByRole('button', { name: 'Strong' })).toHaveAttribute(
    'aria-pressed',
    'true',
  )
  await expect(page.getByTestId('strength-description')).toContainText(
    'Follows the target closely and allows more boost.',
  )
  await expect(page.getByTestId('strength-description')).toContainText(
    'Up to +6 dB boost, −12 dB cut',
  )

  await expect(page.getByText('Predicted at your seat')).toBeVisible()
  await expect(page.getByTestId('design-legend').getByText('Predicted')).toBeVisible()
  await expect(page.getByTestId('design-legend').getByText('Target')).toBeVisible()
  await expect(page.getByTestId('design-legend').getByText('Measured')).toBeVisible()
  await expect(page.getByText('Correction range')).toBeVisible()
  await expect(page.getByText('Range', { exact: true })).toBeVisible()
  await expect(page.getByTestId('strength-range')).toBeVisible()
  await expect(page.locator('details[data-testid="strength-advanced"]')).toBeVisible()
  await expect(page.getByRole('button', { name: /Design correction|Redesign/ })).toBeVisible()
})
