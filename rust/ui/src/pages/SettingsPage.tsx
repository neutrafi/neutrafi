import { useEffect, useState } from 'react'
import { Check } from 'lucide-react'
import { useAppearance } from '@/components/AppearanceProvider'
import { Button } from '@/components/ui/button'
import {
  ACCENT_PRESETS,
  DEFAULT_ACCENT,
  DEFAULT_APPEARANCE,
  contrastReadout,
  deriveAccent,
  isHexColour,
  normalizeHex,
  wcagContrast,
  type ThemePreference,
} from '@/lib/theme'
import { cn } from '@/lib/utils'
import { RemoteDevices } from '@/pages/settings/RemoteDevices'
import { HardwareCheck } from '@/pages/settings/HardwareCheck'
import { AboutPanel } from '@/pages/settings/AboutPanel'
import { GeneralPanel } from '@/pages/settings/GeneralPanel'
import { HudPanel } from '@/pages/settings/HudPanel'
import { PermissionsPanel } from '@/pages/settings/PermissionsPanel'
import { PluginPanel } from '@/pages/settings/PluginPanel'
import { PrivacyPanel } from '@/pages/settings/PrivacyPanel'
import { ShortcutsPanel } from '@/pages/settings/ShortcutsPanel'
import {
  NAVIGATE_EVENT,
  type NavigateDetail,
  type SettingsSectionId,
} from '@/onboarding/navigation'

export type SettingsSection = SettingsSectionId

const SECTIONS: ReadonlyArray<{ id: SettingsSection; label: string }> = [
  { id: 'appearance', label: 'Appearance' },
  { id: 'general', label: 'General' },
  { id: 'shortcuts', label: 'Shortcuts' },
  { id: 'hud', label: 'HUD' },
  { id: 'remote', label: 'Remote devices' },
  { id: 'plugin', label: 'Plugin' },
  { id: 'permissions', label: 'Permissions' },
  { id: 'privacy', label: 'Privacy' },
  { id: 'diagnostics', label: 'Diagnostics' },
  { id: 'about', label: 'About' },
]

export function SettingsPage({
  initialSection = 'appearance',
}: {
  initialSection?: SettingsSection
}) {
  const [section, setSection] = useState<SettingsSection>(initialSection)

  useEffect(() => {
    // Deep links from the wizard, the Home checklist and General.
    const onNavigate = (event: Event) => {
      const detail = (event as CustomEvent<NavigateDetail>).detail
      if (detail.tab === 'settings' && detail.section) setSection(detail.section)
    }
    window.addEventListener(NAVIGATE_EVENT, onNavigate)
    return () => window.removeEventListener(NAVIGATE_EVENT, onNavigate)
  }, [])

  return (
    <div className="nf-page">
      <h1 className="text-[28px] font-semibold leading-9 tracking-[-0.03em]">Settings</h1>

      <div className="mt-5 grid gap-6 lg:grid-cols-[180px_minmax(0,760px)]">
        <nav aria-label="Settings sections" className="lg:sticky lg:top-4 lg:self-start">
          <ul className="flex gap-1 overflow-x-auto lg:flex-col lg:overflow-visible">
            {SECTIONS.map((item) => (
              <li key={item.id}>
                <button
                  type="button"
                  aria-current={section === item.id ? 'page' : undefined}
                  onClick={() => setSection(item.id)}
                  className={cn(
                    'w-full whitespace-nowrap rounded-control px-3 py-2 text-left text-[12px] font-medium transition-colors',
                    section === item.id
                      ? 'bg-[var(--nf-color-selection-bg)] text-[var(--nf-color-selection-fg)]'
                      : 'text-[var(--nf-color-text-secondary)] hover:bg-[var(--nf-color-action-ghost-bg-hover)] hover:text-foreground',
                  )}
                >
                  {item.label}
                </button>
              </li>
            ))}
          </ul>
        </nav>

        <div className="min-w-0">
          {section === 'appearance' && <AppearancePanel />}
          {section === 'general' && <GeneralPanel />}
          {section === 'shortcuts' && <ShortcutsPanel />}
          {section === 'hud' && <HudPanel />}
          {section === 'remote' && <RemoteDevices />}
          {section === 'plugin' && <PluginPanel />}
          {section === 'permissions' && <PermissionsPanel />}
          {section === 'privacy' && <PrivacyPanel />}
          {section === 'diagnostics' && <HardwareCheck />}
          {section === 'about' && <AboutPanel />}
        </div>
      </div>
    </div>
  )
}

