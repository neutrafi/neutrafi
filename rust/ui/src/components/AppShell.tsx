import { Settings } from 'lucide-react'
import { useLayoutEffect, useRef, type ReactNode } from 'react'
import { ToastDock, type DockMessage } from '@/components/ToastDock'
import { APP_TABS, TabBar, type AppTabId } from '@/components/TabBar'
import { AppMark } from '@/components/AppMark'
import { OutputMenuRows } from '@/components/OutputMenuRows'
import { ProfileChip } from '@/components/ProfileChip'
import { StatusBadge, type StatusTone } from '@/components/StatusBadge'
import { useClipped } from '@/hooks/useClip'
import type { ProfileSummary } from '@/types'
import { SIGNAL_STAGES, type SignalStage } from '@/lib/signalStages'
import { cn } from '@/lib/utils'

interface AppShellProps {
  activeTab: AppTabId
  onTabChange: (tab: AppTabId) => void
  profile: ProfileSummary
  profiles?: ReadonlyArray<ProfileSummary>
  onProfileSelect: (profile: ProfileSummary) => void
  statusLabel: string
  statusTone: StatusTone
  /** Stages that change the sound now (`lib/signalStages.ts`). */
  litStages?: ReadonlySet<SignalStage>
  /** The output that plays, named when the window shows another one. */
  playingName?: string | null
  /** The rate system audio plays at; none while it does not run. */
  sampleRate?: number
  hideTabs?: boolean
  children: ReactNode
  /** Latest status message, docked into the signal strip. */
  notice?: DockMessage
  /** Shown while a temporary Check override changes what is heard. */
  checkLabel?: string | null
}

function SignalStrip({
  lit: litStages,
  playingName,
  sampleRate,
  notice,
}: {
  lit?: ReadonlySet<SignalStage>
  playingName?: string | null
  sampleRate?: number
  notice?: DockMessage
}) {
  return (
    <div
      role="group"
      className="mt-5 flex h-7 items-center gap-2 overflow-x-auto px-1"
      aria-label={`Signal path${playingName ? ` of ${playingName}` : ''}: ${SIGNAL_STAGES.join(' to ')}`}
    >
      {playingName && (
        <span className="shrink-0 text-[12px] font-medium text-[var(--nf-color-text-secondary)]">
          {playingName}:
        </span>
      )}
      <ol className="flex items-center gap-2">
        {SIGNAL_STAGES.map((stage, index) => {
          const isCorrection = stage === 'Correction'
          const lit = litStages?.has(stage) ?? false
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
                <span className="sr-only">{lit ? ' on' : ' off'}</span>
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
      {sampleRate ? (
        <span className="shrink-0 font-mono text-[12px] text-[var(--nf-color-text-secondary)]">
          {Number((sampleRate / 1000).toFixed(1))} kHz
        </span>
      ) : null}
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
  litStages,
  playingName,
  sampleRate,
  hideTabs = false,
  children,
  notice,
  checkLabel,
}: AppShellProps) {
  // A latched output clip outranks the switch status (design 28 status pills).
  const clipped = useClipped()
  // Every tab shares this scroll area; a new one starts at its top.
  const main = useRef<HTMLElement>(null)
  useLayoutEffect(() => {
    if (main.current) main.current.scrollTop = 0
  }, [activeTab])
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
        {/* The tabs centre between the brand and the tools. Where room is
            short, the names in the output chip give way first, then the tabs
            scroll. */}
        <div className="nf-titlebar-row flex items-center gap-x-2.5" data-tauri-drag-region>
          <div className="nf-control flex h-9 shrink-0 items-center gap-2 rounded-full pl-2.5 pr-3.5">
            <AppMark className="shrink-0" />
            <span className="nf-brand-name nf-wordmark text-[14px]">Neutrafi</span>
            {hideTabs && (
              <span className="hidden truncate text-[13px] font-medium text-[var(--nf-color-text-secondary)] sm:block">
                <span className="nf-brand-name">· </span>
                {APP_TABS[activeIndex]?.label ?? 'Home'}
              </span>
            )}
          </div>

          {!hideTabs && (
            <TabBar
              active={activeTab}
              onChange={onTabChange}
              idPrefix="shell"
              className="mx-auto min-w-0"
            />
          )}

          <div
            className={cn(
              'nf-control nf-toolgroup flex shrink-[1000] items-center gap-1 rounded-full p-[3px]',
              hideTabs && 'ml-auto',
            )}
          >
            <ProfileChip
              activeId={profile.id}
              profiles={profiles}
              onSelect={onProfileSelect}
              manageWhenEmpty
              OutputRows={OutputMenuRows}
              className="min-w-[120px] max-w-[280px]"
            />
            {checkLabel && (
              <span role="status" className="shrink-0" data-testid="check-badge">
                <StatusBadge label={checkLabel} tone="measuring" className="h-8" />
              </span>
            )}
            <StatusBadge
              label={clipped ? 'Clip' : statusLabel}
              tone={clipped ? 'danger' : statusTone}
              className="nf-switch-badge h-8 shrink-0"
            />
            <button
              type="button"
              aria-label="Open settings"
              title="Settings"
              onClick={() => onTabChange('settings')}
              className="nf-control inline-flex h-8 w-8 shrink-0 items-center justify-center rounded-full text-[var(--nf-color-text-secondary)] hover:text-foreground"
              data-testid="settings-gear"
            >
              <Settings className="h-[18px] w-[18px]" aria-hidden="true" />
            </button>
          </div>
        </div>

        {!hideTabs && (
          <SignalStrip
            lit={litStages}
            playingName={playingName}
            sampleRate={sampleRate}
            notice={notice}
          />
        )}
      </header>

      <main
        ref={main}
        id="main-content"
        role="tabpanel"
        aria-labelledby={hideTabs ? undefined : `shell-tab-${activeTab}`}
        aria-label={hideTabs ? 'Speaker and room measurement' : undefined}
        // A focused control scrolls clear of a bar that stays at the bottom.
        className="min-h-0 flex-1 overflow-y-auto has-[[data-bottom-bar]]:scroll-pb-28"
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
