import { expect, test } from '@playwright/test'
import { clickLike, glide, installCursor, record, zoomOut, zoomTo } from './record'

test('hardware-check', async ({ page }) => {
  await installCursor(page)
  await page.goto('/settings')
  await expect(page.getByRole('heading', { name: 'Settings' })).toBeVisible()

  const nav = page.getByRole('button', { name: 'Diagnostics' })
  const card = page.getByTestId('hardware-check')
  const devices = card.getByRole('button', { name: 'Run' }).first()

  await record(page, 'hardware-check', async () => {
    await page.waitForTimeout(400)
    await zoomTo(page, nav, { scale: 1.9 })
    await clickLike(page, nav)
    await expect(page.getByRole('heading', { name: 'Hardware check' })).toBeVisible()
    await page.waitForTimeout(300)
    await zoomOut(page)

    const dropouts = page
      .getByRole('heading', { name: 'Dropouts since launch' })
      .locator('xpath=../..')
    await zoomTo(page, dropouts, { scale: 1.5, ms: 600 })
    await glide(page, dropouts)
    await page.waitForTimeout(500)
    await zoomOut(page, 550)

    await zoomTo(page, devices, { scale: 1.9, ms: 550 })
    await clickLike(page, devices)
    await expect(card.getByRole('list', { name: 'Devices found' })).toBeVisible()
    await page.waitForTimeout(300)
    await zoomOut(page, 550)
    await page.waitForTimeout(300)
  })
})
