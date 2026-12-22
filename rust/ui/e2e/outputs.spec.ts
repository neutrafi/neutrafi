import AxeBuilder from '@axe-core/playwright'
import { expect, test } from '@playwright/test'

test.beforeEach(async ({ page }) => {
  await page.goto('/')
  await page.getByRole('tab', { name: 'Outputs' }).click()
  await expect(page.getByRole('heading', { name: 'Outputs', exact: true })).toBeVisible()
})

test('opens the route editor and saves a renamed route', async ({ page }) => {
  await page.getByRole('button', { name: 'Routes & Compare' }).click()
  await page.getByRole('button', { name: 'Edit Main Monitors' }).click()

  const dialog = page.getByRole('dialog', { name: 'Edit route' })
  await expect(dialog).toBeVisible()
  await dialog.getByLabel('Name').fill('Main Monitors A')
  await dialog.getByRole('button', { name: 'Save' }).click()

  await expect(dialog).toBeHidden()
  await expect(page.getByTestId('route-row-route-main')).toContainText('Main Monitors A')
  await expect(page.getByText(/Route saved/)).toBeVisible()
})

test('sample-rate sheet warns on macOS and is disabled on Windows', async ({ page }) => {
  await page.getByTestId('device-details-out-main').getByText('Details').click()
  const open = page.getByRole('button', {
    name: /Change sample rate for Main Output/,
  })
  await open.click()

  const dialog = page.getByRole('dialog', { name: 'Change output sample rate?' })
  await expect(dialog).toBeVisible()
  await expect(dialog).toContainText('affects every app')
  await expect(dialog).toContainText('Change Main Output from 48.0 kHz to 96.0 kHz?')
  await dialog.getByRole('button', { name: 'Cancel' }).click()

  await page.goto('/?platform=win')
  await page.getByRole('tab', { name: 'Outputs' }).click()
  await page.getByTestId('device-details-out-main').getByText('Details').click()
  const disabled = page.getByRole('button', {
    name: /Change sample rate for Main Output/,
  })
  await expect(disabled).toBeDisabled()
  await expect(page.getByText('Change this in the OS sound settings.').first()).toBeVisible()
})

test('device-lost state opens the recovery dialog and routes can be rebound', async ({ page }) => {
  await page.goto('/?outputs=missing')
  await page.getByRole('tab', { name: 'Outputs' }).click()

  const lost = page.getByRole('dialog', { name: 'Main Output disconnected' })
  await expect(lost).toBeVisible()
  await expect(lost).toContainText('Playback moved to MacBook Pro Speakers')
  await lost.getByRole('button', { name: 'Keep playing' }).click()
  await expect(lost).toBeHidden()

  await page.getByRole('button', { name: 'Routes & Compare' }).click()
  await page.getByRole('button', { name: 'Rebind Main Monitors' }).click()
  const rebind = page.getByRole('dialog', {
    name: 'This route was made for a different output',
  })
  await expect(rebind).toBeVisible()
  await expect(rebind).toContainText('The route keeps its mode, trim and balance.')
  await rebind.getByRole('button', { name: 'Cancel' }).click()
})

test('chooses Priority list and orders two outputs', async ({ page }) => {
  const fallback = page.getByRole('combobox', { name: 'When an output disconnects' })
  await fallback.selectOption('priority')

  const list = page.getByRole('list', { name: 'Priority outputs' })
  const add = page.getByRole('combobox', { name: 'Add an output' })
  await add.selectOption('out-main')
  await expect(list.getByRole('listitem')).toHaveCount(1)
  await add.selectOption('out-builtin')
  await expect(list.getByRole('listitem')).toHaveCount(2)

  await page.getByRole('button', { name: 'Move MacBook Pro Speakers up' }).click()
  await expect(list.getByRole('listitem').first()).toContainText('MacBook Pro Speakers')
  await expect(page.getByTestId('priority-announcement')).toHaveText(
    'MacBook Pro Speakers moved to position 1 of 2.',
  )
  await expect(page.getByRole('button', { name: 'Move MacBook Pro Speakers down' })).toBeFocused()
})

test('outputs surface has no serious or critical accessibility violations', async ({ page }) => {
  const devices = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa']).analyze()
  expect(
    devices.violations.filter(
      (violation) => violation.impact === 'serious' || violation.impact === 'critical',
    ),
  ).toEqual([])
})
