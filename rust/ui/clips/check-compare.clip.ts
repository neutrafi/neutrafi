import { expect, test } from '@playwright/test'
import { clickLike, glide, openApp, record, zoomOut, zoomTo } from './record'

test('check-compare', async ({ page }) => {
  await openApp(page, 'Check')

  const open = page.getByRole('button', { name: 'Open Compare' })
  const mono = page.getByRole('switch', { name: 'Mono' })
  const left = page.getByRole('button', { name: 'L', exact: true })
  const both = page.getByRole('button', { name: 'Both', exact: true })
  const bypass = page.getByTestId('bypass-button')
  await expect(open).toBeVisible()

  await record(page, 'check-compare', async () => {
    await page.waitForTimeout(400)
    await zoomTo(page, open, { scale: 1.6, say: 'Press Open Compare' })
    await clickLike(page, open, { postMs: 120 })
    await expect(page.getByRole('heading', { name: 'Compare' })).toBeVisible()
    await zoomOut(page)

    await zoomTo(page, mono, { scale: 1.6, say: 'Switch on Mono' })
    await clickLike(page, mono)
    await expect(mono).toBeChecked()
    await zoomTo(page, page.getByRole('group', { name: 'Solo channel' }), {
      scale: 1.6,
      say: 'Play one channel alone',
    })
    await clickLike(page, left)
    await expect(page.getByText('This is not a balance change.')).toBeVisible()
    await page.waitForTimeout(500)
    await clickLike(page, both)

    await zoomTo(page, bypass, { scale: 1.6, say: 'Hold to bypass: hear the original sound' })
    await glide(page, bypass)
    await page.mouse.down()
    await page.waitForTimeout(1400)
    await page.mouse.up()
    await expect(bypass).toHaveText('Bypassed · press to restore')
    await zoomTo(page, bypass, { scale: 1.6, say: 'Press once more to restore' })
    await page.waitForTimeout(700)
    await clickLike(page, bypass)
    await expect(bypass).toHaveText('Hold to bypass')
    await zoomOut(page)
    await page.waitForTimeout(400)
  })
})
