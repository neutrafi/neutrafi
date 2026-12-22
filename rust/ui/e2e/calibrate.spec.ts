import { expect, test } from '@playwright/test'
import { captureSpots, continueTo, startSurvey } from './survey-helpers'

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
  await startSurvey(page)
  await expect(page.getByRole('heading', { level: 1, name: 'Confirm your setup' })).toBeVisible()

  // The survey hides the tab row; Exit measurement is always available.
  await expect(page.getByRole('tab', { name: 'Home' })).toHaveCount(0)

  await continueTo(page, 'Find your speakers')
  await continueTo(page, 'Set your levels')
  await page.getByTestId('level-next').click()
  await expect(page.getByTestId('level-result')).toHaveAttribute('data-case', 'good')

  await continueTo(page, 'Where do you listen?')
  await expect(page.getByTestId('survey-area-seat')).toHaveAttribute('aria-pressed', 'true')
  await expect(page.getByText('Either way, the first spot is your seat.')).toBeVisible()

  await continueTo(page, 'Measure')
  await expect(page.getByRole('img', { name: /Top-down room map/ })).toBeVisible()
  await expect(page.getByTestId('measure-status')).toContainText('Go to spot 1')
  // The browser analysis mock settles after six spots: Continue replaces Capture.
  await captureSpots(page, 0, 6)
  await expect(page.getByTestId('settled-notice')).toContainText('Results have settled')
  await expect(page.getByTestId('settle-line')).toContainText('Settled: 0.3 dB change')
  await continueTo(page, 'Results')
  await expect(page.getByTestId('survey-primary')).toBeEnabled()
  await continueTo(page, 'Choose your target')
  await continueTo(page, 'Correction strength')
  await page.getByRole('button', { name: 'Design correction' }).click()
  await expect(page.getByRole('button', { name: 'Redesign' })).toBeVisible()
  await expect(page.getByTestId('survey-primary')).toBeEnabled()
  await continueTo(page, 'Listen')
  await continueTo(page, 'Apply')
  await expect(page.getByTestId('verification-outcome')).toContainText('Verified')
  await continueTo(page, 'All set')
  await page.getByTestId('survey-primary').click()

  await expect(page.getByRole('heading', { name: 'Calibrate', exact: true })).toBeVisible()
  await expect(page.getByTestId('hub-room')).toContainText('Verified')
  await expect(page.getByTestId('hub-draft')).toHaveCount(0)
})

test('shows the v2 window chrome on the setup step', async ({ page }) => {
  await startSurvey(page)
  await expect(page.getByRole('heading', { level: 1, name: 'Confirm your setup' })).toBeVisible()
  await expect(page.getByRole('button', { name: 'Exit measurement' })).toBeVisible()
  await expect(page.getByText('Draft saved', { exact: true })).toBeVisible()
  await expect(page.getByText('Draft saved after every spot.')).toBeVisible()
  await expect(page.getByText('Step 1 of 10', { exact: true }).first()).toBeVisible()
  await expect(page.getByText('Found automatically')).toBeVisible()
  await expect(page.getByTestId('survey-primary')).toHaveText('Confirm')
  await expect(page.getByTestId('survey-phase-apply')).toContainText('Listen & apply')
})

test('a wired mic measures on the computer without a phone hand-off', async ({ page }) => {
  await startSurvey(page)
  // Setup → Speakers → Levels → Area.
  await continueTo(page, 'Find your speakers')
  await continueTo(page, 'Set your levels')
  await page.getByTestId('level-next').click()
  await expect(page.getByTestId('level-result')).toHaveAttribute('data-case', 'good')
  await continueTo(page, 'Where do you listen?')
  // The phone is chosen as the mic in Setup; nothing switches to it midway.
  await expect(page.getByRole('button', { name: 'Continue on phone' })).toHaveCount(0)
  await expect(page.getByTestId('phone-mic-status')).toHaveCount(0)
  await expect(page.getByTestId('phone-handoff-sheet')).toHaveCount(0)
})

test('moves the step rail with the keyboard and keeps a cancelled draft', async ({ page }) => {
  await startSurvey(page)
  await continueTo(page, 'Find your speakers')

  const speakersStep = page.getByRole('button', { name: /Step 2 of 10: Speakers/ })
  await speakersStep.focus()
  await page.keyboard.press('ArrowLeft')
  await expect(page.getByRole('button', { name: /Step 1 of 10: Setup/ })).toHaveAttribute(
    'aria-current',
    'step',
  )

  await page.getByRole('button', { name: 'Exit measurement' }).click()
  const dialog = page.getByRole('dialog', { name: 'Exit this measurement?' })
  await expect(dialog).toBeVisible()
  await dialog.getByRole('button', { name: 'Keep draft and exit' }).click()
  await expect(page.getByRole('heading', { name: 'Calibrate', exact: true })).toBeVisible()
  await expect(page.getByText('In progress')).toBeVisible()
})

test('imports a synthetic ParametricEQ file and shows it in the profile chip', async ({ page }) => {
  await page.getByTestId('hub-tile-headphones').getByRole('link').click()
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
  const menu = page.getByRole('menu', { name: 'Outputs and corrections' })
  await expect(menu).toContainText('Headphones · Synthetic Import')
  await expect(menu).toContainText('Studio room')
})

test('shows the line-numbered import error in the browser mock', async ({ page }) => {
  await page.getByTestId('hub-tile-headphones').getByRole('link').click()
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
  await page.getByRole('button', { name: 'Try with a demo room' }).click()
  await expect(page.getByRole('heading', { level: 1, name: 'Results' })).toBeVisible()
  await expect(page.getByTestId('room-analysis')).toBeVisible()
  await expect(page.getByTestId('room-analysis')).toContainText('RT60 bands')
  await expect(page.getByTestId('survey-primary')).toBeEnabled()
  await continueTo(page, 'Choose your target')
  await continueTo(page, 'Correction strength')
  await page.getByRole('button', { name: /Design correction|Redesign/ }).click()
  await expect(page.getByTestId('design-room')).toBeVisible()
  await expect(page.getByTestId('design-bands')).toContainText('Hz')
  await expect(page.getByTestId('design-room')).toContainText('Boost / cut caps')
  await expect(page.getByTestId('design-room')).toContainText('Deviation 100–300 Hz')
  await expect(page.getByTestId('survey-primary')).toBeEnabled()
  await continueTo(page, 'Listen')
  await page.getByTestId('survey-primary').click()
  await expect(page.getByRole('heading', { level: 1, name: 'All set', exact: true })).toBeVisible()
  await expect(page.getByText('Demo room (simulated)', { exact: true }).first()).toBeVisible()
  await expect(page.getByTestId('demo-verification-skipped')).toContainText(
    'Verification is skipped because the demo room has no seat.',
  )
  await expect(page.getByTestId('survey-primary')).toHaveText('Done')
  await page.getByTestId('survey-primary').click()

  await expect(page.getByRole('heading', { name: 'Calibrate', exact: true })).toBeVisible()
  await expect(page.getByTestId('profile-chip')).toContainText('Demo room (simulated)')
})

test('analyses an imported REW text export with the room bridge', async ({ page }) => {
  await page.getByTestId('hub-tile-impulse').getByRole('button', { name: 'Import…' }).click()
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
  await expect(analysis).toContainText('Room analysis')
  await expect(analysis).toContainText('smoothed points')
  await expect(analysis).toContainText('magnitude only')
})