function AppearancePanel() {
  const {
    theme,
    accent,
    contrast,
    density,
    transparency,
    mode,
    setTheme,
    setAccent,
    setContrast,
    setDensity,
    setTransparency,
  } = useAppearance()
  const nativeGlass =
    typeof document !== 'undefined' && document.documentElement.dataset.glass === 'native'
  const [hexDraft, setHexDraft] = useState<string | null>(null)
  const readout = contrastReadout(mode, contrast)
  const derived = deriveAccent(accent, { mode })
  const onAccent = wcagContrast(derived.fg, derived.accent)
  const onSurface = wcagContrast(derived.accent, mode === 'dark' ? '#121413' : '#F7F7F5')

  const themes: Array<{ id: ThemePreference; label: string }> = [
    { id: 'system', label: 'System' },
    { id: 'light', label: 'Light' },
    { id: 'dark', label: 'Dark' },
  ]

  return (
    <div className="flex flex-col gap-4" data-testid="settings-appearance">
      <section className="nf-card p-5" aria-labelledby="appearance-theme-title">
        <div className="flex flex-wrap items-baseline justify-between gap-2">
          <div>
            <p className="nf-eyebrow">Appearance</p>
            <h2 id="appearance-theme-title" className="mt-1 text-[17px] font-semibold">
              Theme &amp; density
            </h2>
          </div>
          <span className="nf-meta">Light and dark are peers</span>
        </div>

        <div className="mt-4 grid gap-4 sm:grid-cols-2">
          <div>
            <p className="mb-1.5 text-[11px] font-medium text-[var(--nf-color-text-secondary)]">
              Theme
            </p>
            <div className="nf-segmented" role="group" aria-label="Theme">
              {themes.map((item) => (
                <button
                  key={item.id}
                  type="button"
                  className="nf-segment"
                  aria-pressed={theme === item.id}
                  onClick={() => setTheme(item.id)}
                >
                  {item.label}
                </button>
              ))}
            </div>
            <p className="mt-1 font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
              System follows prefers-color-scheme ({mode})
            </p>
          </div>

          <div>
            <p className="mb-1.5 text-[11px] font-medium text-[var(--nf-color-text-secondary)]">
              Density
            </p>
            <div className="nf-segmented" role="group" aria-label="Density">
              <button
                type="button"
                className="nf-segment"
                aria-pressed={density === 'comfortable'}
                onClick={() => setDensity('comfortable')}
              >
                Comfortable
              </button>
              <button
                type="button"
                className="nf-segment"
                aria-pressed={density === 'compact'}
                onClick={() => setDensity('compact')}
              >
                Compact
              </button>
            </div>
            <p className="mt-1 font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
              Rows and controls shrink; layout and type roles stay fixed
            </p>
          </div>
        </div>
      </section>

      <section className="nf-card p-5" aria-labelledby="appearance-accent-title">
        <div className="flex flex-wrap items-baseline justify-between gap-2">
          <div>
            <p className="nf-eyebrow">Accent</p>
            <h2 id="appearance-accent-title" className="mt-1 text-[17px] font-semibold">
              One confident colour
            </h2>
          </div>
          <span className="nf-meta">Hover, pressed and focus are derived</span>
        </div>

        <div className="mt-4 flex flex-wrap gap-2" role="group" aria-label="Accent presets">
          {ACCENT_PRESETS.map((preset) => {
            const selected = normalizeHex(accent) === normalizeHex(preset.hex)
            return (
              <button
                key={preset.hex}
                type="button"
                aria-pressed={selected}
                aria-label={`${preset.name} accent`}
                title={preset.name}
                onClick={() => setAccent(preset.hex)}
                className={cn(
                  'flex h-9 items-center gap-2 rounded-full border px-2.5 text-[11px] transition-colors',
                  selected
                    ? 'border-[var(--accent-focus)] bg-[var(--nf-color-selection-bg)] text-[var(--nf-color-selection-fg)]'
                    : 'border-[var(--nf-color-border-default)] text-[var(--nf-color-text-secondary)] hover:bg-[var(--nf-color-action-ghost-bg-hover)]',
                )}
              >
                <span
                  className="flex h-4 w-4 items-center justify-center rounded-full border border-black/10"
                  style={{ background: preset[mode] }}
                  aria-hidden="true"
                >
                  {selected && (
                    <Check
                      className="h-2.5 w-2.5"
                      style={{
                        color: wcagContrast('#FFFFFF', preset[mode]) >= 4.5 ? '#FFFFFF' : '#0B1220',
                      }}
                      aria-hidden="true"
                    />
                  )}
                </span>
                <span className="whitespace-nowrap">{preset.name}</span>
                {preset.hex === DEFAULT_ACCENT && <span className="nf-meta">Default</span>}
              </button>
            )
          })}
        </div>

        <div className="mt-4 grid gap-4 md:grid-cols-[minmax(0,1fr)_280px]">
          <div className="rounded-panel border border-[var(--nf-color-border-subtle)] bg-[var(--nf-color-surface-base)] p-3">
            <p className="text-[11px] font-medium">Custom colour</p>
            <div className="mt-2 flex items-center gap-2">
              <label className="sr-only" htmlFor="custom-accent">
                Custom accent colour
              </label>
              <input
                id="custom-accent"
                type="color"
                value={accent}
                onChange={(event) => setAccent(event.target.value)}
                aria-label="Custom accent colour"
                className="h-8 w-10 cursor-pointer rounded-control border border-[var(--nf-color-border-strong)] bg-card p-0.5"
              />
              <input
                type="text"
                aria-label="Custom accent hex"
                value={hexDraft ?? accent}
                spellCheck={false}
                onChange={(event) => {
                  setHexDraft(event.target.value)
                  if (isHexColour(event.target.value)) setAccent(event.target.value)
                }}
                onBlur={() => {
                  if (hexDraft !== null && !isHexColour(hexDraft)) setHexDraft(null)
                }}
                onKeyDown={(event) => {
                  if (event.key === 'Enter') event.currentTarget.blur()
                }}
                className="h-8 w-[104px] rounded-control border border-[var(--nf-color-border-strong)] bg-card px-2 font-mono text-[11px] uppercase"
              />
              <Button
                variant="ghost"
                size="sm"
                onClick={() => setAccent(DEFAULT_APPEARANCE.accent)}
                className="ml-auto"
              >
                Reset
              </Button>
            </div>
            <p className="mt-2 font-mono text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
              Auto-adjusted to keep text-on-accent ≥ 4.5:1 and accent-vs-surface ≥ 3:1.
            </p>
          </div>

          <div className="rounded-panel border border-[var(--nf-color-border-subtle)] bg-[var(--nf-color-surface-base)] p-3">
            <div className="flex items-center gap-2">
              <span
                className="flex h-6 w-6 items-center justify-center rounded-full border border-black/10"
                style={{ background: derived.accent }}
                aria-hidden="true"
              />
              <span className="font-mono text-[11px] uppercase">{derived.accent}</span>
              <span className="ml-auto font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
                seed {accent}
              </span>
            </div>
            <div className="mt-3 grid grid-cols-3 gap-1.5">
              {[
                ['Hover', 'var(--accent-hover)'],
                ['Pressed', 'var(--accent-pressed)'],
                ['Subtle', 'var(--accent-subtle)'],
              ].map(([label, colour]) => (
                <div key={label} className="flex flex-col gap-1">
                  <span
                    className="h-5 rounded-chip border border-black/10"
                    style={{ background: colour }}
                    aria-hidden="true"
                  />
                  <span className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
                    {label}
                  </span>
                </div>
              ))}
            </div>
            <dl className="mt-3 space-y-1 font-mono text-[10px] text-[var(--nf-color-text-secondary)]">
              <div className="flex justify-between gap-2">
                <dt>on-accent</dt>
                <dd>{onAccent.toFixed(2)}:1</dd>
              </div>
              <div className="flex justify-between gap-2">
                <dt>vs surface</dt>
                <dd>{onSurface.toFixed(2)}:1</dd>
              </div>
            </dl>
          </div>
        </div>
      </section>

      <section className="nf-card p-5" aria-labelledby="appearance-contrast-title">
        <div className="flex flex-wrap items-baseline justify-between gap-2">
          <div>
            <p className="nf-eyebrow">Contrast</p>
            <h2 id="appearance-contrast-title" className="mt-1 text-[17px] font-semibold">
              Continuous 0–100
            </h2>
          </div>
          <span className="nf-meta">{contrast === 100 ? 'AAA' : `${contrast} / 100`}</span>
        </div>

        <div className="mt-4">
          <label
            htmlFor="contrast-slider"
            className="text-[11px] font-medium text-[var(--nf-color-text-secondary)]"
          >
            Contrast
          </label>
          <input
            id="contrast-slider"
            type="range"
            min={0}
            max={100}
            step={1}
            value={contrast}
            onChange={(event) => setContrast(Number(event.target.value))}
            aria-valuetext={`${contrast} of 100. Text ${readout.text.toFixed(1)} to 1, border ${readout.border.toFixed(1)} to 1`}
            className="nf-range mt-2"
            style={{ ['--range-progress' as string]: `${contrast}%` }}
            data-testid="contrast-slider"
          />
          <div className="flex justify-between font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
            <span>0 Standard</span>
            <span>{contrast === 100 ? 'AAA · 7:1 text / 4.5:1 UI' : '100 AAA'}</span>
          </div>
        </div>

        <div className="mt-4 grid gap-2 sm:grid-cols-3">
          <RatioRow label="Primary text" value={readout.text} />
          <RatioRow label="Secondary text" value={readout.secondaryText} />
          <RatioRow label="Strong border" value={readout.border} threshold={3} />
        </div>

        <p className="mt-3 font-mono text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
          Interpolates text, border and surface roles from Daylight Studio to High Contrast Pro.
          Chart series, feedback hues and the accent derivation stay fixed.
        </p>
      </section>

      <section className="nf-card p-5" aria-labelledby="appearance-glass-title">
        <div className="flex flex-wrap items-baseline justify-between gap-2">
          <div>
            <p className="nf-eyebrow">Window glass</p>
            <h2 id="appearance-glass-title" className="mt-1 text-[17px] font-semibold">
              Transparency
            </h2>
          </div>
          <span className="nf-meta">{transparency === 0 ? 'Solid' : `${transparency} / 100`}</span>
        </div>

        <div className="mt-4">
          <label
            htmlFor="transparency-slider"
            className="text-[11px] font-medium text-[var(--nf-color-text-secondary)]"
          >
            Transparency
          </label>
          <input
            id="transparency-slider"
            type="range"
            min={0}
            max={100}
            step={1}
            value={transparency}
            onChange={(event) => setTransparency(Number(event.target.value))}
            aria-valuetext={transparency === 0 ? 'Solid' : `${transparency} of 100`}
            className="nf-range mt-2"
            style={{ ['--range-progress' as string]: `${transparency}%` }}
            data-testid="transparency-slider"
          />
          <div className="flex justify-between font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
            <span>0 Solid</span>
            <span>100 Clear glass</span>
          </div>
        </div>

        <p className="mt-3 font-mono text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
          {nativeGlass
            ? 'Lets the desktop show through the main window, tray popover and volume overlay. Higher contrast and Reduce transparency in system settings make windows solid.'
            : 'Window glass needs the desktop app on macOS or Windows; this window stays solid.'}
        </p>
      </section>

      <section className="nf-card p-5" aria-labelledby="appearance-data-title">
        <p className="nf-eyebrow">Data-viz</p>
        <h2 id="appearance-data-title" className="mt-1 text-[15px] font-semibold">
          Fixed series colours
        </h2>
        <p className="mt-1 text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
          Charts keep their own palette so a cyan or amber accent never changes a curve.
        </p>
        <div className="mt-3 flex flex-wrap gap-3">
          {[
            ['Measured', '--nf-color-chart-series-measured'],
            ['Target', '--nf-color-chart-series-target'],
            ['With correction', '--nf-color-chart-series-corrected'],
            ['L', '--nf-color-chart-series-left'],
            ['R', '--nf-color-chart-series-right'],
          ].map(([label, variable]) => (
            <span key={label} className="flex items-center gap-1.5">
              <span
                className="h-2 w-5 rounded-full"
                style={{ background: `var(${variable})` }}
                aria-hidden="true"
              />
              <span className="font-mono text-[10px] text-[var(--nf-color-text-tertiary)]">
                {label}
              </span>
            </span>
          ))}
        </div>
      </section>
    </div>
  )
}

function RatioRow({
  label,
  value,
  threshold = 4.5,
}: {
  label: string
  value: number
  threshold?: number
}) {
  const passesAA = value >= threshold
  return (
    <div className="flex items-center justify-between gap-2 rounded-field border border-[var(--nf-color-border-subtle)] bg-[var(--nf-color-surface-base)] px-2.5 py-2">
      <span className="text-[10px] text-[var(--nf-color-text-secondary)]">{label}</span>
      <span className="flex items-center gap-1.5 font-mono text-[10px] tabular-nums">
        {value.toFixed(2)}:1
        <span
          className={
            passesAA
              ? 'text-[var(--nf-color-feedback-live)]'
              : 'text-[var(--nf-color-feedback-warning)]'
          }
        >
          {passesAA ? 'AA' : 'Fail'}
        </span>
      </span>
    </div>
  )
}
