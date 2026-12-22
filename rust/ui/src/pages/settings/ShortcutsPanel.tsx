import { useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent } from 'react'
import { Button } from '@/components/ui/button'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import { profileList } from '@/lib/api'
import { getAppsState } from '@/lib/appsApi'
import { getConfig, setConfigSection, subscribeConfigChanges } from '@/lib/configApi'
import type { ConfigSnapshot } from '@/lib/configTypes'
import { getOutputsState } from '@/lib/outputsApi'
import {
  SHORTCUT_CHOICES,
  buildShortcutCommand,
  choiceOption,
  describeShortcut,
  keysFromKeyboardEvent,
  keyParts,
  targetKindFor,
  targetOptions,
  type ShortcutChoice,
  type ShortcutTargets,
} from '@/lib/shortcuts'
import {
  getShortcutsState,
  setShortcutsPaused,
  subscribeShortcutsChanges,
  type ShortcutsState,
} from '@/lib/shortcutsApi'
import { osFromUserAgent } from '@/lib/theme'
import { SettingsCard, SettingsPanel, messageOf } from './SettingsParts'

const appShortcuts = (
  command: string,
): ReadonlyArray<{
  title: string
  rows: ReadonlyArray<{ keys: string[]; does: string }>
}> => [
  {
    title: 'Navigation',
    rows: [
      {
        keys: [command, '1–7'],
        does: 'Go to Home, Calibrate, EQ, Check, Apps, Outputs, Settings',
      },
      { keys: ['←', '→'], does: 'Move between tabs when the tab bar has focus' },
      { keys: ['Home', 'End'], does: 'First or last tab when the tab bar has focus' },
    ],
  },
  {
    title: 'Correction',
    rows: [
      { keys: ['Space', 'B'], does: 'Hold to hear the original sound; release to go back' },
      { keys: ['Hold 0.6 s'], does: 'Keep the original sound after you let go' },
    ],
  },
  {
    title: 'EQ page',
    rows: [
      { keys: [command, 'Z'], does: 'Undo the last change of the EQ' },
      { keys: [command, 'Shift', 'Z'], does: 'Redo it' },
    ],
  },
  {
    title: 'Volume knob (when focused)',
    rows: [
      { keys: ['↑', '→'], does: 'Louder by 1; with Shift by 10' },
      { keys: ['↓', '←'], does: 'Quieter by 1; with Shift by 10' },
      { keys: ['Page Up', 'Page Down'], does: 'Change by 5' },
      { keys: ['Home', 'End'], does: 'Set to 0 or 100' },
      { keys: ['0–9'], does: 'Type an exact value' },
    ],
  },
]

const EMPTY_TARGETS: ShortcutTargets = { outputs: [], profiles: [], apps: [] }

async function fetchTargets(): Promise<ShortcutTargets> {
  const [outputs, profiles, apps] = await Promise.allSettled([
    getOutputsState(),
    profileList(),
    getAppsState(),
  ])
  return {
    outputs:
      outputs.status === 'fulfilled'
        ? outputs.value.devices
            .filter((device) => device.kind === 'output')
            .map((device) => ({ id: device.id, name: device.name }))
        : [],
    profiles:
      profiles.status === 'fulfilled'
        ? profiles.value.profiles.map((profile) => ({ id: profile.id, name: profile.name }))
        : [],
    apps:
      apps.status === 'fulfilled'
        ? apps.value.apps.map((app) => ({ id: app.id, name: app.name }))
        : [],
  }
}

function Keycaps({ keys }: { keys: string }) {
  return (
    <span className="flex flex-wrap gap-1">
      {keyParts(keys).map((key) => (
        <kbd key={key} className="nf-keycap">
          {key}
        </kbd>
      ))}
    </span>
  )
}

interface ExistingShortcut {
  keys: string
  description: string
}

