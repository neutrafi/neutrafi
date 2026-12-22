/** Command grammar and recorder keys for system-wide shortcuts. */
import { osFromUserAgent } from './theme'

export type ShortcutChoice =
  | 'output.next'
  | 'output.previous'
  | 'output.set'
  | 'output.switch_pair'
  | 'volume.up'
  | 'volume.down'
  | 'mute.toggle'
  | 'neutrafi.toggle'
  | 'profile.use'
  | 'app.mute'
  | 'open'

export type ShortcutTargetKind = 'outputs' | 'profiles' | 'apps'

export interface ShortcutChoiceOption {
  value: ShortcutChoice
  label: string
  target?: ShortcutTargetKind
}

export const SHORTCUT_CHOICES: ReadonlyArray<ShortcutChoiceOption> = [
  { value: 'output.next', label: 'Next output' },
  { value: 'output.previous', label: 'Previous output' },
  { value: 'output.set', label: 'Switch to output…', target: 'outputs' },
  { value: 'output.switch_pair', label: 'Switch compare pair' },
  { value: 'volume.up', label: 'Volume up' },
  { value: 'volume.down', label: 'Volume down' },
  { value: 'mute.toggle', label: 'Mute on or off' },
  { value: 'neutrafi.toggle', label: 'Turn Neutrafi on or off' },
  { value: 'profile.use', label: 'Use Profile…', target: 'profiles' },
  { value: 'app.mute', label: 'Mute app…', target: 'apps' },
  { value: 'open', label: 'Open Neutrafi' },
]

interface ShortcutTarget {
  id: string
  name: string
}

export interface ShortcutTargets {
  outputs: ReadonlyArray<ShortcutTarget>
  profiles: ReadonlyArray<ShortcutTarget>
  apps: ReadonlyArray<ShortcutTarget>
}

export function choiceOption(choice: ShortcutChoice): ShortcutChoiceOption {
  return SHORTCUT_CHOICES.find((option) => option.value === choice) ?? SHORTCUT_CHOICES[0]
}

export function targetKindFor(choice: ShortcutChoice): ShortcutTargetKind | null {
  return choiceOption(choice).target ?? null
}

export function targetOptions(targets: ShortcutTargets, kind: ShortcutTargetKind) {
  return targets[kind]
}

