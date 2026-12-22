import { expect, test } from '@playwright/test'
import { captureSpots, continueTo, startSurvey } from './survey-helpers'

test('picks a target in the survey and designs toward it', async ({ page }) => {
  await page.goto('/')
  await page.getByRole('tab', { name: 'Calibrate' }).click()
  await startSurvey(page)
  await continueTo(page, 'Find your speakers')
  await continueTo(page, 'Set your levels')
  await page.getByTestId('level-next').click()
  await expect(page.getByTestId('level-result')).toHaveAttribute('data-case', 'good')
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

test('makes a custom target from a REW file in the survey', async ({ page }) => {
  await page.goto('/')
  await page.getByRole('tab', { name: 'Calibrate' }).click()
  await startSurvey(page)
  await continueTo(page, 'Find your speakers')
  await continueTo(page, 'Set your levels')
  await page.getByTestId('level-next').click()
  await expect(page.getByTestId('level-result')).toHaveAttribute('data-case', 'good')
  await continueTo(page, 'Where do you listen?')
  await continueTo(page, 'Measure')
  await captureSpots(page, 0, 5)
  await page.getByTestId('stop-here').click()
  await expect(page.getByRole('heading', { level: 1, name: 'Results' })).toBeVisible()
  await continueTo(page, 'Choose your target')

  await page.getByRole('button', { name: 'Custom target' }).click()
  const editor = page.getByTestId('custom-target-editor')
  await expect(editor.getByText('Based on Living-room warm')).toBeVisible()
  await expect(editor.getByTestId('custom-target-point')).toHaveCount(8)

  await editor.getByTestId('custom-target-file').setInputFiles({
    name: 'House curve.txt',
    mimeType: 'text/plain',
    buffer: Buffer.from('* REW house curve\n20 6\n120 4\n1000 0\n20000 -3\n'),
  })
  await expect(editor.getByTestId('custom-target-point')).toHaveCount(4)
  await expect(editor.getByRole('slider', { name: '120 Hz, +4.0 dB' })).toBeVisible()
  await expect(editor.getByRole('textbox', { name: 'Name' })).toHaveValue('House curve')

  await editor.getByRole('slider', { name: '120 Hz, +4.0 dB' }).focus()
  await page.keyboard.press('ArrowUp')
  await expect(editor.getByRole('slider', { name: '120 Hz, +4.5 dB' })).toBeFocused()

  await editor.getByRole('button', { name: 'Save target' }).click()
  await expect(page.getByTestId('target-graph-title')).toHaveText('Custom')
  await expect(page.getByText('Custom · based on Living-room warm')).toBeVisible()

  await continueTo(page, 'Correction strength')
  await page.getByRole('button', { name: 'Design correction' }).click()
  await expect(page.getByRole('button', { name: 'Redesign' })).toBeVisible()
})

test('keeps the focused control above the bar with Apply', async ({ page }) => {
  await page.setViewportSize({ width: 1200, height: 750 })
  await page.goto('/')
  await page.getByRole('tab', { name: 'EQ' }).click()
  await page.getByRole('button', { name: 'Target', exact: true }).click()
  await page.getByRole('button', { name: /Studio flat/ }).press('Enter')
  const bar = page.getByTestId('room-target-bar')
  const focused: (string | null)[] = []
  while (!focused.includes('Apply') && focused.length < 20) {
    await page.keyboard.press('Tab')
    const [name, covered] = await bar.evaluate((element) => {
      const control = document.activeElement as HTMLElement
      const covers = control.getBoundingClientRect().bottom > element.getBoundingClientRect().top
      return [
        control.getAttribute('aria-label') ?? control.textContent,
        covers && !element.contains(control),
      ] as const
    })
    expect(covered, `${name} is behind the bar`).toBe(false)
    focused.push(name)
  }
  expect(focused).toEqual(expect.arrayContaining(['Bass', 'Treble', 'Save as…', 'Apply']))
})

test('shows the tick of a list beside the chosen entry', async ({ page }) => {
  await page.goto('/')
  await page.getByRole('tab', { name: 'EQ' }).click()
  await page.getByRole('button', { name: 'Target', exact: true }).click()
  await page.getByRole('combobox', { name: 'Compare with' }).click()
  const chosen = page.getByRole('option', { name: 'Studio flat' })
  const tick = await chosen.locator('svg').boundingBox()
  const text = await chosen.getByText('Studio flat').boundingBox()
  expect(tick && text && tick.x + tick.width).toBeLessThanOrEqual(text?.x ?? 0)
})
