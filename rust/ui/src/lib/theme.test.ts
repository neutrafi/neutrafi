import { describe, expect, it } from 'vitest'
import {
  ACCENT_PRESETS,
  applyAppearance,
  contrastReadout,
  deriveAccent,
  findAccentPreset,
  hasNativeGlass,
  interpolateThemeTokens,
  isHexColour,
  mixHex,
  normalizeHex,
  parseHex,
  resolveMode,
  wcagContrast,
  DEFAULT_ACCENT,
  DEFAULT_APPEARANCE,
  GLASS_TOKENS,
  loadAppearance,
  STORAGE_KEY,
  windowAlpha,
} from './theme'

describe('theme math', () => {
  it('computes WCAG contrast for black and white', () => {
    expect(wcagContrast('#000000', '#FFFFFF')).toBeCloseTo(21, 1)
    expect(wcagContrast('#FFFFFF', '#FFFFFF')).toBe(1)
    expect(wcagContrast('#1E5AC8', '#FFFFFF')).toBeGreaterThan(4.5)
  })

  it('mixes colours in sRGB', () => {
    expect(mixHex('#000000', '#FFFFFF', 0)).toBe('#000000')
    expect(mixHex('#000000', '#FFFFFF', 1)).toBe('#FFFFFF')
    expect(mixHex('#000000', '#FFFFFF', 0.5)).toBe('#808080')
  })

  it('derives the indigo accent with a safe foreground and surface separation', () => {
    const accent = deriveAccent('#5856D6', { mode: 'light', surface: '#F7F7F5' })
    expect(accent.accent).toBe('#5856D6')
    expect(accent.fg).toBe('#FFFFFF')
    expect(wcagContrast(accent.fg, accent.accent)).toBeGreaterThanOrEqual(4.5)
    expect(wcagContrast(accent.accent, '#F7F7F5')).toBeGreaterThanOrEqual(3)
    expect(wcagContrast(accent.hover, accent.fg)).toBeGreaterThanOrEqual(4.5)
    expect(wcagContrast(accent.pressed, accent.fg)).toBeGreaterThanOrEqual(4.5)
  })

  it('uses the authored dark seed for presets', () => {
    const accent = deriveAccent('#0A84FF', { mode: 'dark', surface: '#121413' })
    expect(accent.accent).toBe('#0A84FF')
    expect(accent.fg).toBe('#FFFFFF')
    expect(wcagContrast(accent.accent, '#121413')).toBeGreaterThanOrEqual(3)
  })

  it('auto-adjusts a custom accent that would fail contrast', () => {
    const accent = deriveAccent('#FFFF00', { mode: 'light', surface: '#F7F7F5' })
    expect(accent.accent).not.toBe('#FFFF00')
    expect(wcagContrast(accent.fg, accent.accent)).toBeGreaterThanOrEqual(4.5)
    expect(wcagContrast(accent.accent, '#F7F7F5')).toBeGreaterThanOrEqual(3)
  })

  it('keeps every preset label legible as large text and every accent visible on the surface', () => {
    // Approved values (FigCraft page 28 Liquid Glass, "Highlight colour" board). Some light and
    // dark label pairs sit under 4.5:1 (Blue light 4.02:1), which the design marks
    // AA large-only, so the guard is 3:1 here, not 4.5:1.
    for (const preset of ACCENT_PRESETS) {
      for (const mode of ['light', 'dark'] as const) {
        const surface = mode === 'light' ? '#F7F7F5' : '#121413'
        const accent = deriveAccent(preset.hex, { mode, surface })
        expect(
          wcagContrast(accent.fg, accent.accent),
          `${preset.name} ${mode} fg`,
        ).toBeGreaterThanOrEqual(3)
        expect(
          wcagContrast(accent.accent, surface),
          `${preset.name} ${mode} surface`,
        ).toBeGreaterThanOrEqual(3)
      }
    }
  })

  it('interpolates the text, border and surface roles, not chart series', () => {
    const zero = interpolateThemeTokens('light', 0)
    const hundred = interpolateThemeTokens('light', 100)
    const fifty = interpolateThemeTokens('light', 50)
    expect(zero['surface.base']).toBe('#FFFFFF')
    expect(hundred['surface.base']).toBe('#FFFFFF')
    expect(fifty['surface.base']).toBe('#FFFFFF')
    expect(zero['border.default']).toBe('#0000001F')
    expect(hundred['border.default']).toBe('#8A8A8A')
    expect(hundred['text.primary']).toBe('#000000')
    expect(Object.keys(fifty)).not.toContain('chart.series.corrected')
  })

  it('reports strong text and border ratios across the contrast range', () => {
    const low = contrastReadout('light', 0)
    const high = contrastReadout('light', 100)
    expect(high.text).toBeGreaterThanOrEqual(low.text)
    expect(low.text).toBeGreaterThanOrEqual(4.5)
    expect(high.text).toBeGreaterThanOrEqual(7)
    expect(high.border).toBeGreaterThanOrEqual(4.5)
  })

  it('keeps every GLASS_TOKENS neutral untinted', () => {
    for (const mode of ['light', 'dark'] as const) {
      for (const [role, value] of Object.entries(GLASS_TOKENS[mode])) {
        const rgb = parseHex(value)
        expect(rgb, `${mode} ${role} ${value}`).not.toBeNull()
        expect(rgb!.r, `${mode} ${role} ${value}`).toBe(rgb!.g)
        expect(rgb!.g, `${mode} ${role} ${value}`).toBe(rgb!.b)
      }
    }
  })

  it('applies native glass only where the OS has a material', () => {
    expect(hasNativeGlass('mac')).toBe(true)
    expect(hasNativeGlass('win')).toBe(true)
    expect(hasNativeGlass('linux')).toBe(false)
  })

  it('resolves system preference to a concrete mode', () => {
    expect(resolveMode('system', true)).toBe('dark')
    expect(resolveMode('system', false)).toBe('light')
    expect(resolveMode('dark', false)).toBe('dark')
    expect(resolveMode('light', true)).toBe('light')
  })

  it('loads the old saved Graphite accent as the new default Graphite', () => {
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify({ accent: '#3A3A3C' }))
    const loaded = loadAppearance()
    expect(loaded.accent).toBe(DEFAULT_ACCENT)
    expect(findAccentPreset(loaded.accent)?.name).toBe('Graphite')
  })

  it('validates and normalises hex colours', () => {
    expect(isHexColour('#abc')).toBe(true)
    expect(isHexColour('#1e5ac8')).toBe(true)
    expect(isHexColour('1e5ac8')).toBe(false)
    expect(normalizeHex('#abc')).toBe('#AABBCC')
    expect(normalizeHex('#12345')).toBeNull()
    expect(normalizeHex('#1234567')).toBeNull()
  })

  it('writes the appearance to the document root', () => {
    const root = document.documentElement
    const accent = applyAppearance(
      root,
      {
        ...DEFAULT_APPEARANCE,
        theme: 'light',
        accent: '#007AFF',
        contrast: 40,
        density: 'compact',
      },
      'light',
    )
    expect(root.dataset.theme).toBe('light')
    expect(root.dataset.mode).toBe('light')
    expect(root.dataset.contrast).toBe('40')
    expect(root.dataset.density).toBe('compact')
    expect(root.dataset.accent).toBe('blue')
    expect(root.style.getPropertyValue('--accent')).toBe(accent.accent)
    expect(root.style.getPropertyValue('--nf-color-surface-base')).toBeTruthy()
  })
})

