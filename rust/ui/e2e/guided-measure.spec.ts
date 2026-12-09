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
  await expect(page.getByLabel('Output channels')).toHaveValue('0')
  await expect(page.getByRole('option', { name: '1/2' })).toBeAttached()

  await expect(page.getByRole('radiogroup', { name: 'Measurement input device' })).toBeVisible()
  // Volt 2 exposes two channels, so the mock capture uses a loopback reference.
  await page.getByRole('radio', { name: /Volt 2/ }).click()
  await continueTo(page, 'Find your speakers')
  await continueTo(page, 'Set your levels')

  await page.getByTestId('check-level').click()
  await expect(page.getByTestId('level-state')).toContainText('Good')
  await expect(page.getByTestId('level-guidance')).toContainText('Pass')
  await continueTo(page, 'Where do you listen?')
  await continueTo(page, 'Measure')

  for (let point = 1; point <= 5; point += 1) {
    const capture = page.getByTestId('capture-now')
    await expect(capture).toBeEnabled()
    await capture.click()
    // One position is measured left, then right; the point completes after both.
    await expect(page.getByText(`Point ${point} R accepted`)).toBeVisible()
    await expect(page.getByTestId(`point-p${point - 1}-left`)).toContainText('✓')
    await expect(page.getByTestId(`point-p${point - 1}-right`)).toContainText('✓')
  }
  // Every position exposes a per-channel retry.
  await expect(page.getByRole('button', { name: 'Retry point 1 L' })).toBeEnabled()
  await expect(page.getByRole('button', { name: 'Retry point 1 R' })).toBeEnabled()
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
  await page.getByTestId('survey-primary').click()
  await expect(page.getByTestId('verification-measured')).toBeVisible()
  await expect(page.getByTestId('verification-channels')).toBeVisible()
  await expect(page.getByTestId('verification-measured')).toContainText(
    'Correction stayed on during this sweep',
  )
  await expect(page.getByTestId('verification-outcome')).toContainText(/Verified|Marginal/)
  await page.getByTestId('survey-primary').click()

  await expect(page.getByRole('heading', { name: 'Calibrate', exact: true })).toBeVisible()
  await expect(page.getByTestId('profile-chip')).toContainText('Studio room')
})

test('resumes a measurement with restored recordings', async ({ page }) => {
  await startSurvey(page)
  await continueTo(page, 'Find your speakers')
  await continueTo(page, 'Set your levels')
  await page.getByTestId('check-level').click()
  await expect(page.getByTestId('level-state')).toContainText('Good')
  await continueTo(page, 'Where do you listen?')
  await continueTo(page, 'Measure')
  await page.getByTestId('capture-now').click()
  await expect(page.getByText('Point 1 R accepted')).toBeVisible()
  await page.reload()
  await expect(page.getByRole('heading', { level: 1, name: 'Measure' })).toBeVisible()
  await expect(page.getByTestId('point-p0-left')).toContainText('✓')
  await expect(page.getByTestId('point-p0-right')).toContainText('✓')
  await expect(page.getByText('restored', { exact: true })).toBeVisible()
})

test('a too-quiet level check explains the fix and blocks the measurement', async ({ page }) => {
  await startSurvey(page)
  await continueTo(page, 'Find your speakers')
  await continueTo(page, 'Set your levels')

  await page.getByRole('button', { name: 'Too quiet' }).click()
  await page.getByTestId('check-level').click()
  await expect(page.getByTestId('level-state')).toContainText('Too quiet')
  await expect(page.getByTestId('level-guidance')).toContainText('Too quiet')
  await expect(page.getByTestId('level-guidance')).toContainText('raise the interface gain')
  await expect(page.getByTestId('survey-primary')).toBeDisabled()
})

test('cancelling a sweep reports it honestly and allows a retry', async ({ page }) => {
  await startSurvey(page)
  await continueTo(page, 'Find your speakers')
  await continueTo(page, 'Set your levels')
  await continueTo(page, 'Where do you listen?')
  await continueTo(page, 'Measure')

  await page.getByTestId('capture-now').click()
  await expect(page.getByTestId('stop-sweep')).toBeEnabled()
  await page.getByTestId('stop-sweep').click()
  await expect(page.getByRole('alert')).toContainText('Measurement cancelled')
  await expect(page.getByTestId('position-list')).toContainText('pending')

  // The cancelled sweep stored nothing; the same position can be retried.
  await page.getByTestId('capture-now').click()
  await expect(page.getByText('Point 1 R accepted')).toBeVisible()
  await expect(page.getByTestId('position-list')).toContainText('captured')
})
