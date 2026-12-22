import { describe, expect, it } from 'vitest'
import { SHORTCUT_CHOICES, buildShortcutCommand, describeShortcut } from './shortcuts'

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

  it('writes the A/B switch as its command line command', () => {
    expect(SHORTCUT_CHOICES).toContainEqual({
      value: 'output.switch_ab',
      label: 'Switch A/B output',
    })
    expect(buildShortcutCommand('output.switch_ab')).toBe('output switch-ab')
  })
})
