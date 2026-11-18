import { expect, test } from '@playwright/test'

const SYNTHETIC_PARAMETRIC = `Preamp: -6.0 dB
Filter 1: ON LSC Fc 105 Hz Gain 5.5 dB Q 0.700
Filter 2: ON PK Fc 3000 Hz Gain 3.0 dB Q 1.200`

test.beforeEach(async ({ page }) => {
  await page.goto('/')
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible()
  await page.getByRole('tab', { name: 'Calibrate' }).click()
  await expect(page.getByRole('heading', { name: 'Calibrate', exact: true })).toBeVisible()
})

test('completes the mock speaker and room survey end to end', async ({ page }) => {
  await page.getByRole('button', { name: 'New survey' }).click()
  await expect(page.getByTestId('room-survey')).toBeVisible()
  await expect(page.getByRole('heading', { name: 'Setup' })).toBeVisible()

  // The survey hides the tab row; Exit survey is always available.
  await expect(page.getByRole('tab', { name: 'Home' })).toHaveCount(0)

  await page.getByTestId('survey-primary').click()
  await expect(page.getByRole('heading', { name: 'Microphone' })).toBeVisible()
  await page.getByTestId('survey-primary').click()

  await expect(page.getByRole('heading', { name: 'Level & noise' })).toBeVisible()
  await page.getByRole('button', { name: 'Check level' }).click()
  await expect(page.getByTestId('level-state')).toContainText('Good')
  await page.getByTestId('survey-primary').click()

  await expect(page.getByRole('heading', { name: 'Reference points' })).toBeVisible()
  await page.getByTestId('survey-primary').click()

  await expect(page.getByRole('heading', { name: 'Sample points' })).toBeVisible()
  await expect(page.getByRole('img', { name: /Top-down room map/ })).toBeVisible()
  await page.getByRole('button', { name: 'Start capturing' }).click()

  await expect(page.getByRole('heading', { name: 'Measuring' })).toBeVisible()
  for (let index = 0; index < 3; index += 1) {
    const capture = page.getByRole('button', { name: 'Capture now' })
    await expect(capture).toBeEnabled()
    await capture.click()
    await expect(page.getByTestId('survey-primary')).toBeVisible()
    await expect(page.getByTestId('survey-primary')).toBeEnabled()
  }
  await expect(page.getByTestId('survey-primary')).toHaveText('Finish with 3 points')
  await page.getByTestId('survey-primary').click()

  await expect(page.getByRole('heading', { name: 'Analysis' })).toBeVisible()
  await expect(page.getByTestId('survey-primary')).toBeEnabled()
  await page.getByTestId('survey-primary').click()

  await expect(page.getByRole('heading', { level: 1, name: 'Target' })).toBeVisible()
  await page.getByTestId('survey-primary').click()

  await expect(page.getByRole('heading', { name: 'Design', exact: true })).toBeVisible()
  await page.getByRole('button', { name: 'Design correction' }).click()
  await expect(page.getByRole('button', { name: 'Redesign' })).toBeVisible()
  await expect(page.getByTestId('survey-primary')).toBeEnabled()
  await page.getByTestId('survey-primary').click()

  await expect(page.getByRole('heading', { name: 'Apply' })).toBeVisible()
  await page.getByTestId('survey-primary').click()

  await expect(page.getByRole('heading', { name: 'Verify' })).toBeVisible()
  await expect(page.getByTestId('verification-outcome')).toContainText('Verified')
  await page.getByTestId('survey-primary').click()

  await expect(page.getByRole('heading', { name: 'Calibrate', exact: true })).toBeVisible()
  await expect(page.getByText('Done · verified')).toBeVisible()
  await expect(page.getByText('No survey in progress')).toBeVisible()
})

test('opens the phone hand-off sheet from Points onward', async ({ page }) => {
  await page.getByRole('button', { name: 'New survey' }).click()
  await expect(page.getByRole('heading', { name: 'Setup' })).toBeVisible()
  // Go to Points quickly: Setup → Mic → Level → Anchors → Points.
  for (let step = 0; step < 4; step += 1) {
    await page.getByTestId('survey-primary').click()
  }
  await expect(page.getByRole('heading', { name: 'Sample points' })).toBeVisible()
  await page.getByRole('button', { name: 'Continue on phone' }).last().click()
  const sheet = page.getByTestId('phone-handoff-sheet')
  await expect(sheet).toBeVisible()
  await expect(sheet.getByText('Waiting for your phone…')).toBeVisible()
  await sheet.getByRole('button', { name: 'Simulate pairing' }).click()
  await expect(sheet.getByText('Pixel 8 connected')).toBeVisible()
  await sheet.getByRole('button', { name: 'Continue on desktop' }).click()
  await expect(sheet).toHaveCount(0)
})

test('moves the step rail with the keyboard and keeps a cancelled draft', async ({ page }) => {
  await page.getByRole('button', { name: 'New survey' }).click()
  await page.getByTestId('survey-primary').click()
  await expect(page.getByRole('heading', { name: 'Microphone' })).toBeVisible()

  const micStep = page.getByRole('button', { name: /Step 2 of 11: Mic/ })
  await micStep.focus()
  await page.keyboard.press('ArrowLeft')
  await expect(page.getByRole('button', { name: /Step 1 of 11: Setup/ })).toHaveAttribute(
    'aria-current',
    'step',
  )

  await page.getByRole('button', { name: 'Exit survey' }).click()
  const dialog = page.getByRole('dialog', { name: 'Stop this survey?' })
  await expect(dialog).toBeVisible()
  await dialog.getByRole('button', { name: 'Keep draft & exit' }).click()
  await expect(page.getByRole('heading', { name: 'Calibrate', exact: true })).toBeVisible()
  await expect(page.getByText('In progress')).toBeVisible()
})

