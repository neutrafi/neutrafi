import { expect, test } from '@playwright/test'
import { captureSpots, continueTo, startSurvey } from './survey-helpers'

test.beforeEach(async ({ page }) => {
  await page.goto('/')
  await page.getByRole('tab', { name: 'Calibrate' }).click()
  await expect(page.getByRole('heading', { name: 'Calibrate', exact: true })).toBeVisible()
})

test('walks the one survey flow from setup to apply', async ({ page }) => {
  await startSurvey(page)
  const phase = (id: string) => page.getByTestId(`survey-phase-${id}`)
  await expect(page.getByTestId('survey-phases')).toBeVisible()
  await expect(page.getByTestId('survey-step-rail')).toBeVisible()
  await expect(page.getByRole('heading', { level: 1, name: 'Confirm your setup' })).toBeVisible()
  await expect(phase('setup')).toHaveAttribute('data-state', 'current')
  // Setup and microphone are one step now; Change holds the pickers.
  await page.getByTestId('setup-change').click()
  await expect(
    page.getByTestId('change-setup-sheet').getByRole('radiogroup', {
      name: 'Measurement microphone',
    }),
  ).toBeVisible()
  await page.getByTestId('change-setup-sheet').getByRole('button', { name: 'Cancel' }).click()

  await continueTo(page, 'Find your speakers')
  await continueTo(page, 'Set your levels')
  await page.getByTestId('level-next').click()
  await expect(page.getByTestId('level-result')).toHaveAttribute('data-case', 'good')

  await continueTo(page, 'Where do you listen?')
  await expect(phase('measure')).toHaveAttribute('data-state', 'current')
  await expect(page.getByTestId('survey-area-seat')).toHaveAttribute('aria-pressed', 'true')
  await page.getByTestId('survey-area-sofa').click()
  await expect(page.getByTestId('survey-area-sofa')).toHaveAttribute('aria-pressed', 'true')
  await expect(page.getByText('Whole sofa · up to 15 spots', { exact: true })).toBeVisible()

  await continueTo(page, 'Measure')
  await expect(page.getByTestId('stop-here')).toHaveCount(0)
  await captureSpots(page, 0, 4)
  await expect(page.getByTestId('stop-note')).toHaveText('Stop here appears after 5 spots.')
  await expect(page.getByTestId('stop-here')).toHaveCount(0)
  await captureSpots(page, 4, 5)
  await expect(page.getByTestId('survey-primary')).toHaveText('Capture')
  await page.getByTestId('stop-here').click()

  await expect(page.getByRole('heading', { level: 1, name: 'Results' })).toBeVisible()
  await expect(phase('review')).toHaveAttribute('data-state', 'current')
  await expect(page.getByTestId('room-analysis')).toBeVisible()
  await expect(page.getByTestId('survey-primary')).toBeEnabled()
  await continueTo(page, 'Choose your target')
  await continueTo(page, 'Correction strength')

  const strength = page.getByRole('group', { name: 'Correction strength' })
  await expect(strength.getByRole('button', { name: 'Normal' })).toHaveAttribute(
    'aria-pressed',
    'true',
  )
  await strength.getByRole('button', { name: 'Gentle' }).click()
  await expect(page.getByTestId('strength-description')).toContainText(
    'Up to +1.5 dB boost, −6 dB cut',
  )
  await expect(page.locator('details[data-testid="strength-advanced"]')).not.toHaveAttribute(
    'open',
    '',
  )
  await page.getByRole('button', { name: 'Design correction' }).click()
  await expect(page.getByTestId('design-room')).toBeVisible()
  await expect(page.locator('details[data-testid="design-details"]')).not.toHaveAttribute(
    'open',
    '',
  )

  await continueTo(page, 'Listen')
  // The browser mock designs without nf-room, so the compare stays disabled here.
  await expect(page.getByRole('button', { name: 'After' })).toHaveAttribute('aria-pressed', 'true')
  await continueTo(page, 'Apply')
  await expect(phase('apply')).toHaveAttribute('data-state', 'current')
  // Apply saves, activates and checks at the seat on its own.
  await expect(page.getByTestId('verification-outcome')).toContainText('Verified')
  await expect(page.getByTestId('survey-primary')).toHaveText('Continue')
  await continueTo(page, 'All set')
  await expect(page.getByTestId('survey-primary')).toHaveText('Done')
  await page.getByTestId('survey-primary').click()

  await expect(page.getByRole('heading', { name: 'Calibrate', exact: true })).toBeVisible()
  await expect(page.getByTestId('hub-room')).toContainText('Verified')
})

