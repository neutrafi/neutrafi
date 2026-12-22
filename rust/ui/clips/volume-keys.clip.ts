import { expect, test } from '@playwright/test'
import { clickLike, installCursor, record, zoomOut, zoomTo } from './record'

test('volume-keys', async ({ page }) => {
  await installCursor(page)
  await page.goto('/')
  await page.getByRole('tab', { name: 'Settings' }).click()
  const general = page.getByRole('button', { name: 'General', exact: true })
  const takeOver = page.getByTestId('volume-keys-take-over')
  await expect(general).toBeVisible()

  await record(page, 'volume-keys', async () => {
    await page.waitForTimeout(400)
    await clickLike(page, general)
    await expect(takeOver).toBeVisible()
    await zoomTo(page, takeOver, { scale: 1.6 })
    await page.waitForTimeout(500)
    await clickLike(page, takeOver)
    // The row now names the larger permission and lists the steps.
    const steps = page.getByText(/control your whole Mac/)
    await expect(steps).toBeVisible()
    await page.waitForTimeout(500)
    await zoomTo(page, steps, { scale: 1.45 })
    await page.waitForTimeout(1800)
    await zoomOut(page)
    await page.waitForTimeout(400)
  })
})
