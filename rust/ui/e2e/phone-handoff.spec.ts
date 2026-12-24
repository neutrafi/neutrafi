import { expect, test } from '@playwright/test'
import { captureSpots, continueTo, startSurvey } from './survey-helpers'

test('a phone-mic survey walks setup, speakers, area and measure to results', async ({ page }) => {
  await page.goto('/')
  await page.getByRole('tab', { name: 'Calibrate' }).click()
  await startSurvey(page)
  await page.getByTestId('setup-change').click()
  const setupSheet = page.getByTestId('change-setup-sheet')
  await setupSheet.getByRole('radio', { name: /Neutrafi Remote/ }).click()
  await setupSheet.getByRole('button', { name: 'Done' }).click()

  // Confirming Setup starts the phone measurement and opens the sheet once.
  await continueTo(page, 'Find your speakers')
  const sheet = page.getByTestId('phone-handoff-sheet')
  await expect(sheet).toBeVisible()
  await expect(page.getByTestId('phone-handoff-code')).toContainText('428')
  await expect(page.getByTestId('phone-handoff-countdown')).toContainText('Expires in')
  await expect(page.getByTestId('phone-handoff-count')).toHaveCount(0)
  // The phone sent the code. Nobody is let in before a person here allows it.
  const simulate = sheet.getByRole('button', { name: 'Simulate pairing' })
  await simulate.click()
  const question = page.getByRole('dialog', { name: 'Allow this phone?' })
  await expect(question).toContainText('Pixel 8 wants to pair.')
  await expect(page.getByTestId('pairing-question-number')).toHaveText('204 871')
  await expect(question.getByRole('button', { name: "Don't allow", exact: true })).toBeFocused()
  await page.keyboard.press('Escape')
  await expect(question).toHaveCount(0)
  await expect(page.getByTestId('phone-handoff-connection')).toHaveText('Waiting for your phone…')
  await simulate.click()
  await question.getByRole('button', { name: 'Allow', exact: true }).click()
  await expect(question).toHaveCount(0)
  await expect(page.getByTestId('phone-handoff-connection')).toHaveText('Pixel 8 connected')
  await sheet.getByRole('button', { name: 'Continue on desktop' }).click()
  await expect(sheet).toHaveCount(0)

  // Closing the sheet kept the measurement: the joined phone is the mic.
  const phone = page.getByTestId('phone-mic-status')
  await expect(phone).toHaveAttribute('data-state', 'paired')
  await expect(phone).toContainText('Phone connected')

  // A phone mic checks its level too.
  await continueTo(page, 'Set your levels')
  await expect(page.getByTestId('level-prompt')).toHaveAttribute('data-prompt', 'volume')
  await page.getByTestId('level-next').click()
  await expect(page.getByTestId('level-prompt')).toHaveAttribute('data-prompt', 'test')
  await expect(page.getByTestId('level-result')).toBeVisible()
  await continueTo(page, 'Where do you listen?')
  await continueTo(page, 'Measure')
  await expect(phone).toHaveAttribute('data-state', 'paired')
  // Every spot is recorded by the phone; the analysis mock settles after six.
  await captureSpots(page, 0, 6)
  await expect(page.getByTestId('settled-notice')).toContainText('Results have settled')
  await continueTo(page, 'Results')
  await expect(page.getByTestId('survey-primary')).toBeEnabled()
  await expect(phone).toHaveAttribute('data-state', 'paired')
})
