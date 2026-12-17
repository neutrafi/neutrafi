import { expect, test, type Page } from '@playwright/test'
import { continueTo, startSurvey } from './survey-helpers'

test.beforeEach(async ({ page }) => {
  await page.goto('/')
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible()
  await page.getByRole('tab', { name: 'Calibrate' }).click()
  await expect(page.getByRole('heading', { name: 'Calibrate', exact: true })).toBeVisible()
})

/** Walk the prompts one at a time and land on the after-test card. */
async function walkToResult(page: Page, { interfaceMic = false } = {}): Promise<void> {
  await expect(page.getByTestId('level-prompt')).toHaveAttribute('data-prompt', 'volume')
  await page.getByTestId('level-next').click()
  if (interfaceMic) {
    await expect(page.getByTestId('level-prompt')).toHaveAttribute('data-prompt', 'gain')
    await page.getByTestId('check-level').click()
    await page.getByTestId('level-next').click()
  }
  await expect(page.getByTestId('level-prompt')).toHaveAttribute('data-prompt', 'test')
  await expect(page.getByTestId('level-result')).toBeVisible()
}

test('guides a fixed-gain mic: volume, then the test, then the result', async ({ page }) => {
  await startSurvey(page)
  await continueTo(page, 'Find your speakers')
  await continueTo(page, 'Set your levels')

  // Prompt 1 for every mic; the gain prompt is skipped for a USB mic.
  await expect(
    page.getByText('Set your speakers to the volume you usually listen at.'),
  ).toBeVisible()
  await expect(page.getByText('Skipped: this mic has fixed gain')).toBeVisible()
  await expect(page.getByText('UMIK-1 · fixed gain')).toBeVisible()

  await walkToResult(page)
  await expect(page.getByTestId('level-result')).toHaveAttribute('data-case', 'good')
  await expect(page.getByTestId('level-result')).toContainText('Your level is good for measuring.')

  // Advanced keeps the raw meter; every band reports its measured values.
  await page.getByText('Advanced · Raw meter').click()
  const meter = page.getByTestId('level-raw-meter')
  await expect(meter).toContainText('Full band')
  await expect(meter).toContainText('20–200 Hz')
  await expect(meter).toContainText('-18.2')
  await expect(meter).not.toContainText('—')

  await continueTo(page, 'Where do you listen?')
})

test('asks an interface mic for gain before the test', async ({ page }) => {
  await startSurvey(page)
  await page.getByTestId('setup-change').click()
  const sheet = page.getByTestId('change-setup-sheet')
  await sheet.getByRole('radio', { name: /Volt 2/ }).click()
  await sheet.getByRole('button', { name: 'Done' }).click()
  await continueTo(page, 'Find your speakers')
  await continueTo(page, 'Set your levels')

  await walkToResult(page, { interfaceMic: true })
  await expect(page.getByText('Interface mics only')).toBeVisible()
  await expect(page.getByTestId('level-result')).toHaveAttribute('data-case', 'good')
  await continueTo(page, 'Where do you listen?')
})

test('accepts a noisy room only through Keep going', async ({ page }) => {
  await startSurvey(page)
  await continueTo(page, 'Find your speakers')
  await continueTo(page, 'Set your levels')
  await page.getByRole('button', { name: 'Noisy' }).click()

  await walkToResult(page)
  await expect(page.getByTestId('level-result')).toHaveAttribute('data-case', 'noisy')
  await expect(page.getByTestId('level-result')).toContainText('The room is noisy')
  await expect(page.getByTestId('survey-primary')).toBeDisabled()

  await page.getByTestId('level-keep-going').click()
  // The card stays; accepting is what unblocks Continue.
  await expect(page.getByTestId('level-result')).toContainText('The room is noisy')
  await expect(page.getByTestId('survey-primary')).toBeEnabled()
  await continueTo(page, 'Where do you listen?')
})

test('lowers the test level for a clipping fixed-gain mic, then asks to move it', async ({
  page,
}) => {
  await startSurvey(page)
  await continueTo(page, 'Find your speakers')
  await continueTo(page, 'Set your levels')
  await page.getByRole('button', { name: 'Clipping' }).click()

  const result = page.getByTestId('level-result')
  await walkToResult(page)
  await expect(result).toHaveAttribute('data-case', 'clipLowered')
  await expect(result).toContainText('Test level lowered')
  await expect(page.getByText('Fixed level, about −26 dBFS')).toBeVisible()
  await expect(page.getByTestId('survey-primary')).toBeDisabled()

  await page.getByTestId('level-test-again').click()
  await expect(page.getByText('Fixed level, about −32 dBFS')).toBeVisible()
  await expect(result).toHaveAttribute('data-case', 'clipLowered')

  // −32 dBFS is the floor, so only moving the mic can fix the clip.
  await page.getByTestId('level-test-again').click()
  await expect(result).toHaveAttribute('data-case', 'clipFixed')
  await expect(result).toContainText('Move the mic back')
  await expect(result).toContainText(
    'The mic was overloaded. Move it a little further from the speaker or turn the speakers down.',
  )
  await expect(page.getByText('Fixed level, about −32 dBFS')).toBeVisible()
  await expect(page.getByTestId('survey-primary')).toBeDisabled()
})

test('names one fix per mic kind when the test was too quiet', async ({ page }) => {
  await startSurvey(page)
  await page.getByTestId('setup-change').click()
  const sheet = page.getByTestId('change-setup-sheet')
  await sheet.getByRole('radio', { name: /Volt 2/ }).click()
  await sheet.getByRole('button', { name: 'Done' }).click()
  await continueTo(page, 'Find your speakers')
  await continueTo(page, 'Set your levels')
  await page.getByRole('button', { name: 'Too quiet' }).click()

  await walkToResult(page, { interfaceMic: true })
  await expect(page.getByTestId('level-result')).toHaveAttribute('data-case', 'quietInterface')
  await expect(page.getByTestId('level-result')).toContainText('Raise the mic gain')
  await expect(page.getByTestId('survey-primary')).toBeDisabled()
})