function Recorder({
  label,
  existing,
  disabled,
  autoStart = false,
  focusOnMount = false,
  testId,
  onRecord,
  onEscape,
}: {
  label: string
  existing: ReadonlyArray<ExistingShortcut>
  disabled?: boolean
  autoStart?: boolean
  focusOnMount?: boolean
  testId?: string
  onRecord: (keys: string) => void
  onEscape?: () => void
}) {
  const [recording, setRecording] = useState(autoStart)
  const [error, setError] = useState<string | null>(null)
  const button = useRef<HTMLButtonElement | null>(null)

  useEffect(() => {
    if (autoStart) button.current?.focus()
  }, [autoStart])

  useEffect(() => {
    if (!recording) return
    let active = true
    // If shortcuts cannot pause, recording would fight the system shortcuts: stop here.
    setShortcutsPaused(true).catch((caught: unknown) => {
      if (!active) return
      setRecording(false)
      setError(messageOf(caught))
    })
    return () => {
      active = false
      void setShortcutsPaused(false).catch(() => {})
    }
  }, [recording])

  const start = () => {
    if (disabled || recording) return
    setError(null)
    setRecording(true)
    button.current?.focus()
  }

  const handleKeyDown = (event: KeyboardEvent<HTMLButtonElement>) => {
    if (!recording) {
      if (event.key === 'Escape' && onEscape) {
        event.preventDefault()
        onEscape()
      }
      return
    }
    event.preventDefault()
    event.stopPropagation()
    if (event.key === 'Escape') {
      setRecording(false)
      setError(null)
      onEscape?.()
      return
    }
    const result = keysFromKeyboardEvent(event)
    if (result.incomplete) return
    if (result.error) {
      setError(result.error)
      return
    }
    const keys = result.keys ?? ''
    const duplicate = existing.find((shortcut) => shortcut.keys === keys)
    if (duplicate) {
      setError(`${keyParts(keys).join('+')} is already used by ${duplicate.description}.`)
      return
    }
    setRecording(false)
    setError(null)
    onRecord(keys)
  }

  return (
    <div className="flex flex-col gap-1">
      <button
        ref={button}
        type="button"
        disabled={disabled}
        autoFocus={focusOnMount}
        aria-label={recording ? `Recording ${label}` : `Record shortcut: ${label}`}
        aria-live="polite"
        data-testid={testId}
        onClick={start}
        onBlur={() => setRecording(false)}
        onKeyDown={handleKeyDown}
        className="nf-control flex min-h-8 items-center justify-between gap-1 rounded-control px-3.5 py-1 text-left text-[12px] disabled:cursor-not-allowed disabled:opacity-50"
      >
        <span aria-live="polite">{recording ? 'Press keys…' : 'Record shortcut'}</span>
      </button>
      {error && (
        <span role="alert" className="text-[11px] leading-4 text-[var(--nf-color-feedback-danger)]">
          {error}
        </span>
      )}
    </div>
  )
}

function targetLabel(kind: 'outputs' | 'profiles' | 'apps'): string {
  if (kind === 'outputs') return 'Output'
  if (kind === 'profiles') return 'Profile'
  return 'App'
}

