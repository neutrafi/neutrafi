import { expect, test, type Page } from '@playwright/test'
import { captureSpots, continueTo, startSurvey } from './survey-helpers'

// The test measures a room twice.
test.describe.configure({ timeout: 60_000 })

test.beforeEach(async ({ page }) => {
  await page.goto('/')
  await page.getByRole('tab', { name: 'Calibrate' }).click()
  await expect(page.getByRole('heading', { name: 'Calibrate', exact: true })).toBeVisible()
})

/** From Results: target, strength, listen and apply, ending on All set. */
async function applyFromResults(page: Page): Promise<void> {
  await expect(page.getByTestId('survey-primary')).toBeEnabled()
  await continueTo(page, 'Choose your target')
  await continueTo(page, 'Correction strength')
  await page.getByRole('button', { name: 'Design correction' }).click()
  await expect(page.getByRole('button', { name: 'Redesign' })).toBeVisible()
  await continueTo(page, 'Listen')
  await continueTo(page, 'Apply')
  await expect(page.getByTestId('verification-outcome')).toContainText('Verified')
  await continueTo(page, 'All set')
}

/** The room profiles named Studio room in the profile menu. */
async function studioRoomProfiles(page: Page): Promise<number> {
  await page.getByTestId('profile-chip').click()
  const count = await page.getByRole('menuitemradio', { name: /^Studio room/ }).count()
  await page.keyboard.press('Escape')
  return count
}

test('refines a saved survey into the same room profile', async ({ page }) => {
  await startSurvey(page)
  await continueTo(page, 'Find your speakers')
  await continueTo(page, 'Set your levels')
  await page.getByTestId('level-next').click()
  await expect(page.getByTestId('level-result')).toHaveAttribute('data-case', 'good')
  await continueTo(page, 'Where do you listen?')
  await continueTo(page, 'Measure')
  // The browser analysis mock settles after six spots.
  await captureSpots(page, 0, 6)
  await continueTo(page, 'Results')
  await applyFromResults(page)
  await expect(page.getByTestId('all-set-refine')).toBeVisible()
  await page.getByTestId('survey-primary').click()

  await expect(page.getByRole('heading', { name: 'Calibrate', exact: true })).toBeVisible()
  const profilesBefore = await studioRoomProfiles(page)
  await page.getByTestId('hub-refine').click()

  // Refine opens at Measure with the kept spots: setup and speakers are kept.
  await expect(page.getByRole('heading', { level: 1, name: 'Measure', exact: true })).toBeVisible()
  await expect(page.getByText('Refine · 6 spots kept', { exact: true })).toBeVisible()
  await expect(page.getByTestId('measure-status')).toContainText(
    'Your 6 spots are kept. Add as many as you like.',
  )
  await page.getByTestId('capture-now').click()
  await expect(page.getByTestId('settled-notice')).toContainText('Results have settled')
  await continueTo(page, 'Results')
  await expect(page.getByText('7 spots · 7 included', { exact: true })).toBeVisible()
  await applyFromResults(page)
  // Refine on All set reopens the refined survey with all seven spots.
  await page.getByTestId('all-set-refine').click()
  await expect(page.getByText('Refine · 7 spots kept', { exact: true })).toBeVisible()
  await page.getByRole('button', { name: 'Exit measurement' }).click()
  await page.getByRole('button', { name: 'Discard and exit' }).click()

  await expect(page.getByRole('heading', { name: 'Calibrate', exact: true })).toBeVisible()
  await expect(page.getByTestId('hub-room')).toContainText('Verified')
  await expect(page.getByTestId('hub-refine')).toBeVisible()
  await expect(page.getByTestId('hub-draft')).toHaveCount(0)
  // The refine replaced the profile in place instead of adding a second one.
  expect(await studioRoomProfiles(page)).toBe(profilesBefore)
})
