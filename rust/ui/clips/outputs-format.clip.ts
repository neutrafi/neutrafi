import { expect, test } from '@playwright/test'
import { clickLike, openApp, record, zoomOut, zoomTo } from './record'

test('outputs-format', async ({ page }) => {
  await openApp(page, 'Outputs')
  await expect(page.getByRole('heading', { level: 1, name: 'Outputs' })).toBeVisible()

  const rate = page.getByRole('button', { name: 'Sample rate 96.0 kHz', exact: true })
  const buffer = page.getByRole('button', { name: 'Buffer 512', exact: true })
  const depth = page.getByRole('button', { name: 'Bit depth 16-bit', exact: true })

  await record(page, 'outputs-format', async () => {
    await page.waitForTimeout(400)
    await zoomTo(page, rate, { scale: 1.9, say: 'Choose a sample rate' })
    await clickLike(page, rate)
    const rateDialog = page.getByRole('dialog', { name: /sample rate/ })
    await expect(rateDialog).toBeVisible()
    await zoomTo(page, rateDialog, { scale: 1.4 })
    await page.waitForTimeout(500)
    await clickLike(page, rateDialog.getByRole('button', { name: 'Change' }))
    await expect(rateDialog).toBeHidden()
    await expect(rate).toHaveAttribute('aria-pressed', 'true')

    await zoomTo(page, buffer, { scale: 1.9, say: 'Choose a buffer size' })
    await clickLike(page, buffer)
    await expect(buffer).toHaveAttribute('aria-pressed', 'true')

    await zoomTo(page, depth, { scale: 1.9, say: 'Choose a bit depth' })
    await clickLike(page, depth)
    const depthDialog = page.getByRole('dialog', { name: /bit depth/ })
    await expect(depthDialog).toBeVisible()
    await zoomTo(page, depthDialog, { scale: 1.4 })
    await page.waitForTimeout(500)
    await clickLike(page, depthDialog.getByRole('button', { name: 'Change' }))
    await expect(depthDialog).toBeHidden()
    await expect(depth).toHaveAttribute('aria-pressed', 'true')
    await zoomOut(page)
    await page.waitForTimeout(300)
  })
})
