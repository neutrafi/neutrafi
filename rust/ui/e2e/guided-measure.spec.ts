import { expect, test } from '@playwright/test'
import { continueTo, startSurvey } from './survey-helpers'

test.beforeEach(async ({ page }) => {
  await page.goto('/')
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible()
  await page.getByRole('tab', { name: 'Calibrate' }).click()
  await expect(page.getByRole('heading', { name: 'Calibrate', exact: true })).toBeVisible()
})

test('guides a live measurement from permission to a measured verification', async ({ page }) => {
  await startSurvey(page)
  await expect(page.getByTestId('room-survey')).toBeVisible()

  // Permission and device discovery are resolved before Setup can continue.
  await expect(page.getByTestId('permission-status')).toContainText(
    'Neutrafi can use the microphone',
  )
  await expect(page.getByTestId('survey-primary')).toBeEnabled()
  await page.getByTestId('setup-change').click()
  const sheet = page.getByTestId('change-setup-sheet')
  await expect(sheet.getByLabel('Speakers')).toHaveValue('0')
  await expect(sheet.getByRole('option', { name: 'Outputs 1 and 2' })).toBeAttached()

  await expect(sheet.getByRole('radiogroup', { name: 'Measurement microphone' })).toBeVisible()
  // Volt 2 exposes two channels, so the mock capture uses a loopback reference.
  await sheet.getByRole('radio', { name: /Volt 2/ }).click()
  await sheet.getByRole('button', { name: 'Done' }).click()
  await continueTo(page, 'Find your speakers')
  await continueTo(page, 'Set your levels')

  // Volt 2 is an interface input, so the mic gain prompt comes before the test.
  await page.getByTestId('level-next').click()
  await expect(page.getByTestId('level-prompt')).toHaveAttribute('data-prompt', 'gain')
  await page.getByTestId('check-level').click()
  await page.getByTestId('level-next').click()
  await expect(page.getByTestId('level-result')).toHaveAttribute('data-case', 'good')
  await continueTo(page, 'Where do you listen?')
  await continueTo(page, 'Measure')

  for (let point = 1; point <= 5; point += 1) {
    const capture = page.getByTestId('capture-now')
    await expect(capture).toBeEnabled()
    await capture.click()
    // One position is measured left, then right; the spot counts after both.
    await expect(page.getByTestId('channel-left')).toBeVisible()
    await expect(page.getByTestId('spots-measured')).toHaveText(String(point))
  }
  // Browser mode has no live locating: the spots are numbered and captured on tap.
  await expect(
    page.getByText('Live locating is off, so the map does not show the microphone.'),
  ).toBeVisible()
  await page.getByTestId('stop-here').click()

  await expect(page.getByRole('heading', { level: 1, name: 'Results' })).toBeVisible()
  await expect(page.getByTestId('room-analysis')).toBeVisible()
  await continueTo(page, 'Choose your target')
  await continueTo(page, 'Correction strength')

  await page.getByRole('button', { name: /Design correction|Redesign/ }).click()
  await expect(page.getByTestId('design-room')).toBeVisible()
  await expect(page.getByTestId('design-channels')).toBeVisible()
  await expect(page.getByTestId('design-channels')).toContainText('Left')
  await expect(page.getByTestId('design-channels')).toContainText('Right')
  await continueTo(page, 'Listen')
  await continueTo(page, 'Apply')
  await expect(page.getByTestId('verification-measured')).toBeVisible()
  await expect(page.getByTestId('verification-channels')).toBeVisible()
  await expect(page.getByTestId('verification-measured')).toContainText(
    'Both were measured at the seat just now.',
  )
  await expect(page.getByTestId('verification-outcome')).toContainText(/Verified|Marginal/)
  await continueTo(page, 'All set')
  await page.getByTestId('survey-primary').click()

  await expect(page.getByRole('heading', { name: 'Calibrate', exact: true })).toBeVisible()
  await expect(page.getByTestId('profile-chip')).toContainText('Studio room')
})

test('resumes a measurement with restored recordings', async ({ page }) => {
  await startSurvey(page)
  await continueTo(page, 'Find your speakers')
  await continueTo(page, 'Set your levels')
  await page.getByTestId('level-next').click()
  await expect(page.getByTestId('level-result')).toHaveAttribute('data-case', 'good')
  await continueTo(page, 'Where do you listen?')
  await continueTo(page, 'Measure')
  await page.getByTestId('capture-now').click()
  await expect(page.getByTestId('spots-measured')).toHaveText('1')
  await page.reload()
  await expect(page.getByRole('heading', { level: 1, name: 'Measure' })).toBeVisible()
  await expect(page.getByTestId('spots-measured')).toHaveText('1')
  await expect(page.getByTestId('measure-status')).toContainText('Go to spot 2')
})

test('a too-quiet level check explains the fix and blocks the measurement', async ({ page }) => {
  await startSurvey(page)
  await continueTo(page, 'Find your speakers')
  await continueTo(page, 'Set your levels')

  await page.getByRole('button', { name: 'Too quiet' }).click()
  await page.getByTestId('level-next').click()
  await expect(page.getByTestId('level-result')).toHaveAttribute('data-case', 'quietFixed')
  await expect(page.getByTestId('level-result')).toContainText('Turn the speakers up a little')
  await expect(page.getByTestId('survey-primary')).toBeDisabled()
})

test('cancelling a sweep reports it honestly and allows a retry', async ({ page }) => {
  await startSurvey(page)
  await continueTo(page, 'Find your speakers')
  await continueTo(page, 'Set your levels')
  await page.getByTestId('level-next').click()
  await expect(page.getByTestId('level-result')).toHaveAttribute('data-case', 'good')
  await continueTo(page, 'Where do you listen?')
  await continueTo(page, 'Measure')

  await page.getByTestId('capture-now').click()
  await expect(page.getByTestId('stop-sweep')).toBeEnabled()
  await page.getByTestId('stop-sweep').click()
  await expect(page.getByRole('alert')).toContainText('Measurement cancelled')
  await expect(page.getByTestId('spots-measured')).toHaveText('0')
  await expect(page.getByTestId('measure-status')).toContainText('Go to spot 1')

  // The cancelled sweep stored nothing; the same position can be retried.
  await page.getByTestId('capture-now').click()
  await expect(page.getByTestId('spots-measured')).toHaveText('1')
})
