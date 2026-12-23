import { expect, test } from '@playwright/test'
import { clickLike, installCursor, record, zoomOut, zoomTo } from './record'

test('check-translation', async ({ page }) => {
  await installCursor(page)
  await page.goto('/')
  await page.getByTestId('audio-start').click()
  await expect(page.getByTestId('audio-start')).toHaveCount(0)

  const tab = page.getByRole('tab', { name: 'Check' })
  const open = page.getByRole('button', { name: 'Open Translation Check' })
  const next = page.getByRole('button', { name: 'Next' })

  await record(page, 'check-translation', async () => {
    await page.waitForTimeout(400)
    await zoomTo(page, tab, { scale: 1.9 })
    await clickLike(page, tab)
    await expect(page.getByRole('heading', { name: 'Check', exact: true })).toBeVisible()
    await zoomOut(page)
    await zoomTo(page, open, { scale: 1.6 })
    await clickLike(page, open)
    await expect(page.getByRole('heading', { name: 'Translation Check' })).toBeVisible()
    await zoomOut(page)

    const phone = page.getByRole('button', { name: /^Phone/ })
    await zoomTo(page, phone, { scale: 1.5 })
    await clickLike(page, phone)
    await clickLike(page, page.getByRole('button', { name: /^Car/ }))
    await expect(page.getByText('3 of 4 active')).toBeVisible()
    await page.waitForTimeout(300)
    await zoomOut(page)

    await zoomTo(page, next, { scale: 1.6 })
    await clickLike(page, next)
    await expect(page.getByRole('heading', { name: 'Phone' })).toBeVisible()
    await page.waitForTimeout(700)
    await clickLike(page, next)
    await expect(page.getByRole('heading', { name: 'Car' })).toBeVisible()
    await page.waitForTimeout(700)
    await zoomOut(page)
    await page.waitForTimeout(400)
  })
})
