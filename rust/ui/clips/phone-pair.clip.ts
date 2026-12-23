import { expect, test } from '@playwright/test'
import { clickLike, glide, openApp, record, zoomOut, zoomTo } from './record'

test('phone-pair', async ({ page }) => {
  await openApp(page, 'Settings')
  await expect(page.getByRole('heading', { name: 'Settings' })).toBeVisible()
  await page.getByRole('button', { name: 'Remote devices' }).click()
  await expect(page.getByTestId('settings-remote')).toBeVisible()
  await expect(page.getByText('Remote is off')).toBeVisible()
  const enable = page.getByRole('switch', { name: 'Remote' })
  await expect(enable).toBeEnabled()

  const sheet = page.getByTestId('phone-handoff-sheet')
  const code = page.getByTestId('phone-handoff-code')
  const countdown = page.getByTestId('phone-handoff-countdown')
  const qr = page.getByTestId('phone-handoff-qr')

  await record(page, 'phone-pair', async () => {
    await page.waitForTimeout(300)
    await zoomTo(page, enable, { scale: 1.8, say: 'Switch on Remote' })
    await clickLike(page, enable)
    await expect(page.getByText('Remote is on')).toBeVisible()
    await expect(enable).toBeChecked()
    await page.waitForTimeout(200)

    const pair = page.getByRole('button', { name: 'Pair a phone' })
    await zoomTo(page, pair, { scale: 1, say: 'Press Pair a phone' })
    await clickLike(page, pair)
    await expect(sheet).toBeVisible()
    await expect(code).toContainText('428')
    await expect(countdown).toContainText('Expires in')
    await expect(qr.locator('svg')).toBeVisible()
    await page.waitForTimeout(200)

    await zoomTo(page, qr.locator('xpath=../..'), {
      scale: 1.8,
      say: 'Scan the QR code or type the six digits',
    })
    await expect(code).toContainText('428')
    await expect(qr.locator('svg')).toBeVisible()
    await glide(page, qr)
    await page.waitForTimeout(300)
    await glide(page, code)
    await page.waitForTimeout(500)
    await expect(code).toContainText('428')
    await zoomOut(page)
    await page.waitForTimeout(200)
  })
})
