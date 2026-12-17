import { describe, expect, it } from 'vitest'
import {
  chromeStateForConfig,
  headerInsets,
  layoutFor,
  parseGtkDecorationLayout,
  previewChromeState,
  resolveFrameTarget,
} from './windowChrome'

describe('parseGtkDecorationLayout', () => {
  it('follows the sides and buttons of GTK decoration layouts', () => {
    expect(parseGtkDecorationLayout('appmenu:close')).toEqual({
      left: [],
      right: ['close'],
    })
    expect(parseGtkDecorationLayout('close,minimize,maximize:')).toEqual({
      left: ['close', 'minimize', 'maximize'],
      right: [],
    })
    expect(parseGtkDecorationLayout('close:minimize,maximize')).toEqual({
      left: ['close'],
      right: ['minimize', 'maximize'],
    })
    expect(parseGtkDecorationLayout(':')).toEqual({ left: [], right: [] })
    expect(parseGtkDecorationLayout('menu:icon,spacer,minimize,close')).toEqual({
      left: [],
      right: ['minimize', 'close'],
    })
  })

  it('uses minimise, maximise, close on the right without a setting', () => {
    for (const unset of [null, undefined, 'menu:close']) {
      expect(parseGtkDecorationLayout(unset)).toEqual({
        left: [],
        right: ['minimize', 'maximize', 'close'],
      })
    }
  })
})

describe('layoutFor', () => {
  it('places all three buttons on fixed sides and follows auto per OS', () => {
    expect(layoutFor('linux', 'left', 'close:')).toEqual({
      left: ['close', 'minimize', 'maximize'],
      right: [],
    })
    expect(layoutFor('win', 'right', ':')).toEqual({
      left: [],
      right: ['minimize', 'maximize', 'close'],
    })
    expect(layoutFor('win', 'auto', null)).toEqual({
      left: [],
      right: ['minimize', 'maximize', 'close'],
    })
    expect(layoutFor('linux', 'auto', 'close:')).toEqual({ left: ['close'], right: [] })
    expect(layoutFor('linux', 'auto', null)).toEqual({
      left: [],
      right: ['minimize', 'maximize', 'close'],
    })
  })
})

describe('header and preview helpers', () => {
  it('reserves space for the sides and buttons really used', () => {
    expect(headerInsets('win', [], ['minimize', 'maximize', 'close'])).toEqual({
      left: 16,
      right: 150,
    })
    expect(headerInsets('win', ['close', 'minimize', 'maximize'], [])).toEqual({
      left: 150,
      right: 20,
    })
    expect(headerInsets('linux', [], ['close'])).toEqual({ left: 16, right: 86 })
    expect(headerInsets('linux', ['close'], ['minimize', 'maximize'])).toEqual({
      left: 86,
      right: 118,
    })
    expect(headerInsets('mac', ['close', 'minimize', 'maximize'], [])).toEqual({
      left: 96,
      right: 20,
    })
    expect(headerInsets('mac', [], ['minimize', 'maximize', 'close'])).toEqual({
      left: 20,
      right: 96,
    })
    expect(headerInsets('mac', [], [])).toEqual({ left: 20, right: 20 })
  })

  it('uses the overlay frame on macOS only inside the desktop app', () => {
    expect(resolveFrameTarget(false, 'linux', 'main', '')).toBeNull()
    expect(resolveFrameTarget(false, 'linux', 'main', '?platform=win')).toBeNull()
    expect(resolveFrameTarget(false, 'linux', 'main', '?frame=win')).toBe('win')
    expect(resolveFrameTarget(false, 'linux', 'main', '?frame=linux')).toBe('linux')
    expect(resolveFrameTarget(true, 'mac', 'main', '?frame=win')).toBe('mac')
    expect(resolveFrameTarget(true, 'mac', 'popover', '')).toBeNull()
    expect(resolveFrameTarget(true, 'win', 'main', '')).toBe('win')
    expect(resolveFrameTarget(true, 'linux', 'main', '')).toBe('linux')
    expect(resolveFrameTarget(true, 'linux', 'popover', '')).toBeNull()
  })

  it('builds preview states with test parameters and hides system title bars', () => {
    expect(previewChromeState('?frame=win')).toEqual({
      title_bar: 'neutrafi',
      policy: 'auto',
      left: [],
      right: ['minimize', 'maximize', 'close'],
    })
    expect(previewChromeState('?frame=linux&layout=close:')).toEqual({
      title_bar: 'neutrafi',
      policy: 'auto',
      left: ['close'],
      right: [],
    })
    expect(previewChromeState('?frame=win&buttons=left')?.left).toEqual([
      'close',
      'minimize',
      'maximize',
    ])
    expect(previewChromeState('/')).toBeNull()
    expect(previewChromeState('?frame=win', { title_bar: 'system', buttons: 'left' })).toEqual({
      title_bar: 'system',
      policy: 'left',
      left: [],
      right: [],
    })
    expect(
      previewChromeState('?frame=win', { title_bar: 'neutrafi', buttons: 'left' })?.left,
    ).toEqual(['close', 'minimize', 'maximize'])
    expect(chromeStateForConfig({ title_bar: 'system', buttons: 'left' }, 'win')).toEqual({
      title_bar: 'system',
      policy: 'left',
      left: [],
      right: [],
    })
  })
})
