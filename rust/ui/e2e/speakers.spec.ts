import { expect, test } from '@playwright/test'
import { continueTo, startSurvey } from './survey-helpers'

test.beforeEach(async ({ page }) => {
  await page.goto('/')
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible()
  await page.getByRole('tab', { name: 'Calibrate' }).click()
  await expect(page.getByRole('heading', { name: 'Calibrate', exact: true })).toBeVisible()
})

test('walks the speakers step as a manual check without live locating', async ({ page }) => {
  await startSurvey(page)
  await continueTo(page, 'Find your speakers')

  // Without live locating the check is driven by the person.
  await expect(page.getByText('Locating is not running, so no clicks play')).toBeVisible()

  // Reference points and distances stay available under the disclosure.
  await page.getByText('Enter speaker distances').click()
  await expect(page.getByRole('group', { name: 'Reference speakers' })).toBeVisible()
  await expect(page.getByLabel('Distance L')).toBeVisible()
  await expect(page.getByRole('button', { name: 'Left found' })).toBeDisabled()
  await page.getByLabel('Distance L').fill('2.10')
  await page.getByLabel('Distance R').fill('2.05')
  await page.getByLabel('Mic height').fill('1.20')
  await page.getByRole('button', { name: 'Left found' }).click()
  await expect(page.getByText('1 of 2 found')).toBeVisible()
  await page.getByRole('button', { name: 'Right found' }).click()
  await expect(page.getByText('2 of 2 found')).toBeVisible()

  await continueTo(page, 'Set your levels')
})

test('keeps Continue on the reference-point rule', async ({ page }) => {
  await startSurvey(page)
  await continueTo(page, 'Find your speakers')
  await page.getByText('Enter speaker distances').click()

  const right = page.getByRole('group', { name: 'Reference speakers' }).getByLabel('Right')
  await right.uncheck()
  await expect(page.getByTestId('survey-primary')).toBeDisabled()
  await expect(page.getByText('At least two reference points are needed.').first()).toBeVisible()
  await right.check()
  await expect(page.getByTestId('survey-primary')).toBeEnabled()

  await continueTo(page, 'Set your levels')
})
