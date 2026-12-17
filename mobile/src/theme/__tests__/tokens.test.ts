import { ACCENTS, contrast, makeTheme, type AccentName, type ThemeMode } from '../tokens'

// React Native's own parsers: an empty result means the style is dropped on device.
// eslint-disable-next-line @typescript-eslint/no-require-imports
const processBackgroundImage = require('react-native/Libraries/StyleSheet/processBackgroundImage')
  .default as (value: string) => unknown[]
// eslint-disable-next-line @typescript-eslint/no-require-imports
const processBoxShadow = require('react-native/Libraries/StyleSheet/processBoxShadow').default as (
  value: string,
) => unknown[]

const modes: ThemeMode[] = ['dark', 'light']
const accents = Object.keys(ACCENTS) as AccentName[]
const layers = (count: string) => count.split(/,(?![^(]*\))/).length

describe('Liquid Glass tokens', () => {
  it('defaults to Graphite', () => {
    expect(makeTheme('dark').accentName).toBe('Graphite')
    expect(makeTheme('light').color.accent).toBe('#111111')
    expect(makeTheme('dark').color.accent).toBe('#FFFFFF')
    expect(makeTheme('dark').color.base).toBe('#000000')
    expect(makeTheme('light').color.base).toBe('#FFFFFF')
  })

  it('keeps the tab bar and picker sheet fills opaque in both modes', () => {
    for (const mode of modes) {
      const bar = makeTheme(mode).glass.bar
      expect(bar.fill).not.toMatch(/[0-9A-F]{8}\b/)
      expect(bar.color).toMatch(/^#[0-9A-F]{6}$/)
    }
    expect(makeTheme('dark').glass.bar.fill).toBe('linear-gradient(180deg, #1F1F1F, #121212)')
    expect(makeTheme('light').glass.bar.fill).toBe('linear-gradient(180deg, #FFFFFF, #F5F5F5)')
  })

  it('keeps the on knob visible on the white Graphite accent and light elsewhere', () => {
    expect(makeTheme('dark', 'Graphite').glass.thumbOn).toContain('#3A3A3A')
    expect(makeTheme('dark', 'Blue').glass.thumbOn).toContain('#FFFFFF')
    expect(makeTheme('light', 'Graphite').glass.thumbOn).toContain('#FFFFFF')
  })

  for (const mode of modes) {
    for (const accent of accents) {
      const theme = makeTheme(mode, accent)

      it(`${mode} ${accent}: every gradient and shadow parses on React Native`, () => {
        const gradients = [
          theme.glass.backdrop,
          theme.glass.card.fill,
          theme.glass.control.fill,
          theme.glass.bar.fill,
          theme.glass.accentFill,
          theme.glass.thumb,
        ]
        for (const value of gradients)
          expect(processBackgroundImage(value)).toHaveLength(layers(value))
        const shadows = [
          theme.glass.card.shadow,
          theme.glass.control.shadow,
          theme.glass.bar.shadow,
          theme.glass.well.shadow,
          theme.glass.accentShadow,
          theme.glass.thumbShadow,
        ]
        for (const value of shadows) expect(processBoxShadow(value)).toHaveLength(layers(value))
      })

      it(`${mode} ${accent}: accent reads against the backdrop and its label`, () => {
        expect(contrast(theme.color.accentInk, theme.color.base)).toBeGreaterThanOrEqual(3)
        expect(contrast(theme.color.onAccent, theme.color.accent)).toBeGreaterThanOrEqual(3)
      })
    }

    it(`${mode}: text keeps AA on the backdrop`, () => {
      const theme = makeTheme(mode)
      for (const ink of [
        theme.color.ink,
        theme.color.inkSecondary,
        theme.color.inkTertiary,
        theme.color.live,
        theme.color.warning,
        theme.color.danger,
      ]) {
        expect(contrast(ink, theme.color.base)).toBeGreaterThanOrEqual(4.5)
      }
    })
  }
})
