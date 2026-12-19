import { expect, test } from '@playwright/test'
import { clickLike, installCursor, record, zoomOut, zoomTo } from './record'

test('diagnostics-report', async ({ page }) => {
  await installCursor(page)
  await page.goto('/settings')
  await expect(page.getByRole('heading', { name: 'Settings' })).toBeVisible()

  const nav = page.getByRole('button', { name: 'Diagnostics' })
  const card = page.getByTestId('hardware-check')
  const exportButton = page.getByRole('button', { name: 'Export report…' })
  const github = page.getByRole('button', { name: 'Report on GitHub' })

  await record(page, 'diagnostics-report', async () => {
    await page.waitForTimeout(400)
    await zoomTo(page, nav, { scale: 1.9 })
    await clickLike(page, nav)
    await expect(page.getByRole('heading', { name: 'Hardware check' })).toBeVisible()
    await page.waitForTimeout(300)
    await zoomOut(page)

    await zoomTo(page, exportButton, { scale: 1.9 })
    await clickLike(page, exportButton)
    await expect(page.getByTestId('report-exported')).toContainText('Neutrafi-report-')
    await page.waitForTimeout(700)

    await zoomTo(page, github, { scale: 1.9 })
    await page.waitForTimeout(900)
    await zoomOut(page)
    await expect(card).toBeVisible()
    await page.waitForTimeout(300)
  })
})
