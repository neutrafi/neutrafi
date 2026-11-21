import { SettingsCard, SettingsPanel } from './SettingsParts'

const GROUPS: ReadonlyArray<{
  title: string
  rows: ReadonlyArray<{ keys: string[]; does: string }>
}> = [
  {
    title: 'Navigation',
    rows: [
      {
        keys: ['⌘/Ctrl', '1–7'],
        does: 'Go to Home, Calibrate, Sound, Check, Apps, Outputs, Settings',
      },
      { keys: ['←', '→'], does: 'Move between tabs when the tab bar has focus' },
      { keys: ['Home', 'End'], does: 'First or last tab when the tab bar has focus' },
    ],
  },
  {
    title: 'Correction',
    rows: [
      { keys: ['Space'], does: 'Hold to hear without correction; release to go back' },
      { keys: ['Hold Space 0.6 s'], does: 'Keep correction bypassed after you let go' },
      { keys: ['B'], does: 'Bypass correction on or off' },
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

export function ShortcutsPanel() {
  return (
    <SettingsPanel
      id="shortcuts"
      title="Shortcuts"
      intro="These work while an Neutrafi window is in front. They cannot be changed yet, and there are no system-wide shortcuts."
    >
      {GROUPS.map((group) => (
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
