import { expect, test } from '@playwright/test'

test.beforeEach(async ({ page }) => {
  await page.goto('/')
  // Check controls drive the live chain, so start system audio first.
  await page.getByRole('tab', { name: 'Home' }).click()
  await page.getByTestId('audio-start').click()
  await expect(page.getByTestId('audio-start')).toHaveCount(0)
  await page.getByRole('tab', { name: 'Check' }).click()
  await expect(page.getByRole('heading', { name: 'Check', exact: true })).toBeVisible()
})

test('opens Translation Check and selects devices up to the cap', async ({ page }) => {
  await page.getByRole('button', { name: 'Open Translation Check' }).click()
  await expect(page.getByRole('heading', { name: 'Translation Check' })).toBeVisible()

  await expect(page.getByRole('button', { name: /^Laptop/ })).toHaveAttribute(
    'aria-pressed',
    'true',
  )
  await page.getByRole('button', { name: /^Phone/ }).click()
  await page.getByRole('button', { name: /^Earbuds/ }).click()
  await page.getByRole('button', { name: /^Car/ }).click()

  await expect(page.getByText('4 of 4 active')).toBeVisible()

  await page.getByRole('button', { name: /^Club PA/ }).click()
  await expect(page.getByText('Up to 4 devices at once. Deselect one first.')).toBeVisible()
  await expect(page.getByText('4 of 4 active')).toBeVisible()

  await page.getByRole('button', { name: 'Next' }).click()
  await expect(page.getByRole('heading', { name: 'Phone' })).toBeVisible()
  await expect(page.getByRole('heading', { name: 'Built-in model' })).toBeVisible()

  await page.getByRole('button', { name: 'Exit' }).click()
  await expect(page.getByRole('heading', { name: 'Check', exact: true })).toBeVisible()
})

test('Compare exposes temporary mono, solo and report controls', async ({ page }) => {
  await page.getByRole('button', { name: 'Open Compare' }).click()
  await expect(page.getByRole('heading', { name: 'Compare' })).toBeVisible()

  await page.getByRole('switch', { name: 'Mono' }).click()
  await expect(page.getByText('Mono is temporary. It reverts on navigation.')).toBeVisible()

  await page.getByRole('button', { name: 'L', exact: true }).click()
  await expect(page.getByText('This is not a balance change.')).toBeVisible()

  await page.getByRole('textbox', { name: 'Check note' }).fill('Bass is tighter')
  await page.getByRole('button', { name: 'Build report' }).click()
  await expect(page.getByText('Report ready below · nothing uploaded')).toBeVisible()
  await expect(page.getByLabel('Report preview')).toContainText('Bass is tighter')
})
