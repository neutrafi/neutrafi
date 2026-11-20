import { expect, test } from '@playwright/test'

test.beforeEach(async ({ page }) => {
  await page.goto('/')
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible()
  await page.getByRole('tab', { name: 'Calibrate' }).click()
  await expect(page.getByRole('heading', { name: 'Calibrate', exact: true })).toBeVisible()
})

async function continueTo(page: import('@playwright/test').Page, heading: string): Promise<void> {
  await page.getByTestId('survey-primary').click()
  await expect(page.getByRole('heading', { level: 1, name: heading })).toBeVisible()
}

test('guides a live measurement from permission to a measured verification', async ({ page }) => {
  await page.getByRole('button', { name: 'New survey' }).click()
  await expect(page.getByTestId('room-survey')).toBeVisible()

  // Permission and device discovery are resolved before Setup can continue.
  await expect(page.getByTestId('permission-status')).toContainText(
    'Neutrafi can use the microphone',
  )
  await expect(page.getByTestId('survey-primary')).toBeEnabled()
  await expect(page.getByLabel('Output channels')).toHaveValue('0')
  await expect(page.getByRole('option', { name: '1/2' })).toBeAttached()

  await continueTo(page, 'Microphone')
  await expect(page.getByRole('radiogroup', { name: 'Measurement input device' })).toBeVisible()
  // Volt 2 exposes two channels, so the mock capture uses a loopback reference.
  await page.getByRole('radio', { name: /Volt 2/ }).click()
  await continueTo(page, 'Level & noise')

  await page.getByTestId('check-level').click()
  await expect(page.getByTestId('level-state')).toContainText('Good')
  await expect(page.getByTestId('level-guidance')).toContainText('Pass')
  await continueTo(page, 'Reference points')
  await continueTo(page, 'Sample points')
  await page.getByRole('button', { name: 'Start capturing' }).click()

  for (let point = 1; point <= 3; point += 1) {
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
  await expect(page.getByTestId('survey-primary')).toHaveText('Finish with 3 points')
  await page.getByTestId('survey-primary').click()

  await expect(page.getByRole('heading', { name: 'Analysis' })).toBeVisible()
  await expect(page.getByTestId('room-analysis')).toBeVisible()
  await continueTo(page, 'Target')
  await continueTo(page, 'Design')

  await page.getByRole('button', { name: /Design correction|Redesign/ }).click()
  await expect(page.getByTestId('design-room')).toBeVisible()
  await expect(page.getByTestId('design-channels')).toBeVisible()
  await expect(page.getByTestId('design-channels')).toContainText('Left')
  await expect(page.getByTestId('design-channels')).toContainText('Right')
  await page.getByTestId('survey-primary').click()

  await expect(page.getByRole('heading', { name: 'Apply' })).toBeVisible()
  await page.getByTestId('survey-primary').click()

  await expect(page.getByRole('heading', { name: 'Verify' })).toBeVisible()
  await expect(page.getByTestId('verification-measured')).toBeVisible()
  await expect(page.getByTestId('verification-channels')).toBeVisible()
  await expect(page.getByTestId('verification-measured')).toContainText(
    'Live processing stayed on during this sweep',
  )
  await expect(page.getByTestId('verification-outcome')).toContainText(/Verified|Marginal/)
  await page.getByTestId('survey-primary').click()

  await expect(page.getByRole('heading', { name: 'Calibrate', exact: true })).toBeVisible()
  await expect(page.getByTestId('profile-chip')).toContainText('Studio room')
})

test('resumes a survey with restored recordings', async ({ page }) => {
  await page.getByRole('button', { name: 'New survey' }).click()
  await continueTo(page, 'Microphone')
  await continueTo(page, 'Level & noise')
  await page.getByTestId('check-level').click()
  await expect(page.getByTestId('level-state')).toContainText('Good')
  await continueTo(page, 'Reference points')
  await continueTo(page, 'Sample points')
  await page.getByRole('button', { name: 'Start capturing' }).click()
  await page.getByTestId('capture-now').click()
  await expect(page.getByText('Point 1 R accepted')).toBeVisible()
  await page.reload()
  await expect(page.getByRole('heading', { name: 'Measuring' })).toBeVisible()
  await expect(page.getByTestId('point-p0-left')).toContainText('✓')
  await expect(page.getByTestId('point-p0-right')).toContainText('✓')
  await expect(page.getByText('restored', { exact: true })).toBeVisible()
})

test('a too-quiet level check explains the fix and blocks the survey', async ({ page }) => {
  await page.getByRole('button', { name: 'New survey' }).click()
  await continueTo(page, 'Microphone')
  await continueTo(page, 'Level & noise')

  await page.getByRole('button', { name: 'Too quiet' }).click()
  await page.getByTestId('check-level').click()
  await expect(page.getByTestId('level-state')).toContainText('Too quiet')
  await expect(page.getByTestId('level-guidance')).toContainText('Too quiet')
  await expect(page.getByTestId('level-guidance')).toContainText('raise the interface gain')
  await expect(page.getByTestId('survey-primary')).toBeDisabled()
})

test('cancelling a sweep reports it honestly and allows a retry', async ({ page }) => {
  await page.getByRole('button', { name: 'New survey' }).click()
  await continueTo(page, 'Microphone')
  await continueTo(page, 'Level & noise')
  await continueTo(page, 'Reference points')
  await continueTo(page, 'Sample points')
  await page.getByRole('button', { name: 'Start capturing' }).click()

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
