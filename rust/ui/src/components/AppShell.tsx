import { Settings } from 'lucide-react'
import type { ReactNode } from 'react'
import { ToastDock, type DockMessage } from '@/components/ToastDock'
import { APP_TABS, TabBar, type AppTabId } from '@/components/TabBar'
import { AppMark } from '@/components/AppMark'
import { ProfileChip } from '@/components/ProfileChip'
import { StatusBadge, type StatusTone } from '@/components/StatusBadge'
import type { ProfileSummary } from '@/types'
import { cn } from '@/lib/utils'

interface AppShellProps {
  activeTab: AppTabId
  onTabChange: (tab: AppTabId) => void
  profile: ProfileSummary
  profiles?: ReadonlyArray<ProfileSummary>
  onProfileSelect: (profile: ProfileSummary) => void
  statusLabel: string
  statusTone: StatusTone
  signalActive?: boolean
  sampleRate?: number
  hideTabs?: boolean
  children: ReactNode
  /** Latest status message, docked into the signal strip. */
  notice?: DockMessage
}

const SIGNAL_STAGES = ['Apps', 'Correction', 'Tone', 'Safety', 'Output']

/** Map any legacy status word onto the shared glossary (the glossary). */
function normalizeStatus(label: string): string {
  if (label === 'Corrected' || label === 'Live' || label === 'Processing') return 'Correction on'
  if (label === 'Preview') return 'Correction off'
  return label
}

export function SignalStrip({
  active = true,
  sampleRate = 48000,
  notice,
}: {
  active?: boolean
  sampleRate?: number
  notice?: DockMessage
}) {
  return (
    <div
      className="flex h-7 items-center gap-2 overflow-x-auto border-b border-[var(--nf-color-border-subtle)] bg-[var(--nf-appshell-strip-bg)] px-4"
      aria-label={`Signal path: ${SIGNAL_STAGES.join(' to ')}`}
    >
      <ol className="flex items-center gap-1.5">
        {SIGNAL_STAGES.map((stage, index) => {
          const isCorrection = stage === 'Correction'
          const lit = active || (!isCorrection && stage === 'Apps')
          return (
            <li key={stage} className="flex items-center gap-1.5">
              <span
                className={cn(
                  'h-1 w-1 rounded-full',
                  lit ? 'bg-[var(--accent)]' : 'bg-[var(--nf-color-border-strong)]',
                )}
                aria-hidden="true"
              />
              <span
                className={cn(
                  'font-mono text-[10px] leading-none',
                  isCorrection
                    ? 'text-[var(--nf-color-text-primary)]'
                    : 'text-[var(--nf-color-text-secondary)]',
                )}
              >
                {stage}
              </span>
              {index < SIGNAL_STAGES.length - 1 && (
                <span
                  className="font-mono text-[10px] text-[var(--nf-color-border-strong)]"
                  aria-hidden="true"
                >
                  ›
                </span>
              )}
            </li>
          )
        })}
      </ol>
      <ToastDock message={notice} className="ml-auto" />
      <span className="shrink-0 font-mono text-[10px] text-[var(--nf-color-text-secondary)]">
        {(sampleRate / 1000).toFixed(0)} kHz · 24-bit
      </span>
    </div>
  )
}

export function AppShell({
  activeTab,
  onTabChange,
  profile,
  profiles,
  onProfileSelect,
  statusLabel,
  statusTone,
  signalActive,
  sampleRate = 48000,
  hideTabs = false,
  children,
  notice,
}: AppShellProps) {
  const status = normalizeStatus(statusLabel)
  const activeIndex = Math.max(
    0,
    APP_TABS.findIndex((tab) => tab.id === activeTab),
  )
  const title = APP_TABS[activeIndex]?.label ?? 'Home'

  return (
    <div
      className="flex h-screen flex-col bg-[var(--nf-color-surface-base)] text-foreground"
      data-testid="app-shell"
    >
      <a className="nf-skip-link" href="#main-content">
        Skip to main content
      </a>

      <header className="shrink-0">
        <div className="flex h-[52px] items-center gap-3 border-b border-[var(--nf-color-border-subtle)] bg-[var(--nf-appshell-titlebar-bg)] px-4">
          <div className="flex min-w-0 items-center gap-2">
            <AppMark className="shrink-0" />
            <span className="text-[13px] font-semibold tracking-[-0.01em]">Neutrafi</span>
            <span
              className="hidden h-4 w-px bg-[var(--nf-color-border-subtle)] sm:block"
              aria-hidden="true"
            />
            <span className="hidden truncate text-[13px] font-medium text-[var(--nf-color-text-secondary)] sm:block">
              {title}
            </span>
          </div>

          <div className="ml-auto flex items-center gap-2">
            <ProfileChip activeId={profile.id} profiles={profiles} onSelect={onProfileSelect} />
            <StatusBadge label={status} tone={statusTone} />
            <button
              type="button"
              aria-label="Open settings"
              title="Settings"
              onClick={() => onTabChange('settings')}
              className="inline-flex h-8 w-8 items-center justify-center rounded-control text-[var(--nf-color-text-secondary)] transition-colors hover:bg-[var(--nf-color-action-ghost-bg-hover)] hover:text-foreground"
              data-testid="settings-gear"
            >
              <Settings className="h-4 w-4" aria-hidden="true" />
            </button>
          </div>
        </div>

        {!hideTabs && (
          <>
            <div className="border-b border-[var(--nf-color-border-subtle)] bg-[var(--nf-appshell-tabbar-bg)] px-3">
              <TabBar active={activeTab} onChange={onTabChange} idPrefix="shell" />
            </div>

            <SignalStrip
              active={signalActive ?? status !== 'Correction off'}
              sampleRate={sampleRate}
              notice={notice}
            />
          </>
        )}
      </header>

      <main
        id="main-content"
        role="tabpanel"
        aria-labelledby={hideTabs ? undefined : `shell-tab-${activeTab}`}
        aria-label={hideTabs ? 'Speaker and room measurement' : undefined}
        className="min-h-0 flex-1 overflow-y-auto"
      >
        {children}
      </main>

      {hideTabs && notice && (
        <div className="shrink-0 border-t border-[var(--nf-color-border-subtle)] px-4 py-1.5">
          <ToastDock message={notice} />
        </div>
      )}
    </div>
  )
}
