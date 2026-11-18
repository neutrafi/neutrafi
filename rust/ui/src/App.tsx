import { useCallback, useEffect, useState } from 'react'
import { AppearanceProvider } from '@/components/AppearanceProvider'
import { AppShell } from '@/components/AppShell'
import { APP_TABS, type AppTabId } from '@/components/TabBar'
import { CorrectionProvider, useCorrection } from '@/hooks/useCorrection'
import { useEq } from '@/hooks/useEq'
import { profileById, type MockProfile } from '@/lib/profiles'
import {
  DEFAULT_TARGET_VALUES,
  presetById,
  type TargetPresetId,
  type TargetValues,
} from '@/lib/target'
import { HomePage } from '@/pages/HomePage'
import { PLACEHOLDERS, PlaceholderPage } from '@/pages/PlaceholderPage'
import { PopoverPage } from '@/pages/PopoverPage'
import { SettingsPage } from '@/pages/SettingsPage'
import { SoundPage } from '@/pages/SoundPage'
import { cn } from '@/lib/utils'

function isPopoverRoute(): boolean {
  if (typeof window === 'undefined') return false
  const path = window.location.pathname.replace(/\/+$/, '') || '/'
  if (path === '/popover') return true
  return new URLSearchParams(window.location.search).get('view') === 'popover'
}

export default function App() {
  return (
    <AppearanceProvider>{isPopoverRoute() ? <PopoverPage /> : <MainWindow />}</AppearanceProvider>
  )
}

function MainWindow() {
  const eq = useEq()
  const { snapshot, audio, toast, busy } = eq
  const [activeTab, setActiveTab] = useState<AppTabId>('home')
  const [soundView, setSoundView] = useState<'eq' | 'target'>('eq')
  const [profileId, setProfileId] = useState('studio-room')
  const [volume, setVolume] = useState(68)
  const [targetPreset, setTargetPreset] = useState<TargetPresetId>('preference')
  const [targetValues, setTargetValues] = useState<TargetValues>(DEFAULT_TARGET_VALUES)

  const onProfileSelect = useCallback(
    (profile: MockProfile) => {
      setProfileId(profile.id)
      eq.setEnabled(profile.kind !== 'flat')
    },
    [eq],
  )

  const onTargetPreset = useCallback((id: TargetPresetId) => {
    const preset = presetById(id)
    setTargetPreset(id)
    setTargetValues({ ...preset.values })
  }, [])

  const onTargetValues = useCallback((values: TargetValues) => {
    setTargetValues(values)
  }, [])

  return (
    <CorrectionProvider enabled={snapshot.settings.enabled} onEnabledChange={eq.setEnabled}>
      <MainShell
        activeTab={activeTab}
        onTabChange={setActiveTab}
        profile={profileById(profileId)}
        onProfileSelect={onProfileSelect}
        volume={volume}
        onVolumeChange={setVolume}
        soundView={soundView}
        onSoundViewChange={setSoundView}
        targetPreset={targetPreset}
        targetValues={targetValues}
        onTargetPreset={onTargetPreset}
        onTargetValues={onTargetValues}
        eq={eq}
        audio={audio}
        busy={busy}
        toast={toast}
      />
    </CorrectionProvider>
  )
}

type EqController = ReturnType<typeof useEq>

