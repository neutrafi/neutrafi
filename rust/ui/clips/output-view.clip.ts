import { expect, test } from '@playwright/test'
import { clickLike, installCursor, record, zoomOut, zoomTo } from './record'

test('output-view', async ({ page }) => {
  await installCursor(page)
  await page.goto('/')
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible()
  await page.getByTestId('audio-start').click()
  await expect(page.getByTestId('audio-start')).toHaveCount(0)

  const chip = page.getByTestId('profile-chip')
  const menu = page.getByRole('menu', { name: 'Outputs and corrections' })
  const notice = page.getByTestId('viewed-output-notice')

  await record(page, 'output-view', async () => {
    await page.waitForTimeout(400)
    await zoomTo(page, chip, { scale: 1.8 })
    await clickLike(page, chip)
    await expect(menu).toBeVisible()
    await page.waitForTimeout(500)
    await clickLike(page, page.getByRole('menuitemradio', { name: /^MacBook Pro Speakers/ }))
    await expect(chip).toContainText('MacBook Pro Speakers')
    await zoomOut(page)

    await zoomTo(page, notice, { scale: 1.6 })
    await page.waitForTimeout(700)
    await clickLike(page, notice.getByRole('button', { name: 'Back to Main Output' }))
    await expect(notice).toHaveCount(0)
    await expect(chip).toContainText('Main Output')
    await zoomOut(page)
    await page.waitForTimeout(300)
  })
})
