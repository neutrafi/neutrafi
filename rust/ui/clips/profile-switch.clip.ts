import { expect, test } from '@playwright/test'
import { clickLike, installCursor, record, zoomOut, zoomTo } from './record'

test('profile-switch', async ({ page }) => {
  await installCursor(page)
  await page.goto('/')
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible()

  await page.getByTestId('audio-start').click()
  await expect(page.getByTestId('audio-start')).toHaveCount(0)
  const chip = page.getByTestId('profile-chip')
  const status = page.getByTestId('status-badge')
  const menu = page.getByRole('menu', { name: 'Outputs and corrections' })

  await record(page, 'profile-switch', async () => {
    await page.waitForTimeout(500)
    await zoomTo(page, chip, { scale: 1.85 })
    await clickLike(page, chip)
    await expect(menu).toBeVisible()
    await page.waitForTimeout(350)
    await clickLike(page, page.getByRole('menuitemradio', { name: /^Flat/ }))
    await expect(chip).toContainText('Flat')
    await expect(status).toContainText('Correction on')
    await page.waitForTimeout(600)

    await clickLike(page, chip)
    await expect(menu).toBeVisible()
    await page.waitForTimeout(350)
    await clickLike(page, page.getByRole('menuitemradio', { name: /^Studio room/ }))
    await expect(chip).toContainText('Studio room')
    await expect(status).toContainText('Correction on')
    await page.waitForTimeout(600)
    await zoomOut(page)
    await page.waitForTimeout(400)
  })
})