export function ShortcutsPanel() {
  const [shortcuts, setShortcuts] = useState<Record<string, string>>({})
  const [state, setState] = useState<ShortcutsState | null>(null)
  const [configError, setConfigError] = useState<string | null>(null)
  const [saveError, setSaveError] = useState<string | null>(null)
  const [targets, setTargets] = useState<ShortcutTargets>(EMPTY_TARGETS)
  const [adding, setAdding] = useState(false)
  const [choice, setChoice] = useState<ShortcutChoice>('output.next')
  const [target, setTarget] = useState('')
  const [editingKey, setEditingKey] = useState<string | null>(null)
  const [shortcutsError, setShortcutsError] = useState<string | null>(null)

  useEffect(() => {
    let cancelled = false
    let unlistenConfig: (() => void) | null = null
    let unlistenShortcuts: (() => void) | null = null
    const applySnapshot = (snapshot: ConfigSnapshot) => {
      if (cancelled) return
      setShortcuts(snapshot.config.shortcuts ?? {})
      setConfigError(snapshot.error?.message ?? null)
    }
    void getConfig()
      .then(applySnapshot)
      .catch((error: unknown) => {
        if (!cancelled) setConfigError(messageOf(error))
      })
    void getShortcutsState()
      .then((next) => {
        if (!cancelled) {
          setState(next)
          setShortcutsError(null)
        }
      })
      .catch((caught: unknown) => {
        if (!cancelled) setShortcutsError(messageOf(caught))
      })
    void subscribeConfigChanges(applySnapshot).then((off) => {
      if (cancelled) off()
      else unlistenConfig = off
    })
    void subscribeShortcutsChanges((next) => {
      if (!cancelled) setState(next)
    }).then((off) => {
      if (cancelled) off()
      else unlistenShortcuts = off
    })
    return () => {
      cancelled = true
      unlistenConfig?.()
      unlistenShortcuts?.()
    }
  }, [])

  useEffect(() => {
    const refresh = () => {
      void fetchTargets().then(setTargets)
    }
    refresh()
    window.addEventListener('focus', refresh)
    return () => window.removeEventListener('focus', refresh)
  }, [])

  const persist = useCallback(async (next: Record<string, string>) => {
    try {
      await setConfigSection('shortcuts', next)
      setShortcuts(next)
      setSaveError(null)
      return true
    } catch (error: unknown) {
      setSaveError(messageOf(error))
      return false
    }
  }, [])

  const stateByKey = useMemo(() => {
    const map = new Map<string, ShortcutsState['shortcuts'][number]>()
    for (const entry of state?.shortcuts ?? []) map.set(entry.keys, entry)
    return map
  }, [state])

  const rows = useMemo(
    () =>
      Object.entries(shortcuts)
        .toSorted(([left], [right]) => left.localeCompare(right))
        .map(([keys, command]) => {
          const backend = stateByKey.get(keys)
          const trigger =
            backend?.trigger && backend.trigger.trim() !== keys ? backend.trigger : keys
          return {
            keys,
            command,
            description: describeShortcut(command, targets),
            trigger,
            error: backend?.error ?? null,
          }
        }),
    [shortcuts, stateByKey, targets],
  )

  const existing: ExistingShortcut[] = rows.map((row) => ({
    keys: row.keys,
    description: row.description,
  }))

  const addChoiceOption = choiceOption(choice)
  const addKind = targetKindFor(choice)
  const addOptions = addKind ? targetOptions(targets, addKind) : []
  const addTarget =
    addKind && addOptions.some((option) => option.id === target)
      ? target
      : (addOptions[0]?.id ?? '')
  const addDisabled = Boolean(addKind && !addTarget)

  const resetAdd = () => {
    setAdding(false)
    setChoice('output.next')
    setTarget('')
  }

  return (
    <SettingsPanel
      id="shortcuts"
      title="Shortcuts"
      intro="System-wide shortcuts work in every app. The others work while a Neutrafi window is in front and cannot be changed."
    >
      <SettingsCard title="System-wide" data-testid="shortcuts-system">
        {state && !state.supported && state.reason && (
          <p
            role="status"
            data-testid="shortcuts-unsupported"
            className="text-[12px] leading-[18px] text-[var(--nf-color-feedback-warning)]"
          >
            {state.reason}
          </p>
        )}
        {shortcutsError && (
          <div
            role="alert"
            data-testid="shortcuts-load-error"
            className="mt-2 flex flex-wrap items-center gap-3 text-[12px] leading-[18px] text-[var(--nf-color-feedback-danger)]"
          >
            <span className="mr-auto">Could not read your shortcuts: {shortcutsError}</span>
            <Button
              size="sm"
              variant="secondary"
              onClick={() =>
                void getShortcutsState()
                  .then((next) => {
                    setState(next)
                    setShortcutsError(null)
                  })
                  .catch((caught: unknown) => setShortcutsError(messageOf(caught)))
              }
            >
              Retry
            </Button>
          </div>
        )}
        {configError && (
          <p
            role="alert"
            data-testid="shortcuts-config-error"
            className="text-[12px] leading-[18px] text-[var(--nf-color-feedback-danger)]"
          >
            {configError}
          </p>
        )}
        <ul className="mt-2 flex flex-col">
          {rows.map((row) => {
            const editing = editingKey === row.keys
            const sameKeys = existing.filter((shortcut) => shortcut.keys !== row.keys)
            return (
              <li
                key={row.keys}
                data-testid={`shortcut-row-${row.keys}`}
                className="flex flex-wrap items-center justify-between gap-2 border-t border-[var(--nf-color-border-subtle)] py-1.5 first:border-t-0"
              >
                <div className="min-w-0">
                  <span className="text-[12px]">{row.description}</span>
                  {row.error && (
                    <span
                      role="alert"
                      data-testid={`shortcut-error-${row.keys}`}
                      className="block text-[11px] leading-4 text-[var(--nf-color-feedback-danger)]"
                    >
                      {row.error}
                    </span>
                  )}
                </div>
                <div className="flex flex-wrap items-center gap-2">
                  {editing ? (
                    <Recorder
                      label={row.description}
                      existing={sameKeys}
                      autoStart
                      testId="shortcut-recorder-edit"
                      onRecord={(keys) => {
                        const next: Record<string, string> = {}
                        for (const [existingKey, command] of Object.entries(shortcuts)) {
                          if (existingKey === row.keys) next[keys] = command
                          else next[existingKey] = command
                        }
                        void persist(next)
                        setEditingKey(null)
                      }}
                      onEscape={() => setEditingKey(null)}
                    />
                  ) : (
                    <Keycaps keys={row.trigger} />
                  )}
                  <Button
                    size="sm"
                    variant="secondary"
                    aria-label={`Record again: ${row.description}`}
                    onClick={() => {
                      setAdding(false)
                      setEditingKey(row.keys)
                    }}
                  >
                    Record again
                  </Button>
                  <Button
                    size="sm"
                    variant="ghost"
                    aria-label={`Remove: ${row.description}`}
                    onClick={() => {
                      const next = { ...shortcuts }
                      delete next[row.keys]
                      if (editingKey === row.keys) setEditingKey(null)
                      void persist(next)
                    }}
                  >
                    Remove
                  </Button>
                </div>
              </li>
            )
          })}
          {adding && (
            <li
              data-testid="shortcut-add-row"
              className="flex flex-col gap-2 border-t border-[var(--nf-color-border-subtle)] py-2 first:border-t-0"
            >
              <div className="flex flex-wrap items-center gap-2">
                <Select
                  value={choice}
                  onValueChange={(value) => {
                    setChoice(value as ShortcutChoice)
                    setTarget('')
                  }}
                >
                  <SelectTrigger className="w-[180px]" aria-label="Shortcut action">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    {SHORTCUT_CHOICES.map((option) => (
                      <SelectItem key={option.value} value={option.value}>
                        {option.label}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
                {addKind && (
                  <Select value={addTarget} onValueChange={setTarget}>
                    <SelectTrigger
                      className="w-[180px]"
                      aria-label={targetLabel(addKind)}
                      disabled={addOptions.length === 0}
                    >
                      <SelectValue placeholder="None found" />
                    </SelectTrigger>
                    <SelectContent>
                      {addOptions.map((option) => (
                        <SelectItem key={option.id} value={option.id}>
                          {option.name}
                        </SelectItem>
                      ))}
                    </SelectContent>
                  </Select>
                )}
                <Recorder
                  label={addChoiceOption.label}
                  existing={existing}
                  disabled={addDisabled}
                  focusOnMount
                  testId="shortcut-recorder-add"
                  onRecord={(keys) => {
                    const command = buildShortcutCommand(choice, addTarget)
                    const next = { ...shortcuts, [keys]: command }
                    void persist(next)
                    resetAdd()
                  }}
                  onEscape={resetAdd}
                />
                <Button size="sm" variant="ghost" onClick={resetAdd}>
                  Cancel
                </Button>
              </div>
              {addKind && addOptions.length === 0 && (
                <span className="text-[11px] text-[var(--nf-color-feedback-warning)]">
                  No {addKind === 'outputs' ? 'outputs' : addKind} available.
                </span>
              )}
            </li>
          )}
          {!adding && (
            <li className="border-t border-[var(--nf-color-border-subtle)] py-2 first:border-t-0">
              <Button
                size="sm"
                variant="secondary"
                data-testid="shortcut-add"
                onClick={() => {
                  setEditingKey(null)
                  setAdding(true)
                }}
              >
                Add shortcut
              </Button>
            </li>
          )}
        </ul>
        {saveError && (
          <p
            role="alert"
            data-testid="shortcut-save-error"
            className="mt-2 text-[12px] leading-[18px] text-[var(--nf-color-feedback-danger)]"
          >
            {saveError}
          </p>
        )}
      </SettingsCard>
      {appShortcuts(osFromUserAgent(navigator.userAgent) === 'mac' ? '⌘' : 'Ctrl').map((group) => (
        <SettingsCard key={group.title} title={group.title}>
          <ul className="flex flex-col">
            {group.rows.map((row) => (
              <li
                key={row.does}
                className="flex flex-wrap items-center justify-between gap-2 border-t border-[var(--nf-color-border-subtle)] py-1.5 first:border-t-0"
              >
                <span className="text-[12px]">{row.does}</span>
                <span className="flex gap-1">
                  {row.keys.map((key) => (
                    <kbd key={key} className="nf-keycap">
                      {key}
                    </kbd>
                  ))}
                </span>
              </li>
            ))}
          </ul>
        </SettingsCard>
      ))}
    </SettingsPanel>
  )
}