function MainShell({
  activeTab,
  onTabChange,
  profile,
  onProfileSelect,
  volume,
  onVolumeChange,
  soundView,
  onSoundViewChange,
  targetPreset,
  targetValues,
  onTargetPreset,
  onTargetValues,
  eq,
  audio,
  busy,
  toast,
}: {
  activeTab: AppTabId
  onTabChange: (tab: AppTabId) => void
  profile: MockProfile
  onProfileSelect: (profile: MockProfile) => void
  volume: number
  onVolumeChange: (value: number) => void
  soundView: 'eq' | 'target'
  onSoundViewChange: (view: 'eq' | 'target') => void
  targetPreset: TargetPresetId
  targetValues: TargetValues
  onTargetPreset: (id: TargetPresetId) => void
  onTargetValues: (values: TargetValues) => void
  eq: EqController
  audio: ReturnType<typeof useEq>['audio']
  busy: boolean
  toast: ReturnType<typeof useEq>['toast']
}) {
  const { enabled, bypassed, releaseBypass, latchBypass } = useCorrection()
  const { snapshot } = eq
  const statusLabel = !enabled ? 'Correction off' : bypassed ? 'Bypassed' : 'Corrected'
  const statusTone = !enabled ? 'danger' : bypassed ? 'bypassed' : 'live'

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null
      const editable =
        target instanceof HTMLElement &&
        (target.isContentEditable ||
          ['INPUT', 'TEXTAREA', 'SELECT'].includes(target.tagName) ||
          target.closest('[role="slider"], [role="tab"], [role="switch"]'))
      if ((event.metaKey || event.ctrlKey) && !event.altKey && /^[1-7]$/.test(event.key)) {
        event.preventDefault()
        onTabChange(APP_TABS[Number(event.key) - 1].id)
        return
      }
      if (editable) return
      if ((event.key === 'b' || event.key === 'B') && !event.metaKey && !event.ctrlKey) {
        if (!enabled) return
        event.preventDefault()
        if (bypassed) releaseBypass()
        else latchBypass()
      }
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [bypassed, enabled, latchBypass, onTabChange, releaseBypass])

  return (
    <AppShell
      activeTab={activeTab}
      onTabChange={onTabChange}
      profile={profile}
      onProfileSelect={onProfileSelect}
      statusLabel={statusLabel}
      statusTone={statusTone}
      signalActive={enabled}
      sampleRate={snapshot.sampleRate}
      toast={<Toast toast={toast} />}
    >
      {activeTab === 'home' && (
        <HomePage
          settings={snapshot.settings}
          volume={volume}
          onVolumeChange={onVolumeChange}
          targetValues={targetValues}
          profileName={profile.name}
          onTabChange={onTabChange}
          sampleRate={snapshot.sampleRate}
        />
      )}
      {activeTab === 'sound' && (
        <SoundPage
          snapshot={snapshot}
          audio={audio}
          busy={busy}
          view={soundView}
          onViewChange={onSoundViewChange}
          onToggleEnabled={eq.setEnabled}
          onToggleAudio={() => void eq.toggleAudio()}
          onApplyLive={() => void eq.applyLive()}
          onReset={() => void eq.resetAll()}
          onPreamp={eq.setPreamp}
          onGraphicBand={eq.setGraphicBand}
          onBand={eq.setBand}
          onAddBand={eq.addBand}
          onRemoveBand={eq.removeBand}
          onApplyApo={eq.applyApoText}
          onExportApo={eq.exportApoText}
          targetPreset={targetPreset}
          targetValues={targetValues}
          onTargetPreset={onTargetPreset}
          onTargetValues={onTargetValues}
        />
      )}
      {(activeTab === 'calibrate' ||
        activeTab === 'check' ||
        activeTab === 'apps' ||
        activeTab === 'outputs') && <PlaceholderPage {...PLACEHOLDERS[activeTab]} />}
      {activeTab === 'settings' && <SettingsPage />}
    </AppShell>
  )
}

function Toast({ toast }: { toast: ReturnType<typeof useEq>['toast'] }) {
  const tone =
    toast.tone === 'good'
      ? 'text-[var(--nf-color-feedback-live)]'
      : toast.tone === 'error'
        ? 'text-[var(--nf-color-feedback-danger)]'
        : 'text-[var(--nf-color-text-secondary)]'
  return (
    <div
      role="status"
      aria-live="polite"
      data-testid="toast"
      className={cn(
        'pointer-events-none fixed bottom-4 right-4 z-50 max-w-[360px] rounded-control border border-[var(--nf-color-border-default)] bg-[var(--nf-color-surface-overlay)] px-3 py-2 font-mono text-[10px] shadow-overlay',
        tone,
      )}
    >
      {toast.text}
    </div>
  )
}
