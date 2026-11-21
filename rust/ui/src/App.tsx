import { useCallback, useEffect, useState } from 'react'
import { AppearanceProvider } from '@/components/AppearanceProvider'
import { AppShell } from '@/components/AppShell'
import { APP_TABS, type AppTabId } from '@/components/TabBar'
import { CorrectionProvider, useCorrection, useCorrectionStage } from '@/hooks/useCorrection'
import { useEq } from '@/hooks/useEq'
import { useTargetCurve } from '@/hooks/useTargetCurve'
import * as api from '@/lib/api'
import { syncExclusions } from '@/lib/appsApi'
import {
  applyTargetValues,
  FALLBACK_PROFILE_SUMMARIES,
  makeHeadphoneProfile,
  profileSummary,
  targetPresetIdFromProfile,
  targetValuesFromProfile,
} from '@/lib/profiles'
import {
  DEFAULT_TARGET_VALUES,
  presetById,
  type TargetPresetId,
  type TargetValues,
} from '@/lib/target'
import { CalibratePage } from '@/pages/calibrate/CalibratePage'
import { CheckPage } from '@/pages/check/CheckPage'
import { HomePage } from '@/pages/HomePage'
import { AppsPage } from '@/pages/apps/AppsPage'
import { OutputsPage } from '@/pages/outputs/OutputsPage'
import { PopoverPage } from '@/pages/PopoverPage'
import { SettingsPage, type SettingsSection } from '@/pages/SettingsPage'
import { OnboardingHost } from '@/onboarding/OnboardingHost'
import { NAVIGATE_EVENT, type NavigateDetail } from '@/onboarding/navigation'
import { SoundPage } from '@/pages/SoundPage'
import type { HeadphoneCorrection, Profile, ProfileSummary } from '@/types'
import { cn } from '@/lib/utils'

function initialTab(): AppTabId {
  if (typeof window === 'undefined') return 'home'
  const path = window.location.pathname
  if (path.startsWith('/calibrate')) return 'calibrate'
  if (path.startsWith('/check')) return 'check'
  if (path.startsWith('/sound')) return 'sound'
  if (path.startsWith('/apps')) return 'apps'
  if (path.startsWith('/outputs')) return 'outputs'
  if (path.startsWith('/settings')) return 'settings'
  return 'home'
}

function isPopoverRoute(): boolean {
  if (typeof window === 'undefined') return false
  const path = window.location.pathname.replace(/\/+$/, '') || '/'
  if (path === '/popover') return true
  return new URLSearchParams(window.location.search).get('view') === 'popover'
}

function mergeProfileSummary(profiles: ProfileSummary[], profile: Profile): ProfileSummary[] {
  const next = profiles.filter((row) => row.id !== profile.id)
  next.push(profileSummary(profile))
  next.sort((left, right) =>
    left.name.localeCompare(right.name, undefined, { sensitivity: 'base' }),
  )
  return next
}

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

export default function App() {
  return (
    <AppearanceProvider>{isPopoverRoute() ? <PopoverPage /> : <MainWindow />}</AppearanceProvider>
  )
}

