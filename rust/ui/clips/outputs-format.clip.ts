import { expect, test } from '@playwright/test'
import { clickLike, installCursor, record, zoomOut, zoomTo } from './record'

test('outputs-format', async ({ page }) => {
  await installCursor(page)
  await page.goto('/')
  await page.getByRole('tab', { name: 'Outputs' }).click()
  await expect(page.getByRole('heading', { level: 1, name: 'Outputs' })).toBeVisible()

  const controls = page.getByTestId('format-controls')
  const rate = page.getByRole('button', { name: 'Sample rate 96.0 kHz', exact: true })
  const buffer = page.getByRole('button', { name: 'Buffer 512', exact: true })
  const depth = page.getByRole('button', { name: 'Bit depth 16-bit', exact: true })

  await record(page, 'outputs-format', async () => {
    await page.waitForTimeout(400)
    await zoomTo(page, controls, { scale: 1.5 })
    await page.waitForTimeout(400)
    await zoomOut(page, 550)

    await zoomTo(page, rate, { scale: 1.9 })
    await clickLike(page, rate)
    const rateDialog = page.getByTestId('sample-rate-dialog')
    await expect(rateDialog).toBeVisible()
    await page.waitForTimeout(500)
    await clickLike(page, rateDialog.getByRole('button', { name: 'Cancel' }))
    await expect(rateDialog).toBeHidden()
    await zoomOut(page, 550)

    await zoomTo(page, buffer, { scale: 1.9 })
    await clickLike(page, buffer)
    await expect(buffer).toHaveAttribute('aria-pressed', 'true')
    await zoomOut(page, 550)

    await zoomTo(page, depth, { scale: 1.9 })
    await clickLike(page, depth)
    const depthDialog = page.getByTestId('bit-depth-dialog')
    await expect(depthDialog).toBeVisible()
    await page.waitForTimeout(500)
    await clickLike(page, depthDialog.getByRole('button', { name: 'Cancel' }))
    await expect(depthDialog).toBeHidden()
    await zoomOut(page, 550)
    await page.waitForTimeout(300)
  })
})
