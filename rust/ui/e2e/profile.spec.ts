import { expect, test, type Page } from '@playwright/test'

test.beforeEach(async ({ page }) => {
  await page.goto('/')
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible()
  await page.getByTestId('audio-start').click()
  await expect(page.getByTestId('audio-start')).toHaveCount(0)
})

/** Room profiles get the room target library; other corrections get the output's own target. */
async function useFlatProfile(page: Page): Promise<void> {
  await page.getByTestId('profile-chip').click()
  await page.getByRole('menuitemradio', { name: /^Flat/ }).click()
  await expect(page.getByTestId('profile-chip')).toContainText('Flat')
}

test('switches the active profile through the chip', async ({ page }) => {
  await page.getByTestId('profile-chip').click()
  await page.getByRole('menuitemradio', { name: /^Flat/ }).click()
  await expect(page.getByTestId('profile-chip')).toContainText('Flat')
  // The switch is the user's: no profile turns it off, not even Flat.
  await expect(page.getByTestId('status-badge')).toContainText('On · ')

  await page.getByTestId('profile-chip').click()
  await page.getByRole('menuitemradio', { name: /^Studio room/ }).click()
  await expect(page.getByTestId('profile-chip')).toContainText('Studio room')
  await expect(page.getByTestId('status-badge')).toContainText('On · ')
})

test('keeps fine-tune target values with the output', async ({ page }) => {
  await useFlatProfile(page)
  await page.getByRole('tab', { name: 'EQ' }).click()
  await page.getByRole('button', { name: 'Target', exact: true }).click()

  const bass = page.getByRole('slider', { name: 'Bass' })
  await bass.focus()
  await page.keyboard.press('End')
  await expect(page.getByText('+12.0 dB').first()).toBeVisible()

  await page.getByRole('tab', { name: 'Home' }).click()
  await expect(page.getByRole('button', { name: /bass \+12\.0 dB/ })).toBeVisible()
})

test('shows and edits another output without moving the sound', async ({ page }) => {
  const chip = page.getByTestId('profile-chip')
  await chip.click()
  await page.getByRole('menuitemradio', { name: /^HDMI/ }).click()
  await expect(chip).toContainText('HDMI')
  const notice = page.getByTestId('viewed-output-notice')
  await expect(notice).toContainText('Sound plays on Main Output.')

  await page.getByRole('tab', { name: 'EQ' }).click()
  await page.getByRole('button', { name: /add band/i }).click()
  await notice.getByRole('button', { name: 'Back to Main Output' }).click()
  await expect(notice).toHaveCount(0)
  await expect(chip).toContainText('Main Output')

  await chip.click()
  await expect(page.getByRole('menuitemradio', { name: /^Main Output/ })).toContainText('EQ Flat')
  await page.getByRole('menuitem', { name: /^Listen here: HDMI/ }).click()
  await expect(chip).toContainText('HDMI')
  await expect(notice).toHaveCount(0)
})