function MainWindow() {
  const eq = useEq()
  const correction = useCorrectionStage()
  const { audio, toast, busy } = eq
  const [activeTab, setActiveTab] = useState<AppTabId>(initialTab)
  const [soundView, setSoundView] = useState<'eq' | 'target'>('eq')
  const [profiles, setProfiles] = useState<ProfileSummary[]>([])
  const [activeProfile, setActiveProfile] = useState<Profile | null>(null)
  const [profileError, setProfileError] = useState<string | null>(null)
  const [volume, setVolume] = useState(68)
  const [targetPreset, setTargetPreset] = useState<TargetPresetId>('preference')
  const [targetValues, setTargetValues] = useState<TargetValues>(DEFAULT_TARGET_VALUES)
  const [targetDirty, setTargetDirty] = useState(false)
  const [profilesRevision, setProfilesRevision] = useState(0)
  const targetPoints = useTargetCurve(targetValues)
  const {
    snapshot: correctionSnapshot,
    setEnabled: setCorrectionEnabled,
    setBypass: setCorrectionBypass,
    applyProfile: applyCorrectionProfile,
  } = correction

  useEffect(() => {
    // Seed the live tap with the saved DAW exclusions even if the user never
    // opens the Apps page in this run.
    void syncExclusions()
  }, [])

  useEffect(() => {
    // Room save commands persist through the profile store; this event asks the
    // shell to re-read the list so the new room profile appears in the chip.
    const onProfilesChanged = () => setProfilesRevision((value) => value + 1)
    window.addEventListener('neutrafi:profiles-changed', onProfilesChanged)
    return () => window.removeEventListener('neutrafi:profiles-changed', onProfilesChanged)
  }, [])

  const applyProfile = useCallback((profile: Profile) => {
    setActiveProfile(profile)
    setTargetPreset(targetPresetIdFromProfile(profile))
    setTargetValues(targetValuesFromProfile(profile))
    setTargetDirty(false)
  }, [])

  useEffect(() => {
    let cancelled = false
    void (async () => {
      try {
        const list = await api.profileList()
        if (cancelled) return
        setProfiles(list.profiles)
        const id = list.activeId ?? list.profiles[0]?.id
        if (!id) return
        const profile = await api.profileGet(id)
        if (cancelled) return
        applyProfile(profile)
        await applyCorrectionProfile(id)
      } catch (error) {
        if (!cancelled) setProfileError(errorMessage(error))
      }
    })()
    return () => {
      cancelled = true
    }
  }, [applyCorrectionProfile, applyProfile, profilesRevision])

  const onProfileSelect = useCallback(
    async (profile: ProfileSummary) => {
      try {
        const activated = await api.profileActivate(profile.id)
        applyProfile(activated)
        setProfiles((previous) => mergeProfileSummary(previous, activated))
        await applyCorrectionProfile(profile.id)
        setProfileError(null)
      } catch (error) {
        setProfileError(errorMessage(error))
      }
    },
    [applyCorrectionProfile, applyProfile],
  )

  const onTargetPreset = useCallback((id: TargetPresetId) => {
    const preset = presetById(id)
    setTargetPreset(id)
    setTargetValues({ ...preset.values })
    setTargetDirty(true)
  }, [])

  const onTargetValues = useCallback((values: TargetValues) => {
    setTargetValues(values)
    setTargetDirty(true)
  }, [])

  const onSaveTarget = useCallback(async () => {
    if (!activeProfile) throw new Error('No active profile to save')
    const saved = await api.profileSave(
      applyTargetValues(activeProfile, targetPreset, targetValues),
    )
    applyProfile(saved)
    setProfiles((previous) => mergeProfileSummary(previous, saved))
    setProfileError(null)
  }, [activeProfile, applyProfile, targetPreset, targetValues])

  const onSaveHeadphoneProfile = useCallback(
    async (correction: HeadphoneCorrection) => {
      const profile = makeHeadphoneProfile(correction)
      const saved = await api.profileSave(profile)
      const activated = await api.profileActivate(saved.id)
      applyProfile(activated)
      setProfiles((previous) => mergeProfileSummary(previous, activated))
      await applyCorrectionProfile(activated.id)
      setProfileError(null)
      return activated
    },
    [applyCorrectionProfile, applyProfile],
  )

  const activeSummary =
    profiles.find((profile) => profile.id === activeProfile?.id) ??
    (activeProfile ? profileSummary(activeProfile) : FALLBACK_PROFILE_SUMMARIES[0])

  return (
    <CorrectionProvider
      enabled={correctionSnapshot?.settings.enabled ?? false}
      bypassed={correctionSnapshot?.bypassed ?? false}
      onEnabledChange={setCorrectionEnabled}
      onBypassChange={setCorrectionBypass}
    >
      <MainShell
        activeTab={activeTab}
        onTabChange={setActiveTab}
        profile={activeSummary}
        profiles={profiles}
        onProfileSelect={onProfileSelect}
        profileError={profileError}
        volume={volume}
        onVolumeChange={setVolume}
        soundView={soundView}
        onSoundViewChange={setSoundView}
        targetPreset={targetPreset}
        targetValues={targetValues}
        targetPoints={targetPoints}
        targetDirty={targetDirty}
        onTargetPreset={onTargetPreset}
        onTargetValues={onTargetValues}
        onSaveTarget={onSaveTarget}
        onSaveHeadphoneProfile={onSaveHeadphoneProfile}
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
  profiles,
  onProfileSelect,
  profileError,
  volume,
  onVolumeChange,
  soundView,
  onSoundViewChange,
  targetPreset,
  targetValues,
  targetPoints,
  targetDirty,
  onTargetPreset,
  onTargetValues,
  onSaveTarget,
  onSaveHeadphoneProfile,
  eq,
  audio,
  busy,
  toast,
}: {
  activeTab: AppTabId
  onTabChange: (tab: AppTabId) => void
  profile: ProfileSummary
  profiles: ReadonlyArray<ProfileSummary>
  onProfileSelect: (profile: ProfileSummary) => void
  profileError: string | null
  volume: number
  onVolumeChange: (value: number) => void
  soundView: 'eq' | 'target'
  onSoundViewChange: (view: 'eq' | 'target') => void
  targetPreset: TargetPresetId
  targetValues: TargetValues
  targetPoints: ReturnType<typeof useTargetCurve>
  targetDirty: boolean
  onTargetPreset: (id: TargetPresetId) => void
  onTargetValues: (values: TargetValues) => void
  onSaveTarget: () => Promise<void>
  onSaveHeadphoneProfile: (correction: HeadphoneCorrection) => Promise<Profile>
  eq: EqController
  audio: ReturnType<typeof useEq>['audio']
  busy: boolean
  toast: ReturnType<typeof useEq>['toast']
}) {
  const { enabled, bypassed, releaseBypass, latchBypass } = useCorrection()
  const [calibrateImmersive, setCalibrateImmersive] = useState(false)
  const [settingsTarget, setSettingsTarget] = useState<{
    section?: SettingsSection
    nonce: number
  }>({ nonce: 0 })

  useEffect(() => {
    // Deep links from the first-run wizard, the Home checklist and Settings.
    const onNavigate = (event: Event) => {
      const detail = (event as CustomEvent<NavigateDetail>).detail
      if (detail.tab === 'settings') {
        setSettingsTarget((previous) => ({ section: detail.section, nonce: previous.nonce + 1 }))
      }
      onTabChange(detail.tab)
    }
    window.addEventListener(NAVIGATE_EVENT, onNavigate)
    return () => window.removeEventListener(NAVIGATE_EVENT, onNavigate)
  }, [onTabChange])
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
      profiles={profiles}
      onProfileSelect={onProfileSelect}
      statusLabel={statusLabel}
      statusTone={statusTone}
      signalActive={enabled}
      sampleRate={snapshot.sampleRate}
      hideTabs={activeTab === 'calibrate' && calibrateImmersive}
      toast={<Toast toast={toast} />}
    >
      {profileError && (
        <div
          role="alert"
          className="mx-4 mt-3 rounded-control border border-[var(--nf-color-feedback-danger)] bg-[var(--nf-color-feedback-danger-surface)] px-3 py-2 text-[11px] text-[var(--nf-color-feedback-danger)]"
        >
          {profileError}
        </div>
      )}
      {activeTab === 'home' && (
        <HomePage
          settings={snapshot.settings}
          volume={volume}
          onVolumeChange={onVolumeChange}
          targetValues={targetValues}
          targetPoints={targetPoints}
          targetPreset={targetPreset}
          profileName={profile.name}
          profileMeta={profile.meta}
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
          targetPoints={targetPoints}
          targetDirty={targetDirty}
          profileName={profile.name}
          onTargetPreset={onTargetPreset}
          onTargetValues={onTargetValues}
          onSaveTarget={onSaveTarget}
        />
      )}
      {activeTab === 'calibrate' && (
        <CalibratePage
          onImmersiveChange={setCalibrateImmersive}
          onSaveAsProfile={onSaveHeadphoneProfile}
        />
      )}
      {activeTab === 'check' && <CheckPage />}
      {activeTab === 'apps' && <AppsPage />}
      {activeTab === 'outputs' && <OutputsPage />}
      {activeTab === 'settings' && (
        <SettingsPage key={settingsTarget.nonce} initialSection={settingsTarget.section} />
      )}
      <OnboardingHost />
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