function shellQuote(value: string): string {
  if (/^[A-Za-z0-9_@%+=:,./-]+$/.test(value)) return value
  return `'${value.replaceAll("'", `'\\''`)}'`
}

export function buildShortcutCommand(choice: ShortcutChoice, target = ''): string {
  switch (choice) {
    case 'output.next':
      return 'output next'
    case 'output.previous':
      return 'output previous'
    case 'output.set':
      return `output set ${shellQuote(target)}`
    case 'output.switch_pair':
      return 'output switch-pair'
    case 'volume.up':
      return 'volume up'
    case 'volume.down':
      return 'volume down'
    case 'mute.toggle':
      return 'mute toggle'
    case 'neutrafi.toggle':
      return 'toggle'
    case 'profile.use':
      return `profile use ${shellQuote(target)}`
    case 'app.mute':
      return `app mute ${shellQuote(target)} toggle`
    case 'open':
      return 'open'
  }
}

/** Split a command like a shell, for reading hand-written entries. */
function splitCommand(text: string): string[] | null {
  const words: string[] = []
  let word = ''
  let quote: '"' | "'" | null = null
  let started = false
  for (let index = 0; index < text.length; index += 1) {
    const character = text[index]
    if (quote) {
      if (character === quote) {
        quote = null
      } else if (character === '\\' && quote === '"' && index + 1 < text.length) {
        index += 1
        word += text[index]
      } else {
        word += character
      }
      started = true
      continue
    }
    if (character === "'" || character === '"') {
      quote = character
      started = true
    } else if (character === '\\' && index + 1 < text.length) {
      index += 1
      word += text[index]
      started = true
    } else if (/\s/.test(character)) {
      if (started) {
        words.push(word)
        word = ''
        started = false
      }
    } else {
      word += character
      started = true
    }
  }
  if (quote) return null
  if (started) words.push(word)
  return words
}

interface ParsedShortcutCommand {
  choice: ShortcutChoice
  target?: string
}

function parseShortcutCommand(command: string): ParsedShortcutCommand | null {
  const words = splitCommand(command)
  if (!words || words.length === 0) return null
  if (words.length === 1 && words[0] === 'open') return { choice: 'open' }
  if (words.length === 1 && words[0] === 'toggle') return { choice: 'neutrafi.toggle' }
  if (words.length === 2) {
    const key = `${words[0]} ${words[1]}`
    if (key === 'output next') return { choice: 'output.next' }
    if (key === 'output previous') return { choice: 'output.previous' }
    if (key === 'output switch-pair') return { choice: 'output.switch_pair' }
    if (key === 'volume up') return { choice: 'volume.up' }
    if (key === 'volume down') return { choice: 'volume.down' }
    if (key === 'mute toggle') return { choice: 'mute.toggle' }
  }
  if (words.length === 3) {
    if (words[0] === 'output' && words[1] === 'set') {
      return { choice: 'output.set', target: words[2] }
    }
    if (words[0] === 'profile' && words[1] === 'use') {
      return { choice: 'profile.use', target: words[2] }
    }
  }
  if (words.length === 4 && words[0] === 'app' && words[1] === 'mute' && words[3] === 'toggle') {
    return { choice: 'app.mute', target: words[2] }
  }
  return null
}

function resolveTarget(targets: ShortcutTargets, kind: ShortcutTargetKind, id: string): string {
  return targets[kind].find((target) => target.id === id)?.name ?? id
}

export function describeShortcut(command: string, targets: ShortcutTargets): string {
  const parsed = parseShortcutCommand(command)
  if (!parsed) return command
  switch (parsed.choice) {
    case 'output.next':
      return 'Next output'
    case 'output.previous':
      return 'Previous output'
    case 'output.set':
      return `Switch to output ${resolveTarget(targets, 'outputs', parsed.target ?? '')}`
    case 'output.switch_pair':
      return 'Switch compare pair'
    case 'volume.up':
      return 'Volume up'
    case 'volume.down':
      return 'Volume down'
    case 'mute.toggle':
      return 'Mute on or off'
    case 'neutrafi.toggle':
      return 'Turn Neutrafi on or off'
    case 'profile.use':
      return `Use Profile ${resolveTarget(targets, 'profiles', parsed.target ?? '')}`
    case 'app.mute':
      return `Mute app ${resolveTarget(targets, 'apps', parsed.target ?? '')}`
    case 'open':
      return 'Open Neutrafi'
  }
}

/** What the keyboard of this computer calls a modifier that has another name in the file. */
export function modifierName(name: string): string {
  const os = osFromUserAgent(navigator.userAgent)
  if (os === 'mac') return { Alt: 'Option', Super: '⌘' }[name] ?? name
  return os === 'win' && name === 'Super' ? 'Win' : name
}

export function keyParts(keys: string): string[] {
  return keys
    .split('+')
    .map((part) => modifierName(part.trim()))
    .filter(Boolean)
}

interface KeyInput {
  key: string
  code?: string
  ctrlKey: boolean
  altKey: boolean
  shiftKey: boolean
  metaKey: boolean
}

const NAMED_KEYS: Record<string, string> = {
  ArrowUp: 'Up',
  ArrowDown: 'Down',
  ArrowLeft: 'Left',
  ArrowRight: 'Right',
  Up: 'Up',
  Down: 'Down',
  Left: 'Left',
  Right: 'Right',
  ' ': 'Space',
  Spacebar: 'Space',
  Space: 'Space',
  Tab: 'Tab',
  Enter: 'Enter',
  Escape: 'Escape',
  Home: 'Home',
  End: 'End',
  PageUp: 'PageUp',
  PageDown: 'PageDown',
  Insert: 'Insert',
  Delete: 'Delete',
}

const NAMED_CODES: Record<string, string> = {
  ArrowUp: 'Up',
  ArrowDown: 'Down',
  ArrowLeft: 'Left',
  ArrowRight: 'Right',
  Space: 'Space',
  Tab: 'Tab',
  Enter: 'Enter',
  Escape: 'Escape',
  Home: 'Home',
  End: 'End',
  PageUp: 'PageUp',
  PageDown: 'PageDown',
  Insert: 'Insert',
  Delete: 'Delete',
  Backquote: 'Backquote',
  Minus: 'Minus',
  Equal: 'Equal',
  BracketLeft: 'BracketLeft',
  BracketRight: 'BracketRight',
  Backslash: 'Backslash',
  Semicolon: 'Semicolon',
  Quote: 'Quote',
  Comma: 'Comma',
  Period: 'Period',
  Slash: 'Slash',
  IntlBackslash: 'IntlBackslash',
}

function keyName(input: KeyInput): string | null {
  const code = input.code ?? ''
  // Windows and Linux register the key that types this letter, macOS the key at
  // this place on a US keyboard. On AZERTY those are not the same key.
  if (/^[a-z]$/i.test(input.key) && osFromUserAgent(navigator.userAgent) !== 'mac') {
    return input.key.toUpperCase()
  }
  if (/^Key[A-Z]$/.test(code)) return code.slice(3)
  if (/^Digit[0-9]$/.test(code)) return code.slice(5)
  if (/^F([1-9]|1[0-9]|2[0-4])$/.test(code)) return code
  if (NAMED_CODES[code]) return NAMED_CODES[code]

  const key = input.key
  if (/^[a-zA-Z]$/.test(key)) return key.toUpperCase()
  if (/^[0-9]$/.test(key)) return key
  if (/^F([1-9]|1[0-9]|2[0-4])$/i.test(key)) return key.toUpperCase()
  if (NAMED_KEYS[key]) return NAMED_KEYS[key]
  const punctuation: Record<string, string> = {
    '`': 'Backquote',
    '-': 'Minus',
    '=': 'Equal',
    '[': 'BracketLeft',
    ']': 'BracketRight',
    '\\': 'Backslash',
    ';': 'Semicolon',
    "'": 'Quote',
    ',': 'Comma',
    '.': 'Period',
    '/': 'Slash',
  }
  return punctuation[key] ?? null
}

function modifierOnly(input: KeyInput): boolean {
  return ['Control', 'Alt', 'Shift', 'Meta', 'OS', 'AltGraph', 'CapsLock'].includes(input.key)
}

export interface RecordedKeys {
  keys?: string
  error?: string
  incomplete?: boolean
}

export function keysFromKeyboardEvent(input: KeyInput): RecordedKeys {
  if (modifierOnly(input)) return { incomplete: true }
  const name = keyName(input)
  if (!name) return { error: 'That key cannot be used in a shortcut.' }
  const parts: string[] = []
  if (input.ctrlKey) parts.push('Ctrl')
  if (input.altKey) parts.push('Alt')
  if (input.shiftKey) parts.push('Shift')
  if (input.metaKey) parts.push('Super')
  // Shift alone would take capital letters away from every other app.
  const modified = input.ctrlKey || input.altKey || input.metaKey
  const functionKey = /^F(1[3-9]|2[0-4])$/.test(name) || (input.shiftKey && /^F\d+$/.test(name))
  if (!modified && !functionKey) {
    return {
      error: `A shortcut needs Ctrl, ${modifierName('Alt')} or ${modifierName('Super')}.`,
    }
  }
  parts.push(name)
  return { keys: parts.join('+') }
}
