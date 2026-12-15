import { expect, test } from '@playwright/test'
import { clickLike, glide, installCursor, record, zoomOut, zoomTo } from './record'

test('phone-pair', async ({ page }) => {
  await installCursor(page)
  await page.goto('/settings')
  await expect(page.getByRole('heading', { name: 'Settings' })).toBeVisible()
  await page.getByRole('button', { name: 'Remote devices' }).click()
  await expect(page.getByTestId('settings-remote')).toBeVisible()
  await expect(page.getByText('Remote is off')).toBeVisible()
  const enable = page.getByRole('switch', { name: 'Enable Remote' })
  await expect(enable).toBeEnabled()

  const sheet = page.getByTestId('phone-handoff-sheet')
  const code = page.getByTestId('phone-handoff-code')
  const countdown = page.getByTestId('phone-handoff-countdown')
  const qr = page.getByTestId('phone-handoff-qr')

  await record(page, 'phone-pair', async () => {
    await page.waitForTimeout(300)
    await zoomTo(page, enable, { scale: 1.8, ms: 550 })
    await clickLike(page, enable)
    await expect(page.getByText('Remote is on')).toBeVisible()
    await expect(enable).toBeChecked()
    await page.waitForTimeout(200)
    await zoomOut(page, 550)

    await clickLike(page, page.getByRole('button', { name: 'Pair a phone' }))
    await expect(sheet).toBeVisible()
    await expect(code).toContainText('428')
    await expect(countdown).toContainText('Expires in')
    await expect(qr.locator('svg')).toBeVisible()
    await page.waitForTimeout(200)

    await zoomTo(page, qr.locator('xpath=../..'), { scale: 1.8, ms: 550 })
    await expect(code).toContainText('428')
    await expect(qr.locator('svg')).toBeVisible()
    await glide(page, qr)
    await page.waitForTimeout(300)
    await glide(page, code)
    await page.waitForTimeout(500)
    await expect(code).toContainText('428')
    await zoomOut(page, 550)
    await page.waitForTimeout(200)
  })
})
