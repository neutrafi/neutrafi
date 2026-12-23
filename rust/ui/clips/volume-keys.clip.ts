import { expect, test } from '@playwright/test'
import { clickLike, openApp, record, zoomOut, zoomTo } from './record'

test('volume-keys', async ({ page }) => {
  await openApp(page, 'Settings')
  const general = page.getByRole('button', { name: 'General', exact: true })
  const takeOver = page.getByTestId('volume-keys-take-over')
  await expect(general).toBeVisible()

  await record(page, 'volume-keys', async () => {
    await page.waitForTimeout(400)
    await clickLike(page, general)
    await expect(takeOver).toBeVisible()
    await zoomTo(page, takeOver, { scale: 1.6, say: 'Neutrafi takes over all volume keys' })
    await page.waitForTimeout(500)
    await clickLike(page, takeOver)
    // The row now names the larger permission and lists the steps.
    const steps = page.getByText(/control your whole Mac/)
    await expect(steps).toBeVisible()
    await page.waitForTimeout(500)
    await zoomTo(page, steps.locator('xpath=preceding-sibling::ol'), {
      scale: 1.45,
      say: 'Follow the steps in System Settings',
    })
    await page.waitForTimeout(1800)
    await zoomOut(page)
    await page.waitForTimeout(400)
  })
})
