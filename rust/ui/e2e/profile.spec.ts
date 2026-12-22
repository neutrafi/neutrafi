import { expect, test, type Page } from '@playwright/test'

test.beforeEach(async ({ page }) => {
  await page.goto('/')
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible()
  await page.getByTestId('audio-start').click()
  await expect(page.getByTestId('audio-start')).toHaveCount(0)
})

/** Room profiles get the room target library; the legacy target view stays on other profiles. */
async function useFlatProfile(page: Page): Promise<void> {
  await page.getByTestId('profile-chip').click()
  await page.getByRole('menuitemradio', { name: /Flat/ }).click()
  await expect(page.getByTestId('profile-chip')).toContainText('Flat')
}

test('switches the active profile through the chip', async ({ page }) => {
  await page.getByTestId('profile-chip').click()
  await page.getByRole('menuitemradio', { name: /Flat/ }).click()
  await expect(page.getByTestId('profile-chip')).toContainText('Flat')
  // The switch is the user's: no profile turns it off, not even Flat.
  await expect(page.getByTestId('status-badge')).toContainText('Correction on')

  await page.getByTestId('profile-chip').click()
  await page.getByRole('menuitemradio', { name: /Studio room/ }).click()
  await expect(page.getByTestId('profile-chip')).toContainText('Studio room')
  await expect(page.getByTestId('status-badge')).toContainText('Correction on')
})

test('saves fine-tune target values to the active profile', async ({ page }) => {
  await useFlatProfile(page)
  await page.getByRole('tab', { name: 'EQ' }).click()
  await page.getByRole('button', { name: 'Target', exact: true }).click()

  const bass = page.getByRole('slider', { name: 'Bass' })
  await bass.focus()
  await page.keyboard.press('End')
  await expect(page.getByText('+12.0 dB').first()).toBeVisible()

  const save = page.getByRole('button', { name: 'Save to profile' })
  await expect(save).toBeEnabled()
  await save.click()
  await expect(page.getByText('Saved to Flat.')).toBeVisible()

  await page.getByRole('tab', { name: 'Home' }).click()
  await expect(page.getByText('+12.0 dB')).toBeVisible()
})
