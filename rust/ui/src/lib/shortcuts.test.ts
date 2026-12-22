import { afterEach, describe, expect, it, vi } from 'vitest'
import {
  SHORTCUT_CHOICES,
  buildShortcutCommand,
  describeShortcut,
  keyParts,
  keysFromKeyboardEvent,
} from './shortcuts'

const TARGETS = {
  outputs: [{ id: 'id-1', name: 'Desk Speakers' }],
  profiles: [{ id: 'id-1', name: 'Studio' }],
  apps: [{ id: 'id-1', name: 'Music' }],
}

describe('shortcut commands', () => {
  it('reads every choice of the picker back in its own words', () => {
    for (const { value, label, target } of SHORTCUT_CHOICES) {
      const words = target ? label.replace('…', ` ${TARGETS[target][0].name}`) : label
      expect(describeShortcut(buildShortcutCommand(value, 'id-1'), TARGETS)).toBe(words)
    }
  })

  it('writes the compare pair switch as its command line command', () => {
    expect(SHORTCUT_CHOICES).toContainEqual({
      value: 'output.switch_pair',
      label: 'Switch compare pair',
    })
    expect(buildShortcutCommand('output.switch_pair')).toBe('output switch-pair')
  })
})

describe('recorded keys', () => {
  afterEach(() => vi.restoreAllMocks())

  const record = (agent: string, key: string, code: string) => {
    vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue(agent)
    const input = { key, code, ctrlKey: true, altKey: false, shiftKey: false, metaKey: false }
    return keysFromKeyboardEvent(input).keys
  }
  const linux = 'Mozilla/5.0 (X11; Linux x86_64)'
  const windows = 'Mozilla/5.0 (Windows NT 10.0; Win64; x64)'
  const mac = 'Mozilla/5.0 (Macintosh; Intel Mac OS X 14_2)'

  it('records the letter a French keyboard types, as Windows and Linux register it', () => {
    for (const agent of [linux, windows]) {
      expect(record(agent, 'a', 'KeyQ')).toBe('Ctrl+A')
      // The digit row types "&" without Shift and still holds the 1.
      expect(record(agent, '&', 'Digit1')).toBe('Ctrl+1')
    }
    // macOS registers the place of the key.
    expect(record(mac, 'a', 'KeyQ')).toBe('Ctrl+Q')
  })

  it('names the modifiers as the keyboard of this computer prints them', () => {
    const shown = (agent: string) => {
      vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue(agent)
      const bare = { key: 'o', ctrlKey: false, altKey: false, shiftKey: false, metaKey: false }
      return [keyParts('Alt+Super+O').join(' '), keysFromKeyboardEvent(bare).error]
    }
    expect(shown(mac)).toEqual(['Option ⌘ O', 'A shortcut needs Ctrl, Option or ⌘.'])
    expect(shown(windows)).toEqual(['Alt Win O', 'A shortcut needs Ctrl, Alt or Win.'])
    expect(shown(linux)).toEqual(['Alt Super O', 'A shortcut needs Ctrl, Alt or Super.'])
  })

  it('falls back to the place of a key that types no Latin letter', () => {
    expect(record(linux, 'щ', 'KeyO')).toBe('Ctrl+O')
    expect(record(windows, '@', 'KeyQ')).toBe('Ctrl+Q')
  })
})
