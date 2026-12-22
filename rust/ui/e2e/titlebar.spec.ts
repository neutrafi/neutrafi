import { expect, test, type Page } from '@playwright/test'

interface Box {
  x: number
  y: number
  width: number
  height: number
}

function overlaps(a: Box, b: Box): boolean {
  return (
    a.x < b.x + b.width - 0.5 &&
    b.x < a.x + a.width - 0.5 &&
    a.y < b.y + b.height - 0.5 &&
    b.y < a.y + a.height - 0.5
  )
}

async function boxes(page: Page, selectors: string[]): Promise<Array<{ name: string; box: Box }>> {
  const result: Array<{ name: string; box: Box }> = []
  for (const selector of selectors) {
    const locator = page.locator(selector)
    const count = await locator.count()
    for (let index = 0; index < count; index += 1) {
      const box = await locator.nth(index).boundingBox()
      expect(box, selector).not.toBeNull()
      result.push({ name: `${selector}[${index}]`, box: box! })
    }
  }
  return result
}

async function expectNoOverlap(page: Page, selectors: string[]) {
  const entries = await boxes(page, selectors)
  for (let left = 0; left < entries.length; left += 1) {
    for (let right = left + 1; right < entries.length; right += 1) {
      expect(
        overlaps(entries[left].box, entries[right].box),
        `${entries[left].name} overlaps ${entries[right].name}`,
      ).toBe(false)
    }
  }
}

const HEADER_SELECTORS = [
  '.nf-titlebar-row > :first-child',
  '.nf-titlebar-row > .nf-tablist',
  '.nf-titlebar-row > .nf-toolgroup',
]

for (const frame of ['win', 'linux'] as const) {
  for (const width of [960, 1180]) {
    test(`${frame} header fits at ${width}px without overlaps`, async ({ page }) => {
      await page.setViewportSize({ width, height: 760 })
      await page.goto(`/?frame=${frame}`)
      await expect(page.getByTestId('app-shell')).toBeVisible()
      await expect(page.locator('.nf-window-controls')).toBeVisible()

      const row = await page.locator('.nf-titlebar-row').boundingBox()
      expect(row?.height).toBeCloseTo(frame === 'win' ? 48 : 46, 0)
      const brand = await page.locator('.nf-titlebar-row > :first-child').boundingBox()
      expect(brand?.x).toBeCloseTo(16, 0)
      const tools = await page.locator('.nf-toolgroup').boundingBox()
      expect(tools!.x + tools!.width).toBeCloseTo(width - 150, 0)

      await expect(page.getByRole('tab')).toHaveCount(7)
      for (const tab of await page.getByRole('tab').all()) {
        await expect(tab).toBeVisible()
        const box = await tab.boundingBox()
        expect(box).not.toBeNull()
        expect(box!.x).toBeGreaterThanOrEqual(0)
        expect(box!.x + box!.width).toBeLessThanOrEqual(width)
      }
      await expect(page.getByTestId('profile-chip')).toBeVisible()
      await expect(page.getByTestId('status-badge')).toBeVisible()
      await expect(page.getByTestId('settings-gear')).toBeVisible()

      await expectNoOverlap(page, [...HEADER_SELECTORS, '.nf-window-control'])
      await expectNoOverlap(page, [
        '.nf-toolgroup [data-testid="profile-chip"]',
        '.nf-toolgroup [data-testid="status-badge"]',
        '.nf-toolgroup [data-testid="settings-gear"]',
        '.nf-window-control',
      ])
    })
  }

  test(`${frame} shows the longest status text at 960px without overlaps`, async ({ page }) => {
    await page.setViewportSize({ width: 960, height: 760 })
    await page.goto(`/?frame=${frame}`)
    await expect(page.getByTestId('app-shell')).toBeVisible()
    // A long profile name in the status is cut, and its first word stays.
    const mainSwitch = page.getByRole('switch', { name: 'Neutrafi' })
    if (await mainSwitch.isChecked()) await mainSwitch.click()
    await expect(page.getByTestId('status-badge')).toContainText('Off · Original sound')
    await expectNoOverlap(page, [...HEADER_SELECTORS, '.nf-window-control'])
  })

  test(`${frame} keeps window buttons clickable while a dialog is open`, async ({ page }) => {
    await page.setViewportSize({ width: 960, height: 760 })
    await page.goto(`/?frame=${frame}&onboarding=1`)
    await expect(page.getByTestId('onboarding-wizard')).toBeVisible()
    await page.evaluate(() => {
      document.body.style.pointerEvents = 'none'
    })
    const focusedBefore = await page.evaluate(() => document.activeElement?.outerHTML ?? '')
    for (const name of ['Minimize', 'Maximize', 'Close']) {
      await page.getByRole('button', { name, exact: true }).click()
      expect(await page.evaluate(() => document.activeElement?.outerHTML ?? '')).toBe(focusedBefore)
    }
    await expect(page.getByTestId('onboarding-wizard')).toBeVisible()
  })
}

