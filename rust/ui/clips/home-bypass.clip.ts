import { expect, test } from '@playwright/test'
import { glide, installCursor, record, zoomOut, zoomTo } from './record'

test('home-bypass', async ({ page }) => {
  await installCursor(page)
  await page.goto('/')
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible()

  // Freeze timers while the pointer is held so the 600 ms latch cannot fire
  // and turn the hold into a latched bypass (same approach as shell.spec.ts).
  await page.clock.install()
  await page.reload()
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible()
  await page.clock.pauseAt(new Date(Date.now() + 1_000))
  await page.getByTestId('audio-start').click()
  await expect(page.getByTestId('audio-start')).toHaveCount(0)

  const correction = page.getByRole('switch', { name: 'Correction' })
  const status = page.getByTestId('status-badge')
  const bypass = page.getByTestId('bypass-button')
  await expect(correction).toBeChecked()
  await expect(status).toContainText('Correction on')

  await record(page, 'home-bypass', async () => {
    await page.waitForTimeout(500)
    await zoomTo(page, bypass.locator('xpath=../..'), { scale: 1.75 })
    await glide(page, correction)
    await page.waitForTimeout(700)
    await expect(correction).toBeChecked()
    await expect(status).toContainText('Correction on')

    await glide(page, bypass)
    await page.waitForTimeout(400)
    await page.mouse.down()
    await expect(status).toContainText('Bypassed')
    await expect(page.getByTestId('correction-status')).toContainText('Bypassed')
    await expect(correction).toBeChecked()
    await page.waitForTimeout(1600)
    await expect(status).toContainText('Bypassed')
    await page.mouse.up()
    await page.waitForTimeout(300)
    await expect(status).toContainText('Correction on')
    await expect(correction).toBeChecked()
    await page.waitForTimeout(600)
    await zoomOut(page)
    await page.waitForTimeout(400)
  })
})
