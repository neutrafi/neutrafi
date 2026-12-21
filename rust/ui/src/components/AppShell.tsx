import { Settings } from 'lucide-react'
import type { ReactNode } from 'react'
import { ToastDock, type DockMessage } from '@/components/ToastDock'
import { APP_TABS, TabBar, type AppTabId } from '@/components/TabBar'
import { AppMark } from '@/components/AppMark'
import { ProfileChip } from '@/components/ProfileChip'
import { StatusBadge, type StatusTone } from '@/components/StatusBadge'
import { useClipped } from '@/hooks/useClip'
import type { ProfileSummary } from '@/types'
import { correctionOffWord } from '@/lib/correctionStatus'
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
  /** Shown while a temporary Check override changes what is heard. */
  checkLabel?: string | null
}

const SIGNAL_STAGES = ['Apps', 'Correction', 'EQ', 'Safety', 'Output']

/** Map legacy status words onto the shared status vocabulary. */
function normalizeStatus(label: string): string {
  if (label === 'Corrected' || label === 'Live' || label === 'Processing') return 'Correction on'
  if (label === 'Preview') return correctionOffWord(false)
  return label
}

function SignalStrip({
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
      role="group"
      className="mt-5 flex h-7 items-center gap-2 overflow-x-auto px-1"
      aria-label={`Signal path: ${SIGNAL_STAGES.join(' to ')}`}
    >
      <ol className="flex items-center gap-2">
        {SIGNAL_STAGES.map((stage, index) => {
          const isCorrection = stage === 'Correction'
          const lit = active
          return (
            <li key={stage} className="flex items-center gap-2">
              <span
                className={cn(
                  'h-1.5 w-1.5 rounded-full',
                  lit
                    ? 'bg-[var(--nf-color-meter-headroom)] shadow-[0_0_5px_var(--nf-color-meter-headroom)]'
                    : 'bg-[var(--nf-color-border-strong)]',
                )}
                aria-hidden="true"
              />
              <span
                className={cn(
                  'text-[12px] leading-none',
                  isCorrection
                    ? 'font-semibold text-[var(--nf-color-text-primary)]'
                    : 'font-medium text-[var(--nf-color-text-secondary)]',
                )}
              >
                {stage}
              </span>
              {index < SIGNAL_STAGES.length - 1 && (
                <span
                  className="text-[12px] text-[var(--nf-color-text-tertiary)]"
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
      <span className="shrink-0 font-mono text-[12px] text-[var(--nf-color-text-secondary)]">
        {(sampleRate / 1000).toFixed(0)} kHz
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
  checkLabel,
}: AppShellProps) {
  const status = normalizeStatus(statusLabel)
  // A latched output clip outranks the correction state (design 28 status pills).
  const clipped = useClipped()
  const activeIndex = Math.max(
    0,
    APP_TABS.findIndex((tab) => tab.id === activeTab),
  )
  return (
    <div className="flex h-screen flex-col text-foreground" data-testid="app-shell">
      <a className="nf-skip-link" href="#main-content">
        Skip to main content
      </a>

      {/* On macOS the transparent title bar overlays the header: the header
          is the drag area and makes room for the real traffic lights. The
          system title bar sits above the header instead, with no inset. */}
      <header className="nf-titlebar shrink-0 px-5 pt-3" data-tauri-drag-region>
        {/* Tabs centre on the row between the traffic lights and the right
            edge (design 28: window centre + 40) and give way to the tools. */}
        <div
          className="nf-titlebar-row grid grid-cols-[1fr_auto_1fr] items-center gap-x-2.5"
          data-tauri-drag-region
        >
          <div className="nf-control flex h-9 shrink-0 items-center gap-2 justify-self-start rounded-full pl-2.5 pr-3.5">
            <AppMark className="shrink-0" />
            <span className="nf-brand-name nf-wordmark text-[14px]">Neutrafi</span>
            {hideTabs && (
              <span className="hidden truncate text-[13px] font-medium text-[var(--nf-color-text-secondary)] sm:block">
                · {APP_TABS[activeIndex]?.label ?? 'Home'}
              </span>
            )}
          </div>

          {!hideTabs && (
            <TabBar
              active={activeTab}
              onChange={onTabChange}
              idPrefix="shell"
              className="min-w-0"
            />
          )}

          <div
            className={cn(
              'nf-control nf-toolgroup col-start-3 flex shrink-0 items-center gap-1 justify-self-end rounded-full p-[3px]',
            )}
          >
            <ProfileChip
              activeId={profile.id}
              profiles={profiles}
              onSelect={onProfileSelect}
              manageWhenEmpty
            />
            {checkLabel && (
              <span role="status" data-testid="check-badge">
                <StatusBadge label={checkLabel} tone="measuring" className="h-8" />
              </span>
            )}
            <StatusBadge
              label={clipped ? 'Clip' : status}
              tone={clipped ? 'danger' : statusTone}
              className="h-8"
            />
            <button
              type="button"
              aria-label="Open settings"
              title="Settings"
              onClick={() => onTabChange('settings')}
              className="nf-control inline-flex h-8 w-8 items-center justify-center rounded-full text-[var(--nf-color-text-secondary)] hover:text-foreground"
              data-testid="settings-gear"
            >
              <Settings className="h-[18px] w-[18px]" aria-hidden="true" />
            </button>
          </div>
        </div>

        {!hideTabs && (
          <SignalStrip
            active={signalActive ?? status !== correctionOffWord(false)}
            sampleRate={sampleRate}
            notice={notice}
          />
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
        <div className="shrink-0 px-5 pb-2 pt-1">
          <ToastDock message={notice} />
        </div>
      )}
    </div>
  )
}
