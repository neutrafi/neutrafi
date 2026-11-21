import { expect, test } from '@playwright/test'
import { startDetailed, startQuick } from './survey-helpers'

test.beforeEach(async ({ page }) => {
  await page.goto('/')
  await page.getByRole('tab', { name: 'Calibrate' }).click()
  await expect(page.getByRole('heading', { name: 'Calibrate', exact: true })).toBeVisible()
})

test('New measurement offers Quick and Detailed first', async ({ page }) => {
  await page.getByRole('button', { name: 'New measurement' }).click()
  const choice = page.getByTestId('survey-mode-choice')
  await expect(choice).toBeVisible()
  await expect(choice.getByTestId('survey-mode-quick')).toContainText('3 positions')
  await expect(choice.getByTestId('survey-mode-quick')).toContainText('Recommended')
  await expect(choice.getByTestId('survey-mode-detailed')).toContainText('9 positions')
  await choice.getByRole('button', { name: /^Calibrate$/ }).click()
  await expect(page.getByRole('heading', { name: 'Calibrate', exact: true })).toBeVisible()
})

test('Quick measures three positions and ends in one review and one Apply', async ({ page }) => {
  let clicks = 2 // tab + New measurement (counted from Home, as in the audit)
  const click = async (action: () => Promise<void>) => {
    await action()
    clicks += 1
  }
  await page.getByRole('button', { name: 'New measurement' }).click()
  await click(() => page.getByTestId('survey-mode-quick').click())
  await expect(page.getByTestId('room-survey')).toHaveAttribute('data-flow', 'quick')
  await expect(page.getByTestId('survey-phases')).toBeVisible()
  // Quick hides the 11-step rail.
  await expect(page.getByTestId('survey-step-rail')).toHaveCount(0)

  await click(() => page.getByTestId('survey-primary').click()) // Setup
  await expect(page.getByRole('heading', { name: 'Microphone' })).toBeVisible()
  await click(() => page.getByTestId('survey-primary').click()) // Mic
  await expect(page.getByRole('heading', { name: 'Level & noise' })).toBeVisible()
  await click(() => page.getByRole('button', { name: 'Check level & continue' }).click())

  // Anchors and Points are skipped: straight to measuring.
  await expect(page.getByRole('heading', { name: 'Measuring' })).toBeVisible()
  for (let index = 0; index < 3; index += 1) {
    const capture = page.getByRole('button', { name: 'Capture now' })
    await expect(capture).toBeEnabled()
    await click(() => capture.click())
  }

  // Analysis, Target and Design run by themselves.
  await expect(page.getByRole('heading', { name: 'Review & apply' })).toBeVisible()
  await expect(page.getByTestId('quick-review-summary')).toBeVisible()
  await expect(page.locator('details[data-testid="quick-review-details"]')).not.toHaveAttribute(
    'open',
    '',
  )
  await expect(page.getByTestId('survey-primary')).toHaveText('Apply correction')
  await click(() => page.getByTestId('survey-primary').click())

  await expect(page.getByRole('heading', { name: 'Verify' })).toBeVisible()
  await expect(page.getByTestId('verification-outcome')).toContainText('Verified')
  await click(() => page.getByTestId('survey-primary').click())

  await expect(page.getByRole('heading', { name: 'Calibrate', exact: true })).toBeVisible()
  await expect(page.getByText('Done · verified')).toBeVisible()
  // Detailed takes 21 clicks from Home in the same mock; Quick must stay under half plus change.
  expect(clicks).toBeLessThanOrEqual(11)
  console.log(`quick clicks from Home: ${clicks}`)
})

test('Detailed shows a phase indicator and collapses the band list', async ({ page }) => {
  await startDetailed(page)
  const phases = page.getByTestId('survey-phases')
  await expect(phases).toBeVisible()
  await expect(page.getByTestId('survey-phase-setup')).toHaveAttribute('data-state', 'current')
  await expect(page.getByTestId('survey-step-rail')).toBeVisible()

  for (let step = 0; step < 4; step += 1) await page.getByTestId('survey-primary').click()
  await expect(page.getByTestId('survey-phase-measure')).toHaveAttribute('data-state', 'current')
  await page.getByRole('button', { name: 'Start capturing' }).click()
  for (let index = 0; index < 3; index += 1) {
    const capture = page.getByRole('button', { name: 'Capture now' })
    await expect(capture).toBeEnabled()
    await capture.click()
    await expect(page.getByTestId('survey-primary')).toBeEnabled()
  }
  await page.getByTestId('survey-primary').click()
  await expect(page.getByTestId('survey-phase-review')).toHaveAttribute('data-state', 'current')
  await page.getByTestId('survey-primary').click()
  await page.getByTestId('survey-primary').click()
  await page.getByRole('button', { name: /Design correction|Redesign/ }).click()
  await expect(page.getByTestId('design-room')).toBeVisible()
  await expect(page.locator('details[data-testid="design-details"]')).not.toHaveAttribute(
    'open',
    '',
  )
  await page.locator('summary', { hasText: /Details · \d+ bands/ }).click()
  await expect(page.getByTestId('design-bands')).toBeVisible()
})

test('a phone microphone is chosen in Setup and opens the shared pairing sheet', async ({
  page,
}) => {
  await startQuick(page)
  await page.getByRole('button', { name: 'My phone' }).click()
  await expect(page.getByTestId('mic-source-note')).toContainText('pair your phone')
  await page.getByTestId('survey-primary').click()
  // Mic and Level are skipped; the sheet opens where capturing starts.
  const sheet = page.getByTestId('phone-handoff-sheet')
  await expect(sheet).toBeVisible()
  await expect(page.getByTestId('phone-handoff-code')).toContainText('428')
  await sheet.getByRole('button', { name: 'Use desktop mic' }).click()
  await expect(sheet).toHaveCount(0)
})

test('Quick keeps the mode when resuming a kept draft', async ({ page }) => {
  await startQuick(page)
  await page.getByRole('button', { name: 'Exit measurement' }).click()
  await page.getByRole('button', { name: 'Keep draft & exit' }).click()
  await expect(page.getByTestId('hub-draft')).toBeVisible()
  await page.getByRole('button', { name: 'Resume' }).click()
  await expect(page.getByTestId('room-survey')).toHaveAttribute('data-flow', 'quick')
})

test('the hub is a checklist with one primary action and a matching headphone count', async ({
  page,
}) => {
  await expect(page.getByTestId('hub-next').getByRole('button')).toHaveCount(1)
  await expect(page.getByRole('list', { name: 'Calibration checklist' })).toBeVisible()
  await expect(page.getByRole('button', { name: 'Try with a demo room' })).toBeVisible()
  await expect(page.getByRole('button', { name: 'Demo room (simulated)' })).toHaveCount(0)
  await expect(page.getByTestId('hub-row-headphones')).toContainText('None yet')

  await page.getByRole('link', { name: 'Set up headphones' }).click()
  await expect(page.getByTestId('headphone-saved-item')).toHaveCount(0)
  await page.getByLabel('Model name').fill('Count Test')
  await page.getByTestId('headphone-file').setInputFiles({
    name: 'p.txt',
    mimeType: 'text/plain',
    buffer: Buffer.from('Preamp: -6.0 dB\nFilter 1: ON PK Fc 3000 Hz Gain 3.0 dB Q 1.200'),
  })
  await page.getByRole('button', { name: 'Save as profile' }).click()
  await expect(page.getByTestId('headphone-saved-item')).toHaveCount(1)
  await page.getByRole('button', { name: 'Calibrate' }).first().click()
  await expect(page.getByTestId('hub-row-headphones')).toContainText('1 saved')
})
