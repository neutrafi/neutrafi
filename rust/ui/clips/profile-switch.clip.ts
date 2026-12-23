import { expect, test } from '@playwright/test'
import { clickLike, openApp, record, zoomOut, zoomTo } from './record'

test('profile-switch', async ({ page }) => {
  await openApp(page)
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible()

  const chip = page.getByTestId('profile-chip')
  const status = page.getByTestId('status-badge')
  const menu = page.getByRole('menu', { name: 'Outputs and corrections' })

  await record(page, 'profile-switch', async () => {
    await page.waitForTimeout(500)
    await zoomTo(page, chip, { scale: 1.85, say: 'Open the menu in the top bar' })
    await clickLike(page, chip)
    await expect(menu).toBeVisible()
    await page.waitForTimeout(350)
    const flat = page.getByRole('menuitemradio', { name: /^Flat/ })
    await zoomTo(page, flat, { scale: 1.6, say: 'Choose a Profile' })
    await clickLike(page, flat)
    await expect(chip).toContainText('Flat')
    await expect(status).toContainText('On ·')
    await page.waitForTimeout(600)

    await zoomTo(page, chip, { scale: 1.6, say: 'Switch back at any time' })
    await clickLike(page, chip)
    await expect(menu).toBeVisible()
    await page.waitForTimeout(350)
    const room = page.getByRole('menuitemradio', { name: /^Studio room/ })
    await zoomTo(page, room, { scale: 1.6 })
    await clickLike(page, room)
    await expect(chip).toContainText('Studio room')
    await expect(status).toContainText('On ·')
    await page.waitForTimeout(600)
    await zoomOut(page)
    await page.waitForTimeout(400)
  })
})
