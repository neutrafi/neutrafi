import { expect, test } from '@playwright/test'
import { clickLike, glide, installCursor, record, zoomOut, zoomTo } from './record'
import { captureSpots, continueTo, startSurvey } from './survey'

test('results-apply', async ({ page }) => {
  await installCursor(page)
  await page.goto('/')
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible()
  await page.getByRole('tab', { name: 'Calibrate' }).click()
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

    await clickLike(page, primary, { settleMs: 30, postMs: 40 })
    await expect(page.getByRole('heading', { level: 1, name: 'Correction strength' })).toBeVisible()

    await clickLike(page, strength.getByRole('button', { name: 'Strong' }), {
      settleMs: 30,
      postMs: 40,
    })
    await expect(strength.getByRole('button', { name: 'Strong' })).toHaveAttribute(
      'aria-pressed',
      'true',
    )

    await clickLike(page, page.getByRole('button', { name: 'Design correction' }), {
      settleMs: 30,
      postMs: 100,
    })
    await expect(page.getByRole('button', { name: 'Redesign' })).toBeVisible()

    await clickLike(page, primary, { settleMs: 30, postMs: 40 })
    await expect(page.getByRole('heading', { level: 1, name: 'Listen' })).toBeVisible()

    await zoomTo(page, page.getByRole('group', { name: 'Compare', exact: true }), {
      scale: 1.8,
      ms: 500,
    })
    await clickLike(page, before)
    await expect(before).toHaveAttribute('aria-pressed', 'true')

    await clickLike(page, after)
    await expect(after).toHaveAttribute('aria-pressed', 'true')
    await page.waitForTimeout(50)
    await zoomOut(page, 500)

    await clickLike(page, primary, { settleMs: 30, postMs: 40 })
    await expect(page.getByRole('heading', { level: 1, name: 'Apply' })).toBeVisible()
    const outcome = page.getByTestId('verification-outcome')
    await expect(outcome).toContainText(/Verified|Marginal/)
    await zoomTo(page, outcome.locator('xpath=..'), { scale: 1.7, ms: 500 })
    await glide(page, outcome, { settleMs: 400 })
    await zoomOut(page, 500)
    await page.waitForTimeout(50)
  })
})
