import { expect, test } from '@playwright/test'
import { clickLike, openApp, record, zoomOut, zoomTo } from './record'

test('output-forget', async ({ page }) => {
  await openApp(page, 'Outputs')
  await expect(page.getByRole('heading', { level: 1, name: 'Outputs' })).toBeVisible()

  const forget = page.getByRole('button', { name: /^Forget this output: / }).first()
  const dialog = page.getByRole('dialog', { name: /^Forget / })
  await expect(forget).toBeVisible()
  const name = (await forget.getAttribute('aria-label')) ?? ''

  await record(page, 'output-forget', async () => {
    await page.waitForTimeout(400)
    await zoomTo(page, forget, { scale: 1.8, say: 'Press Forget this output' })
    await clickLike(page, forget)
    await expect(dialog).toBeVisible()
    await zoomOut(page)

    const confirm = dialog.getByRole('button', { name: 'Forget this output' })
    await zoomTo(page, dialog, { scale: 1.6, say: 'Read what goes away, then confirm' })
    await page.waitForTimeout(900)
    await clickLike(page, confirm)
    await expect(dialog).toHaveCount(0)
    await expect(page.getByRole('button', { name, exact: true })).toHaveCount(0)
    await zoomOut(page)
    await page.waitForTimeout(500)
  })
})