describe('window transparency', () => {
  it('is solid at 0, lets the material through as it rises, and contrast pulls it back', () => {
    expect(windowAlpha('dark', 0, 0)).toBe(1)
    expect(windowAlpha('dark', 100, 0)).toBeCloseTo(0.3)
    expect(windowAlpha('light', 100, 0)).toBeCloseTo(0.4)
    expect(windowAlpha('dark', 50, 0)).toBeGreaterThan(windowAlpha('dark', 100, 0))
    expect(windowAlpha('dark', 100, 100)).toBe(1)
  })

  it('paints the window colour with that alpha and keeps older saved settings', () => {
    const root = document.createElement('div')
    applyAppearance(root, { ...DEFAULT_APPEARANCE, transparency: 0 }, 'dark')
    expect(root.style.getPropertyValue('--nf-color-surface-window')).toMatch(/^#[0-9A-F]{6}$/)
    applyAppearance(root, { ...DEFAULT_APPEARANCE, transparency: 100 }, 'dark')
    expect(root.style.getPropertyValue('--nf-color-surface-window')).toMatch(/^#[0-9A-F]{6}4D$/)
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify({ theme: 'dark', contrast: 10 }))
    expect(loadAppearance().transparency).toBe(DEFAULT_APPEARANCE.transparency)
  })
})