for (const frame of ['mac', 'win', 'linux'] as const) {
  test(`${frame} keeps every tab whole beside long names`, async ({ page }) => {
    await page.goto(frame === 'mac' ? '/' : `/?frame=${frame}`)
    await expect(page.getByTestId('app-shell')).toBeVisible()
    await page.evaluate((mac) => {
      if (mac) Object.assign(document.documentElement.dataset, { os: 'mac', glass: 'native' })
      const name = document.querySelector('[data-testid="output-name"]')!
      name.textContent = 'External headphone amplifier'
      name.nextElementSibling!.textContent = 'Studio room with a long name · Measured today'
      const status = document.querySelector('[data-testid="status-badge"]')!
      status.lastElementChild!.textContent = 'On · Studio room with a long name'
    }, frame === 'mac')
    for (const width of [960, 1149, 1150, 1180, 1280, 1600]) {
      await page.setViewportSize({ width, height: 760 })
      const cut = await page
        .locator('.nf-titlebar .nf-tablist')
        .evaluate((list) => list.scrollWidth - list.clientWidth)
      expect(cut, `tabs cut at ${width}px`).toBeLessThanOrEqual(0)
      await expectNoOverlap(page, HEADER_SELECTORS)
      const chip = await page.getByTestId('profile-chip').boundingBox()
      expect(chip!.width, `chip at ${width}px`).toBeGreaterThanOrEqual(120)
    }
  })
}

test('Settings title bar rows update the preview frame immediately', async ({ page }) => {
  await page.setViewportSize({ width: 960, height: 760 })
  await page.goto('/?frame=win')
  await page.getByRole('tab', { name: 'Settings' }).click()
  const titleBar = page.getByRole('group', { name: 'Title bar' })
  const buttons = page.getByRole('group', { name: 'Window buttons' })
  await titleBar.getByRole('button', { name: 'System' }).click()
  await expect(page.locator('.nf-window-control')).toHaveCount(0)
  await expect(page.locator('.nf-window-controls')).toHaveCount(0)
  await expect(page.locator('html')).not.toHaveAttribute('data-frame', 'win')
  await titleBar.getByRole('button', { name: 'Neutrafi' }).click()
  await expect(page.locator('.nf-window-control')).toHaveCount(3)
  await expect(page.locator('html')).toHaveAttribute('data-frame', 'win')
  await buttons.getByRole('button', { name: 'Left' }).click()
  await expect(page.locator('.nf-window-control').first()).toHaveAttribute(
    'data-window-control',
    'close',
  )
  await expect(page.locator('.nf-window-control-group[data-side="left"]')).toHaveCount(1)
})

for (const [frame, search] of [
  ['win', '?frame=win&buttons=left'],
  ['linux', '?frame=linux&buttons=left'],
  ['linux', '?frame=linux&layout=close:minimize,maximize'],
] as const) {
  test(`${frame} left-side buttons keep the brand clear (${search})`, async ({ page }) => {
    await page.setViewportSize({ width: 960, height: 760 })
    await page.goto(`/${search}`)
    await expect(page.getByTestId('app-shell')).toBeVisible()
    const buttons = page.locator('.nf-window-control')
    const kinds = await buttons.evaluateAll((elements) =>
      elements.map((element) => element.getAttribute('data-window-control')),
    )
    expect(kinds).toContain('close')
    expect(kinds).toContain('minimize')
    expect(kinds).toContain('maximize')
    const brand = await page.locator('.nf-titlebar-row > :first-child').boundingBox()
    expect(brand!.x).toBeGreaterThan(40)
    await expectNoOverlap(page, [...HEADER_SELECTORS, '.nf-window-control'])
    const left = page.locator('.nf-window-control-group[data-side="left"] .nf-window-control')
    const leftOrder = await left.evaluateAll((elements) =>
      elements.map((element) => element.getAttribute('data-window-control')),
    )
    if (leftOrder.length === 3) {
      expect(leftOrder).toEqual(['close', 'minimize', 'maximize'])
      const close = await left.nth(0).boundingBox()
      expect(close!.x).toBeCloseTo(frame === 'win' ? 0 : 16, 0)
    }
  })
}
