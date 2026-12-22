import { fileURLToPath } from 'node:url'
import { expect, test } from '@playwright/test'
import { clickLike, installCursor, record, typeLike, zoomOut, zoomTo } from './record'

const fixture = fileURLToPath(new URL('./fixtures/autoeq-parametric.txt', import.meta.url))

test('headphone-import', async ({ page }) => {
  await installCursor(page)
  await page.goto('/')
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible()
  await page.getByRole('tab', { name: 'Calibrate' }).click()
  await expect(page.getByRole('heading', { name: 'Calibrate', exact: true })).toBeVisible()
  await page.getByTestId('hub-tile-headphones').getByRole('link').click()
  await expect(page.getByRole('heading', { level: 1, name: 'Headphones' })).toBeVisible()

  const modelInput = page.getByLabel('Model name')
  const save = page.getByRole('button', { name: 'Save as profile' })
  const chip = page.getByTestId('profile-chip')
  const menu = page.getByRole('menu', { name: 'Outputs and corrections' })

  await record(page, 'headphone-import', async () => {
    await page.waitForTimeout(400)
    const formRow = page.getByTestId('import-headphone-button').locator('xpath=..')
    await zoomTo(page, formRow, { scale: 1.8 })
    await clickLike(page, modelInput)
    await page.waitForTimeout(250)
    await typeLike(modelInput, 'HD 600 Studio')
    await expect(modelInput).toHaveValue('HD 600 Studio')
    await page.waitForTimeout(300)

    await page.getByTestId('headphone-file').setInputFiles(fixture)
    await expect(page.getByTestId('import-preview')).toBeVisible()
    await expect(page.getByText('2 parametric bands')).toBeVisible()
    await expect(page.locator('canvas[aria-label="Imported headphone correction"]')).toBeVisible()
    await page.waitForTimeout(300)
    await zoomOut(page)

    await zoomTo(page, page.getByTestId('import-preview'), { scale: 1.8 })
    await clickLike(page, save)
    await expect(page.getByTestId('import-saved')).toContainText('Headphones · HD 600 Studio')
    await expect(chip).toContainText('Headphones · HD 600 Studio')
    await page.waitForTimeout(350)
    await zoomOut(page)

    await zoomTo(page, chip, { scale: 1.9 })
    await clickLike(page, chip)
    await expect(menu).toBeVisible()
    await expect(menu).toContainText('Headphones · HD 600 Studio')
    await expect(menu).toContainText('Studio room')
    await page.waitForTimeout(450)
    await zoomOut(page)
    await page.waitForTimeout(250)
  })
})