test('imports a synthetic ParametricEQ file and shows it in the profile chip', async ({ page }) => {
  await page.getByRole('link', { name: 'Set up headphones' }).click()
  await expect(page.getByRole('heading', { level: 1, name: 'Headphones' })).toBeVisible()

  await page.getByLabel('Model name').fill('Synthetic Import')
  await page.getByTestId('headphone-file').setInputFiles({
    name: 'synthetic-parametric.txt',
    mimeType: 'text/plain',
    buffer: Buffer.from(SYNTHETIC_PARAMETRIC),
  })

  await expect(page.getByTestId('import-preview')).toBeVisible()
  await expect(page.getByText('2 parametric bands')).toBeVisible()
  await expect(page.locator('canvas[aria-label="Imported headphone correction"]')).toBeVisible()

  await page.getByRole('button', { name: 'Save as profile' }).click()
  await expect(page.getByTestId('import-saved')).toContainText('Headphones · Synthetic Import')
  await expect(page.getByTestId('profile-chip')).toContainText('Headphones · Synthetic Import')

  await page.getByTestId('profile-chip').click()
  const menu = page.getByRole('menu', { name: 'Profiles' })
  await expect(menu).toContainText('Headphones · Synthetic Import')
  await expect(menu).toContainText('Studio room')
})

test('shows the line-numbered import error in the browser mock', async ({ page }) => {
  await page.getByRole('link', { name: 'Set up headphones' }).click()
  await expect(page.getByRole('heading', { level: 1, name: 'Headphones' })).toBeVisible()

  await page.getByLabel('Model name').fill('Broken file')
  await page.getByTestId('headphone-file').setInputFiles({
    name: 'broken.txt',
    mimeType: 'text/plain',
    buffer: Buffer.from('Filter 1: ON PK Fc nope Hz Gain 3 dB Q 1.0'),
  })

  const errors = page.getByTestId('import-errors')
  await expect(errors).toBeVisible()
  await expect(errors).toContainText('Could not import this file')
  await expect(errors).toContainText('Line 1')
  await expect(page.getByTestId('import-preview')).toHaveCount(0)
})

test('runs the simulated demo room through nf-room and saves it', async ({ page }) => {
  await page.getByRole('button', { name: 'Demo room (simulated)' }).click()
  await expect(page.getByRole('heading', { name: 'Analysis' })).toBeVisible()
  await expect(page.getByTestId('room-analysis')).toBeVisible()
  await expect(page.getByTestId('room-analysis')).toContainText('RT60 bands')
  await expect(page.getByTestId('survey-primary')).toBeEnabled()
  await page.getByTestId('survey-primary').click()

  await expect(page.getByRole('heading', { level: 1, name: 'Target' })).toBeVisible()
  await page.getByTestId('survey-primary').click()

  await expect(page.getByRole('heading', { name: 'Design', exact: true })).toBeVisible()
  await page.getByRole('button', { name: /Design correction|Redesign/ }).click()
  await expect(page.getByTestId('design-room')).toBeVisible()
  await expect(page.getByTestId('design-bands')).toContainText('Hz')
  await expect(page.getByTestId('design-room')).toContainText('Boost / cut caps')
  await expect(page.getByTestId('design-room')).toContainText('Deviation 100–300 Hz')
  await expect(page.getByTestId('survey-primary')).toBeEnabled()
  await page.getByTestId('survey-primary').click()

  await expect(page.getByRole('heading', { name: 'Apply' })).toBeVisible()
  await expect(page.getByText('Demo room (simulated)', { exact: true }).first()).toBeVisible()
  await page.getByTestId('survey-primary').click()

  await expect(page.getByRole('heading', { name: 'Verify' })).toBeVisible()
  await expect(page.getByTestId('verification-outcome')).toContainText('Verified')
  await page.getByTestId('survey-primary').click()

  await expect(page.getByRole('heading', { name: 'Calibrate', exact: true })).toBeVisible()
  await expect(page.getByTestId('profile-chip')).toContainText('Demo room (simulated)')
})

test('analyses an imported REW text export with the room bridge', async ({ page }) => {
  await page.getByRole('button', { name: 'Import correction…' }).click()
  await expect(page.getByRole('heading', { name: 'Import correction' })).toBeVisible()

  await page.getByTestId('ir-file-input').setInputFiles({
    name: 'synthetic-room.txt',
    mimeType: 'text/plain',
    buffer: Buffer.from(
      '20 -12\n50 -4\n100 1.5\n200 -2\n500 -0.5\n1000 0\n2000 0.4\n4000 -1\n8000 -2\n16000 -3\n20000 -4',
    ),
  })

  const analysis = page.getByTestId('ir-analysis')
  await expect(analysis).toBeVisible()
  await expect(analysis).toContainText('nf-room analysis')
  await expect(analysis).toContainText('smoothed points')
  await expect(analysis).toContainText('magnitude only')
})
