import { expect, test } from '@playwright/test'
import { clickLike, glide, openApp, record, zoomOut, zoomTo } from './record'
import { captureSpots, continueTo, startSurvey } from './survey'

test('results-apply', async ({ page }) => {
  await openApp(page, 'Calibrate')
  await expect(page.getByRole('heading', { name: 'Calibrate', exact: true })).toBeVisible()

  // Get to Results before recording so the clip shows target → strength → listen → apply.
  await startSurvey(page)
  await continueTo(page, 'Find your speakers')
  await continueTo(page, 'Set your levels')
  await page.getByTestId('level-next').click()
  await expect(page.getByTestId('level-result')).toHaveAttribute('data-case', 'good')
  await continueTo(page, 'Where do you listen?')
  await continueTo(page, 'Measure')
  await captureSpots(page, 0, 5)
  await page.getByTestId('stop-here').click()
  await expect(page.getByRole('heading', { level: 1, name: 'Results' })).toBeVisible()
  await expect(page.getByTestId('survey-primary')).toBeEnabled()

  const primary = page.getByTestId('survey-primary')
  const strength = page.getByRole('group', { name: 'Correction strength' })
  const before = page.getByRole('button', { name: 'Before', exact: true })
  const after = page.getByRole('button', { name: 'After', exact: true })

  await record(page, 'results-apply', async () => {
    await page.waitForTimeout(100)
    await clickLike(page, primary, { settleMs: 30, postMs: 40 })
    await expect(page.getByRole('heading', { level: 1, name: 'Choose your target' })).toBeVisible()
    const target = page.getByRole('button', { name: /Living-room warm/ })
    await zoomTo(page, target, { scale: 1.4, say: 'Choose your target' })
    await clickLike(page, target)
    await expect(target).toHaveAttribute('aria-pressed', 'true')

    await zoomTo(page, primary, { scale: 1.1 })
    await clickLike(page, primary, { postMs: 40 })
    await expect(page.getByRole('heading', { level: 1, name: 'Correction strength' })).toBeVisible()
    await zoomTo(page, strength, { scale: 1.2, say: 'Set the correction strength' })
    await clickLike(page, strength.getByRole('button', { name: 'Strong' }))
    await expect(strength.getByRole('button', { name: 'Strong' })).toHaveAttribute(
      'aria-pressed',
      'true',
    )

    await expect(primary).toBeEnabled()

    await zoomTo(page, primary, { scale: 1.1 })
    await clickLike(page, primary, { postMs: 40 })
    await expect(page.getByRole('heading', { level: 1, name: 'Listen' })).toBeVisible()

    await zoomTo(page, page.getByRole('group', { name: 'Compare', exact: true }), {
      scale: 1.8,
      say: 'Compare Before and After',
    })
    await clickLike(page, before)
    await expect(before).toHaveAttribute('aria-pressed', 'true')

    await clickLike(page, after)
    await expect(after).toHaveAttribute('aria-pressed', 'true')
    await page.waitForTimeout(50)
    await zoomOut(page)

    await clickLike(page, primary, { settleMs: 30, postMs: 40 })
    await expect(page.getByRole('heading', { level: 1, name: 'Apply' })).toBeVisible()
    const outcome = page.getByTestId('verification-outcome')
    await expect(outcome).toContainText(/Verified|Marginal/)
    await zoomTo(page, outcome.locator('xpath=..'), {
      scale: 1.7,
      say: 'Apply it and read the seat check',
    })
    await glide(page, outcome, { settleMs: 400 })
    await zoomOut(page)
    await page.waitForTimeout(50)
  })
})