test('a phone microphone opens the pairing sheet and checks its level', async ({ page }) => {
  await startSurvey(page)
  await page.getByTestId('setup-change').click()
  const setupSheet = page.getByTestId('change-setup-sheet')
  await setupSheet.getByRole('radio', { name: /Neutrafi Remote/ }).click()
  await setupSheet.getByRole('button', { name: 'Done' }).click()
  await expect(page.getByTestId('mic-source-note')).toContainText('pair your phone')
  await expect(page.getByTestId('setup-row-microphone')).toContainText('Uncalibrated phone')
  await continueTo(page, 'Find your speakers')
  // The sheet opens once Setup is confirmed, where the phone measurement starts.
  const sheet = page.getByTestId('phone-handoff-sheet')
  await expect(sheet).toBeVisible()
  await expect(page.getByTestId('phone-handoff-code')).toContainText('428')
  await sheet.getByRole('button', { name: 'Close', exact: true }).click()
  await expect(sheet).toHaveCount(0)
  await expect(page.getByTestId('phone-mic-status')).toContainText('Waiting for your phone')
  await page.getByTestId('survey-primary').click()
  // A phone mic checks its level too.
  await expect(page.getByRole('heading', { level: 1, name: 'Set your levels' })).toBeVisible()
  await expect(page.getByTestId('level-prompt')).toHaveAttribute('data-prompt', 'volume')
  await page.getByTestId('level-next').click()
  await expect(page.getByTestId('level-prompt')).toHaveAttribute('data-prompt', 'test')
  await expect(page.getByTestId('level-result')).toBeVisible()
  await page.getByTestId('survey-primary').click()
  await expect(page.getByRole('heading', { level: 1, name: 'Where do you listen?' })).toBeVisible()
  await expect(sheet).toHaveCount(0)
})

test('resumes a kept draft at the step it left', async ({ page }) => {
  await startSurvey(page)
  await continueTo(page, 'Find your speakers')
  await page.getByRole('button', { name: 'Exit measurement' }).click()
  await page.getByRole('button', { name: 'Keep draft and exit' }).click()
  await expect(page.getByTestId('hub-draft')).toBeVisible()
  await page.getByRole('button', { name: 'Resume' }).click()
  await expect(page.getByRole('heading', { level: 1, name: 'Find your speakers' })).toBeVisible()
})

test('offers a restart for a draft that cannot resume', async ({ page }) => {
  await page.evaluate(() => {
    window.localStorage.setItem(
      'neutrafi.survey.draft.v1',
      JSON.stringify({ version: 1, id: 'survey-old', points: [], step: 'retired-step' }),
    )
  })
  await page.reload()
  await page.getByRole('tab', { name: 'Calibrate' }).click()
  const restart = page.getByTestId('hub-draft-restart')
  await expect(restart).toContainText('can’t be resumed')
  await expect(page.getByTestId('hub-draft')).toHaveCount(0)
  await restart.getByRole('button', { name: 'Start over' }).click()
  await expect(page.getByRole('heading', { level: 1, name: 'Confirm your setup' })).toBeVisible()
})

test('the hub leads with one measurement and counts headphone profiles', async ({ page }) => {
  await expect(
    page.getByTestId('hub-room').getByRole('button', { name: 'Calibrate speakers' }),
  ).toBeVisible()
  await expect(page.getByRole('button', { name: /Quick|Detailed/ })).toHaveCount(0)
  await expect(page.getByRole('button', { name: 'Try with a demo room' })).toBeVisible()
  await expect(page.getByRole('button', { name: 'Demo room (simulated)' })).toHaveCount(0)
  await expect(page.getByTestId('hub-tile-headphones')).toContainText('Set up')

  await page.getByTestId('hub-tile-headphones').getByRole('link').click()
  await expect(page.getByTestId('headphone-saved-item')).toHaveCount(0)
  await page.getByLabel('Model name').fill('Count Test')
  await page.getByTestId('headphone-file').setInputFiles({
    name: 'p.txt',
    mimeType: 'text/plain',
    buffer: Buffer.from('Preamp: -6.0 dB\nFilter 1: ON PK Fc 3000 Hz Gain 3.0 dB Q 1.200'),
  })
  await page.getByRole('button', { name: 'Save as profile' }).click()
  await expect(page.getByTestId('headphone-saved-item')).toHaveCount(1)
  await page.getByRole('button', { name: 'Calibrate' }).first().click()
  await expect(page.getByTestId('hub-tile-headphones')).toContainText('1 saved')
})
