import { expect, test } from '@playwright/test'
import { clickLike, glide, openApp, record, zoomOut, zoomTo } from './record'

test('hardware-check', async ({ page }) => {
  await openApp(page, 'Settings')
  await expect(page.getByRole('heading', { name: 'Settings' })).toBeVisible()

  const nav = page.getByRole('button', { name: 'Diagnostics' })
  const card = page.getByTestId('hardware-check')
  const devices = card.getByRole('button', { name: 'Run' }).first()

  await record(page, 'hardware-check', async () => {
    await page.waitForTimeout(400)
    await zoomTo(page, nav, { scale: 1.9, say: 'Open Diagnostics' })
    await clickLike(page, nav)
    await expect(page.getByRole('heading', { name: 'Hardware check' })).toBeVisible()
    await page.waitForTimeout(300)
    await zoomOut(page)

    const dropouts = page
      .getByRole('heading', { name: 'Dropouts since launch' })
      .locator('xpath=../..')
    await zoomTo(page, dropouts, { scale: 1.5, say: 'Read the dropout counts' })
    await glide(page, dropouts)
    await page.waitForTimeout(500)

    await zoomTo(page, devices, { scale: 1.9, say: 'Press Run on Devices' })
    await clickLike(page, devices)
    await expect(card.getByRole('list', { name: 'Devices found' })).toBeVisible()
    await page.waitForTimeout(300)
    await zoomOut(page)
    await page.waitForTimeout(300)
  })
})
