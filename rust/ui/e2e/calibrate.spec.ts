import { expect, test } from '@playwright/test'

const SYNTHETIC_PARAMETRIC = `Preamp: -6.0 dB
Filter 1: ON LSC Fc 105 Hz Gain 5.5 dB Q 0.700
Filter 2: ON PK Fc 3000 Hz Gain 3.0 dB Q 1.200`

test.beforeEach(async ({ page }) => {
  await page.goto('/')
  await page.getByRole('tab', { name: 'Calibrate' }).click()
  await expect(page.getByRole('heading', { name: 'Calibrate' })).toBeVisible()
})

test('imports a synthetic ParametricEQ file and shows it in the profile chip', async ({ page }) => {
  await page.getByLabel('Model name').fill('Synthetic Import')
  await page.getByTestId('headphone-file').setInputFiles({
    name: 'synthetic-parametric.txt',
    mimeType: 'text/plain',
    buffer: Buffer.from(SYNTHETIC_PARAMETRIC),
  })

  await expect(page.getByTestId('import-preview')).toBeVisible()
  await expect(page.getByText('2 parametric bands')).toBeVisible()
  await expect(page.locator('canvas[aria-label="Imported headphone correction"]')).toBeVisible()

  await page.getByRole('button', { name: 'Save as profile' }).click()
  await expect(page.getByTestId('import-saved')).toContainText('Headphones · Synthetic Import')
  await expect(page.getByTestId('profile-chip')).toContainText('Headphones · Synthetic Import')

  await page.getByTestId('profile-chip').click()
  const menu = page.getByRole('menu', { name: 'Profiles' })
  await expect(menu).toContainText('Headphones · Synthetic Import')
  await expect(menu).toContainText('Studio room')
})

test('shows the line-numbered import error in the browser mock', async ({ page }) => {
  await page.getByLabel('Model name').fill('Broken file')
  await page.getByTestId('headphone-file').setInputFiles({
    name: 'broken.txt',
    mimeType: 'text/plain',
    buffer: Buffer.from('Filter 1: ON PK Fc nope Hz Gain 3 dB Q 1.0'),
  })

  const errors = page.getByTestId('import-errors')
  await expect(errors).toBeVisible()
  await expect(errors).toContainText('Could not import this file')
  await expect(errors).toContainText('Line 1')
  await expect(page.getByTestId('import-preview')).toHaveCount(0)
})
