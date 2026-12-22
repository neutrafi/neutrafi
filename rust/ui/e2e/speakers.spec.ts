import { expect, test } from '@playwright/test'
import { continueTo, startSurvey } from './survey-helpers'

test.beforeEach(async ({ page }) => {
  await page.goto('/')
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible()
  await page.getByRole('tab', { name: 'Calibrate' }).click()
  await expect(page.getByRole('heading', { name: 'Calibrate', exact: true })).toBeVisible()
})

test('goes on from the speakers step without live locating', async ({ page }) => {
  await startSurvey(page)
  await continueTo(page, 'Find your speakers')

  await expect(page.getByText('Locating is not running, so no clicks play')).toBeVisible()
  await expect(page.getByText('You can also continue without it.')).toBeVisible()

  await continueTo(page, 'Set your levels')
})
