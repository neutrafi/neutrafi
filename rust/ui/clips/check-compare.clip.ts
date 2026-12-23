import { expect, test } from '@playwright/test'
import { clickLike, glide, installCursor, record, zoomOut, zoomTo } from './record'

test('check-compare', async ({ page }) => {
  await installCursor(page)
  await page.goto('/')
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible()

  // Freeze timers so a held Bypass does not latch (as in home-bypass).
  await page.clock.install()
  await page.reload()
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible()
  await page.clock.pauseAt(new Date(Date.now() + 6_000))
  await page.getByTestId('audio-start').click()
  await expect(page.getByTestId('audio-start')).toHaveCount(0)
  await page.getByRole('tab', { name: 'Check' }).click()

  const open = page.getByRole('button', { name: 'Open Compare' })
  const mono = page.getByRole('switch', { name: 'Mono' })
  const left = page.getByRole('button', { name: 'L', exact: true })
  const both = page.getByRole('button', { name: 'Both', exact: true })
  const bypass = page.getByTestId('bypass-button')
  await expect(open).toBeVisible()

  await record(page, 'check-compare', async () => {
    await page.waitForTimeout(400)
    await zoomTo(page, open, { scale: 1.6 })
    await clickLike(page, open)
    await expect(page.getByRole('heading', { name: 'Compare' })).toBeVisible()
    await zoomOut(page)

    await zoomTo(page, mono, { scale: 1.6 })
    await clickLike(page, mono)
    await expect(mono).toBeChecked()
    await zoomOut(page, 550)
    await zoomTo(page, both, { scale: 1.6, ms: 550 })
    await clickLike(page, left)
    await expect(page.getByText('This is not a balance change.')).toBeVisible()
    await page.waitForTimeout(500)
    await clickLike(page, both)
    await zoomOut(page)

    await zoomTo(page, bypass, { scale: 1.6 })
    await glide(page, bypass)
    await page.mouse.down()
    await page.waitForTimeout(1400)
    await page.mouse.up()
    await page.waitForTimeout(500)
    await zoomOut(page)
    await page.waitForTimeout(400)
  })
})
