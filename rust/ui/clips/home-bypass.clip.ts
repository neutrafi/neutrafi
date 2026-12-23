import { expect, test } from '@playwright/test'
import { clickLike, glide, openApp, record, zoomOut, zoomTo } from './record'

test('home-bypass', async ({ page }) => {
  await openApp(page)

  const mainSwitch = page.getByRole('switch', { name: 'Neutrafi' })
  const status = page.getByTestId('status-badge')
  const bypass = page.getByTestId('bypass-button')
  await expect(mainSwitch).toBeChecked()
  await expect(status).toContainText('On ·')

  await record(page, 'home-bypass', async () => {
    await page.waitForTimeout(500)
    await zoomTo(page, bypass.locator('xpath=../..'), {
      scale: 1.75,
      say: 'Neutrafi is on: you hear the Correction',
    })
    await glide(page, mainSwitch)
    await page.waitForTimeout(700)
    await expect(mainSwitch).toBeChecked()
    await expect(status).toContainText('On ·')

    await zoomTo(page, bypass, { scale: 1.75, say: 'Press and hold Hold to bypass' })
    await glide(page, bypass)
    await page.waitForTimeout(400)
    await page.mouse.down()
    await expect(status).toContainText('Bypassed')
    await expect(page.getByTestId('switch-status')).toContainText('Bypassed')
    await expect(mainSwitch).toBeChecked()
    await page.waitForTimeout(1500)
    await page.mouse.up()
    // A hold of more than 600 ms keeps the bypass, and the button says so.
    await expect(bypass).toContainText('Bypassed · press to restore')

    await zoomTo(page, bypass, { scale: 1.75, say: 'Press once more to hear the Correction' })
    await page.waitForTimeout(400)
    await clickLike(page, bypass)
    await expect(status).toContainText('On ·')
    await expect(mainSwitch).toBeChecked()
    await page.waitForTimeout(600)
    await zoomOut(page)
    await page.waitForTimeout(400)
  })
})
