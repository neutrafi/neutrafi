import { expect, test } from '@playwright/test'

test('first-run wizard walks its steps, then Home shows the checklist', async ({ page }) => {
  await page.goto('/?onboarding=1')
  const wizard = page.getByTestId('onboarding-wizard')
  await expect(wizard).toBeVisible()

  await expect(page.getByTestId('wizard-step-output')).toBeVisible()
  await page.getByRole('radio', { name: /Main Output/ }).click()
  await page.getByTestId('wizard-next').click()

  await expect(page.getByTestId('wizard-mic-status')).toHaveText('Not asked yet')
  await page.getByRole('button', { name: 'Allow microphone' }).click()
  await expect(page.getByTestId('wizard-mic-status')).toHaveText('Allowed')
  await page.getByTestId('wizard-next').click()

  // macOS only: the volume keys step explains the permission before macOS asks.
  await expect(page.getByTestId('wizard-step-volume-keys')).toBeVisible()
  await page.getByTestId('wizard-volume-later').click()

  await page.getByRole('radio', { name: /Skip for now/ }).click()
  await page.getByTestId('wizard-next').click()
  await expect(page.getByTestId('wizard-step-finish')).toBeVisible()
  await page.getByTestId('wizard-finish').click()
  await expect(wizard).toBeHidden()

  const checklist = page.getByTestId('setup-checklist')
  await expect(checklist).toBeVisible()
  await expect(page.getByTestId('checklist-output')).toHaveAttribute('data-state', 'done')
  await expect(page.getByTestId('checklist-correction')).toBeVisible()

  // Seen once: a reload does not bring the wizard back.
  await page.reload()
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible()
  await expect(page.getByTestId('onboarding-wizard')).toHaveCount(0)
  await page.getByRole('button', { name: 'Dismiss' }).click()
  await expect(page.getByTestId('setup-checklist')).toHaveCount(0)
})

test('the wizard can be skipped and re-opened from Settings > General', async ({ page }) => {
  await page.goto('/?onboarding=1')
  await page.getByTestId('wizard-skip').click()
  await expect(page.getByTestId('onboarding-wizard')).toHaveCount(0)

  await page.getByRole('tab', { name: 'Settings' }).click()
  await page.getByRole('button', { name: 'General' }).click()
  await page.getByTestId('rerun-setup').click()
  await expect(page.getByTestId('onboarding-wizard')).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(page.getByTestId('onboarding-wizard')).toHaveCount(0)
})

test('no wizard blocks a plain browser load', async ({ page }) => {
  await page.goto('/')
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible()
  await expect(page.getByTestId('onboarding-wizard')).toHaveCount(0)
  await expect(page.getByTestId('setup-checklist')).toHaveCount(0)
})

test('Settings sections are real: About, Privacy, Permissions, Shortcuts, HUD', async ({
  page,
}) => {
  await page.goto('/settings')
  await expect(page.getByRole('heading', { name: 'Settings' })).toBeVisible()

  await page.getByRole('button', { name: 'About' }).click()
  await expect(page.getByTestId('about-version')).toHaveText(/\d+\.\d+\.\d+/)
  await expect(page.getByTestId('about-licence')).toHaveText('AGPL-3.0-only')

  await page.getByRole('button', { name: 'Shortcuts' }).click()
  await expect(page.getByText('Go to Home, Calibrate, EQ')).toBeVisible()

  // One HUD style since Metered was removed (no meter data reaches the OSD).
  await page.getByRole('button', { name: 'HUD' }).click()
  await expect(page.getByTestId('hud-style')).toContainText('Compact bar')

  await page.getByRole('button', { name: 'Permissions' }).click()
  await expect(page.getByTestId('permission-microphone')).toHaveText('Not asked yet')
  await page.getByRole('button', { name: 'Allow microphone' }).click()
  await expect(page.getByTestId('permission-microphone')).toHaveText('Allowed')

  await page.getByRole('button', { name: 'Privacy' }).click()
  await expect(page.getByTestId('privacy-usage')).toBeVisible()
  await expect(page.getByText(/designed, not built/)).toHaveCount(0)
})

test('Plugin card lists formats and warns about double correction', async ({ page }) => {
  await page.goto('/settings?mockPlugin=vst3,clap')
  await page.getByRole('button', { name: 'Plugin' }).click()
  await expect(page.getByTestId('plugin-format-VST3')).toContainText('Installed')
  await expect(page.getByTestId('plugin-format-AU')).toContainText('Not installed')

  // Neutrafi is on in the preview, so the double-correction warning shows.
  const warning = page.getByTestId('plugin-conflict')
  await expect(warning).toBeVisible()
  await expect(warning).toContainText('applied twice')
  await page.getByTestId('plugin-turn-off-systemwide').click()
  await expect(warning).toBeHidden()
  await expect(page.getByTestId('status-badge')).toContainText('Off · Original sound')
})

test('Plugin card shows no warning when no plugin is installed', async ({ page }) => {
  await page.goto('/settings')
  await page.getByRole('button', { name: 'Plugin' }).click()
  await expect(page.getByTestId('plugin-format-CLAP')).toContainText('Not installed')
  await expect(page.getByTestId('plugin-conflict')).toHaveCount(0)
})

test('Manage profiles renames, duplicates and deletes', async ({ page }) => {
  await page.goto('/')
  await page.getByTestId('profile-chip').click()
  await page.getByRole('menuitem', { name: /Manage profiles/ }).click()
  const sheet = page.getByTestId('manage-profiles')
  await expect(sheet).toBeVisible()

  // Outputs without a correction use Flat, so it stays.
  await expect(page.getByRole('button', { name: 'Delete Flat' })).toBeDisabled()

  await page.getByRole('button', { name: 'Duplicate Studio room' }).click()
  await expect(page.getByTestId('manage-row-studio-room-copy')).toBeVisible()

  await page.getByRole('button', { name: 'Rename Studio room copy' }).click()
  await page.getByLabel('Name for Studio room copy').fill('Late night')
  await page.getByRole('button', { name: 'Save', exact: true }).click()
  await expect(page.getByTestId('manage-row-studio-room-copy')).toContainText('Late night')

  await page.getByRole('button', { name: 'Delete Late night' }).click()
  await page.getByRole('button', { name: 'Delete profile' }).click()
  await expect(page.getByTestId('manage-row-studio-room-copy')).toHaveCount(0)

  await page.getByRole('button', { name: 'Done' }).click()
  await expect(sheet).toBeHidden()
})

test('/apps and /outputs deep links open the right tab', async ({ page }) => {
  await page.goto('/apps')
  await expect(page.getByRole('tab', { name: 'Apps' })).toHaveAttribute('aria-selected', 'true')
  await page.goto('/outputs')
  await expect(page.getByRole('tab', { name: 'Outputs' })).toHaveAttribute('aria-selected', 'true')
})
