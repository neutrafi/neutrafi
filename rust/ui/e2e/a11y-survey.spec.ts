import AxeBuilder from '@axe-core/playwright'
import { expect, test, type Page } from '@playwright/test'
import { startDetailed } from './survey-helpers'

test.describe.configure({ timeout: 90_000 })

async function expectNoSeriousViolations(page: Page) {
  const results = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa']).analyze()
  const serious = results.violations.filter(
    (violation) => violation.impact === 'serious' || violation.impact === 'critical',
  )
  expect(
    serious.map((violation) => ({
      id: violation.id,
      impact: violation.impact,
      nodes: violation.nodes.map((node) => node.target.join(' ')).slice(0, 4),
    })),
  ).toEqual([])
}

test.beforeEach(async ({ page }) => {
  await page.goto('/')
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible()
  await page.getByRole('tab', { name: 'Calibrate' }).click()
  await expect(page.getByRole('heading', { name: 'Calibrate', exact: true })).toBeVisible()
})

test('survey mode choice and Quick steps have no serious or critical violations', async ({
  page,
}) => {
  await expectNoSeriousViolations(page)
  await page.getByRole('button', { name: 'New measurement' }).click()
  await expect(page.getByTestId('survey-mode-choice')).toBeVisible()
  await expectNoSeriousViolations(page)

  await page.getByTestId('survey-mode-quick').click()
  await expect(page.getByRole('heading', { name: 'Setup' })).toBeVisible()
  await expectNoSeriousViolations(page)
  await page.getByTestId('survey-primary').click()
  await expect(page.getByRole('heading', { name: 'Microphone' })).toBeVisible()
  await expectNoSeriousViolations(page)
  await page.getByTestId('survey-primary').click()
  await expect(page.getByRole('heading', { name: 'Level & noise' })).toBeVisible()
  await expectNoSeriousViolations(page)
  await page.getByRole('button', { name: 'Check level & continue' }).click()
  await expect(page.getByRole('heading', { name: 'Measuring' })).toBeVisible()
  await expectNoSeriousViolations(page)
  for (let index = 0; index < 3; index += 1) {
    const capture = page.getByRole('button', { name: 'Capture now' })
    await expect(capture).toBeEnabled()
    await capture.click()
  }
  await expect(page.getByRole('heading', { name: 'Review & apply' })).toBeVisible()
  await expectNoSeriousViolations(page)
  await page.getByTestId('survey-primary').click()
  await expect(page.getByRole('heading', { name: 'Verify' })).toBeVisible()
  await expect(page.getByTestId('verification-outcome')).toBeVisible()
  await expectNoSeriousViolations(page)
})

test('Detailed survey steps have no serious or critical violations', async ({ page }) => {
  await startDetailed(page)
  for (const heading of ['Microphone', 'Level & noise', 'Reference points', 'Sample points']) {
    await page.getByTestId('survey-primary').click()
    await expect(page.getByRole('heading', { name: heading })).toBeVisible()
    await expectNoSeriousViolations(page)
  }
  await page.getByRole('button', { name: 'Start capturing' }).click()
  for (let index = 0; index < 3; index += 1) {
    const capture = page.getByRole('button', { name: 'Capture now' })
    await expect(capture).toBeEnabled()
    await capture.click()
    await expect(page.getByTestId('survey-primary')).toBeEnabled()
  }
  await page.getByTestId('survey-primary').click()
  await expect(page.getByRole('heading', { name: 'Analysis' })).toBeVisible()
  await expect(page.getByTestId('room-analysis')).toBeVisible()
  await expectNoSeriousViolations(page)
  await page.getByTestId('survey-primary').click()
  await expect(page.getByRole('heading', { level: 1, name: 'Target' })).toBeVisible()
  await expectNoSeriousViolations(page)
  await page.getByTestId('survey-primary').click()
  await page.getByRole('button', { name: /Design correction|Redesign/ }).click()
  await expect(page.getByTestId('design-room')).toBeVisible()
  await expectNoSeriousViolations(page)
  await page.getByTestId('survey-primary').click()
  await expect(page.getByRole('heading', { name: 'Apply' })).toBeVisible()
  await expectNoSeriousViolations(page)
})
