import AxeBuilder from '@axe-core/playwright'
import { expect, test } from '@playwright/test'

test.beforeEach(async ({ page }) => {
  await page.goto('/')
  await page.getByRole('tab', { name: 'Apps' }).click()
  await expect(page.getByRole('heading', { name: 'Apps', exact: true })).toBeVisible()
})

test('adjusts one app level and mutes it independently', async ({ page }) => {
  const row = page.getByTestId('app-row-com.google.Chrome')
  const slider = page.getByRole('slider', { name: 'Chrome level' })
  await expect(slider).toHaveValue('80')

  await slider.evaluate((element) => {
    const input = element as HTMLInputElement
    const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')?.set
    setter?.call(input, '40')
    input.dispatchEvent(new Event('input', { bubbles: true }))
  })
  await expect(slider).toHaveValue('40')
  await expect(row.getByText('40%')).toBeVisible()

  await page.getByRole('button', { name: 'Mute Chrome' }).click()
  const unmute = page.getByRole('button', { name: 'Unmute Chrome' })
  await expect(unmute).toHaveAttribute('aria-pressed', 'true')
  await expect(row.getByText('Muted')).toBeVisible()
  await expect(slider).toHaveValue('40')

  await unmute.click()
  await expect(page.getByRole('button', { name: 'Mute Chrome' })).toHaveAttribute(
    'aria-pressed',
    'false',
  )
  await expect(slider).toHaveValue('40')
})

test('adds an app by identifier and rejects a malformed one', async ({ page }) => {
  await page.getByRole('button', { name: 'Add app' }).first().click()
  const dialog = page.getByRole('dialog', { name: 'Add an application' })
  await expect(dialog).toBeVisible()

  const identifier = dialog.getByLabel('Application identifier')
  await identifier.fill('a'.repeat(257))
  await dialog.getByRole('button', { name: 'Add', exact: true }).click()
  await expect(dialog.getByRole('alert')).toContainText('1 to 256 characters')

  await identifier.fill('com.test.preview')
  await dialog.getByRole('button', { name: 'Add', exact: true }).click()
  await expect(dialog).toBeHidden()
  await expect(page.getByText('com.test.preview')).toBeVisible()
})

test('exclusions are disabled with a reason on Windows and work on macOS', async ({ page }) => {
  await page.goto('/?platform=win')
  await page.getByRole('tab', { name: 'Apps' }).click()
  await page.getByRole('button', { name: 'Exclusions' }).click()
  await expect(page.getByText(/cannot leave out single apps on Windows/)).toBeVisible()
  await expect(page.getByRole('button', { name: 'Exclude', exact: true })).toBeDisabled()

  await page.goto('/?platform=mac')
  await page.getByRole('tab', { name: 'Apps' }).click()
  await page.getByRole('button', { name: 'Exclusions' }).click()
  await page.getByLabel('Exclusion identifier').fill('com.test.daw')
  await page.getByRole('button', { name: 'Exclude', exact: true }).click()
  await expect(page.getByText('com.test.daw', { exact: true })).toBeVisible()
  await expect(page.getByText('App not running').first()).toBeVisible()
})

test('apps surface has no serious or critical accessibility violations', async ({ page }) => {
  await page.getByRole('button', { name: 'Add app' }).first().click()
  await expect(page.getByRole('dialog', { name: 'Add an application' })).toBeVisible()
  const dialogResults = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa']).analyze()
  const dialogSerious = dialogResults.violations.filter(
    (violation) => violation.impact === 'serious' || violation.impact === 'critical',
  )
  expect(dialogSerious).toEqual([])
})
