import { expect, test } from '@playwright/test'
import { captureSpots, continueTo, startSurvey } from './survey-helpers'

test('picks a target in the survey and designs toward it', async ({ page }) => {
  await page.goto('/')
  await page.getByRole('tab', { name: 'Calibrate' }).click()
  await startSurvey(page)
  await continueTo(page, 'Find your speakers')
  await continueTo(page, 'Set your levels')
  await page.getByRole('button', { name: 'Check level' }).click()
  await expect(page.getByTestId('level-state')).toContainText('Good')
  await continueTo(page, 'Where do you listen?')
  await continueTo(page, 'Measure')
  await captureSpots(page, 0, 5)
  await page.getByTestId('stop-here').click()
  await expect(page.getByRole('heading', { level: 1, name: 'Results' })).toBeVisible()
  await continueTo(page, 'Choose your target')

  const warm = page.getByRole('button', { name: /Living-room warm/ })
  await expect(warm).toHaveAttribute('aria-pressed', 'true')
  await expect(page.getByText('Switching targets never measures again.')).toBeVisible()

  await page.getByRole('button', { name: /Studio flat/ }).click()
  await expect(page.getByRole('button', { name: /Studio flat/ })).toHaveAttribute(
    'aria-pressed',
    'true',
  )
  await expect(page.getByTestId('target-graph-title')).toHaveText('Studio flat')
  await expect(page.getByTestId('room-survey').getByText('Studio flat').first()).toBeVisible()

  await continueTo(page, 'Correction strength')
  await page.getByRole('button', { name: 'Design correction' }).click()
  await expect(page.getByRole('button', { name: 'Redesign' })).toBeVisible()
  await expect(page.getByTestId('survey-primary')).toBeEnabled()
})

test('switches, applies and saves a room target from the sound page', async ({ page }) => {
  await page.goto('/')
  await page.getByRole('tab', { name: 'EQ' }).click()
  await page.getByRole('button', { name: 'Target', exact: true }).click()

  const section = page.getByTestId('room-target-section')
  await expect(section).toBeVisible()
  await expect(page.getByTestId('room-target-bar')).toContainText('Applied · Living-room warm')

  await section.getByRole('button', { name: /Studio flat/ }).click()
  await expect(page.getByTestId('room-target-bar')).toContainText('Previewing · not applied')
  await page.getByRole('button', { name: 'Apply', exact: true }).click()
  await expect(page.getByText('Applied to Studio room.')).toBeVisible()
  await expect(page.getByTestId('room-target-bar')).toContainText('Applied · Studio flat')

  await section.getByRole('button', { name: 'Save as…' }).click()
  await section.getByRole('textbox', { name: 'Target name' }).fill('Movie night')
  await section.getByRole('button', { name: 'Save target' }).click()
  await expect(section.getByRole('button', { name: 'Movie night' })).toHaveAttribute(
    'aria-pressed',
    'true',
  )
})
