import { useCallback, useEffect, useRef, useState } from 'react'
import { AppearanceProvider } from '@/components/AppearanceProvider'
import { AppShell } from '@/components/AppShell'
import { CrashReportBanner } from '@/components/CrashReportBanner'
import { ProfileSwitchDialog } from '@/components/ProfileSwitchDialog'
import { Button } from '@/components/ui/button'
import type { DockMessage } from '@/components/ToastDock'
import { APP_TABS, type AppTabId } from '@/components/TabBar'
import { useCheck } from '@/hooks/useCheck'
import { CorrectionProvider, useCorrection, useCorrectionStage } from '@/hooks/useCorrection'
import { useEq } from '@/hooks/useEq'
import { useTargetCurve } from '@/hooks/useTargetCurve'
import { useSystemAudio } from '@/hooks/useSystemAudio'
import * as api from '@/lib/api'
import { syncExclusions } from '@/lib/appsApi'
import { checkSummary } from '@/lib/check'
import { subscribeOutputNotices } from '@/lib/outputsApi'
import { correctionStatusWord } from '@/lib/correctionStatus'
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
import { WindowControls } from '@/components/WindowControls'
import { OnboardingHost } from '@/onboarding/OnboardingHost'
import { NAVIGATE_EVENT, navigateTo, type NavigateDetail } from '@/onboarding/navigation'
import { isPopoverRoute, onTrayEvent, TRAY_EVENTS } from '@/popover/trayApi'
import { SoundPage } from '@/pages/SoundPage'
import type { CorrectionSnapshot, HeadphoneCorrection, Profile, ProfileSummary } from '@/types'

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

function mergeProfileSummary(profiles: ProfileSummary[], profile: Profile): ProfileSummary[] {
  const next = profiles.filter((row) => row.id !== profile.id)
  next.push(profileSummary(profile))
  return next.toSorted((left, right) =>
    left.name.localeCompare(right.name, undefined, { sensitivity: 'base' }),
  )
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
  const { toast, busy } = eq
  const [outputNotice, setOutputNotice] = useState<DockMessage | null>(null)
  const [lastToast, setLastToast] = useState(toast)
  if (toast !== lastToast) {
    setLastToast(toast)
    setOutputNotice(null)
  }
  const notice = outputNotice ?? toast
  const [activeTab, setActiveTab] = useState<AppTabId>(initialTab)
  const [soundView, setSoundView] = useState<'eq' | 'target'>('eq')
  const [profiles, setProfiles] = useState<ProfileSummary[]>([])
  const [activeProfile, setActiveProfile] = useState<Profile | null>(null)
  const [profileError, setProfileError] = useState<string | null>(null)
  const [pendingProfile, setPendingProfile] = useState<ProfileSummary | null>(null)
  const [pendingError, setPendingError] = useState<string | null>(null)
  const [pendingSaving, setPendingSaving] = useState(false)
  const [targetPreset, setTargetPreset] = useState<TargetPresetId>('preference')
  const [targetValues, setTargetValues] = useState<TargetValues>(DEFAULT_TARGET_VALUES)
  const [targetDirty, setTargetDirty] = useState(false)
  const [profilesRevision, setProfilesRevision] = useState(0)
  const activeProfileRef = useRef<Profile | null>(null)
  const targetDirtyRef = useRef(false)
  useEffect(() => {
    activeProfileRef.current = activeProfile
  }, [activeProfile])
  useEffect(() => {
    targetDirtyRef.current = targetDirty
  }, [targetDirty])
  const targetPoints = useTargetCurve(targetValues)
  const {
    snapshot: correctionSnapshot,
    setEnabled: setCorrectionEnabled,
    setBypass: setCorrectionBypass,
    applyProfile: applyCorrectionProfile,
    refresh: refreshCorrection,
  } = correction

  useEffect(() => {
    // Seed the live tap with the saved DAW exclusions even if the user never
    // opens the Apps page in this run.
    void syncExclusions()
  }, [])

  useEffect(() => {
    let cancelled = false
    let unlisten: (() => void) | undefined
    void subscribeOutputNotices((message) => {
      if (!cancelled) setOutputNotice({ text: message, tone: 'muted' })
    }).then((off) => {
      if (cancelled) off()
      else unlisten = off
    })
    return () => {
      cancelled = true
      unlisten?.()
    }
  }, [])

  useEffect(() => {
    // Room save commands persist through the profile store; this event asks the
    // shell to re-read the list so the new room profile appears in the chip.
    const onProfilesChanged = () => setProfilesRevision((value) => value + 1)
    window.addEventListener('neutrafi:profiles-changed', onProfilesChanged)
    return () => window.removeEventListener('neutrafi:profiles-changed', onProfilesChanged)
  }, [])

  useEffect(() => {
    // The tray menu and popover switch profiles and open tabs from outside
    // this window: re-read the active profile, follow Settings/Open links.
    const offs: Array<Promise<() => void>> = [
      onTrayEvent(TRAY_EVENTS.profileChanged, () => setProfilesRevision((value) => value + 1)),
      onTrayEvent<NavigateDetail>(TRAY_EVENTS.navigate, (detail) =>
        navigateTo(detail.tab, detail.section, detail.path),
      ),
    ]
    return () => offs.forEach((off) => void off.then((unlisten) => unlisten()))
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
        setProfileError(null)
        const id = list.activeId ?? list.profiles[0]?.id
        if (!id) return
        const profile = await api.profileGet(id)
        if (cancelled) return
        if (activeProfileRef.current?.id === id && targetDirtyRef.current) {
          // Keep the unsaved Target edits, but take the refreshed profile document
          // so saving the Target writes onto any rename made elsewhere.
          setActiveProfile(profile)
        } else {
          applyProfile(profile)
        }
        await applyCorrectionProfile(id)
      } catch (error) {
        if (!cancelled) setProfileError(errorMessage(error))
      }
    })()
    return () => {
      cancelled = true
    }
  }, [applyCorrectionProfile, applyProfile, profilesRevision])

  const switchProfile = useCallback(
    async (profile: ProfileSummary) => {
      try {
        const activated = await api.profileActivate(profile.id)
        applyProfile(activated)
        setProfiles((previous) => mergeProfileSummary(previous, activated))
        await applyCorrectionProfile(profile.id)
        setProfileError(null)
        return activated
      } catch (error) {
        setProfileError(errorMessage(error))
        return null
      }
    },
    [applyCorrectionProfile, applyProfile],
  )

  const onProfileSelect = useCallback(
    async (profile: ProfileSummary) => {
      // Unsaved Target edits are not dropped silently: the dialog asks first.
      if (targetDirty) {
        setPendingError(null)
        setPendingProfile(profile)
        return
      }
      await switchProfile(profile)
    },
    [switchProfile, targetDirty],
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

  const onSaveAndSwitch = useCallback(async () => {
    const next = pendingProfile
    if (!next) return
    setPendingSaving(true)
    try {
      await onSaveTarget()
    } catch (error) {
      // A failed save keeps the dialog and the current profile.
      setPendingError(errorMessage(error))
      return
    } finally {
      setPendingSaving(false)
    }
    setPendingProfile(null)
    await switchProfile(next)
  }, [onSaveTarget, pendingProfile, switchProfile])

  const onSwitchDiscard = useCallback(async () => {
    const next = pendingProfile
    if (!next) return
    setPendingProfile(null)
    await switchProfile(next)
  }, [pendingProfile, switchProfile])

  const onRoomProfile = useCallback(
    (saved: Profile) => {
      applyProfile(saved)
      setProfiles((previous) => mergeProfileSummary(previous, saved))
      setProfileError(null)
      void refreshCorrection()
    },
    [applyProfile, refreshCorrection],
  )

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

  const onMakeHeadphoneActive = useCallback(
    async (profile: Profile) => {
      const activated = await switchProfile(profileSummary(profile))
      if (!activated) throw new Error('Could not make this profile active.')
    },
    [switchProfile],
  )

  const activeSummary =
    profiles.find((profile) => profile.id === activeProfile?.id) ??
    (activeProfile ? profileSummary(activeProfile) : FALLBACK_PROFILE_SUMMARIES[0])

  return (
    <CorrectionProvider
      enabled={correctionSnapshot?.settings.enabled ?? false}
      bypassed={correctionSnapshot?.bypassed ?? false}
      eqHeard={correctionSnapshot?.eqHeard}
      headroomDb={correctionSnapshot?.headroomDb ?? null}
      error={correction.error}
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
        onRetryProfiles={() => setProfilesRevision((value) => value + 1)}
        correction={correctionSnapshot}
        soundView={soundView}
        onSoundViewChange={setSoundView}
        targetPreset={targetPreset}
        targetValues={targetValues}
        targetPoints={targetPoints}
        targetDirty={targetDirty}
        onTargetPreset={onTargetPreset}
        onTargetValues={onTargetValues}
        onSaveTarget={onSaveTarget}
        activeProfile={activeProfile}
        onRoomProfile={onRoomProfile}
        onSaveHeadphoneProfile={onSaveHeadphoneProfile}
        onMakeHeadphoneActive={onMakeHeadphoneActive}
        eq={eq}
        busy={busy}
        notice={notice}
      />
      {pendingProfile && (
        <ProfileSwitchDialog
          currentName={activeSummary.name}
          busy={pendingSaving}
          error={pendingError}
          onSave={() => void onSaveAndSwitch()}
          onDiscard={() => void onSwitchDiscard()}
          onCancel={() => setPendingProfile(null)}
        />
      )}
      <WindowControls />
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
  onRetryProfiles,
  correction,
  soundView,
  onSoundViewChange,
  targetPreset,
  targetValues,
  targetPoints,
  targetDirty,
  onTargetPreset,
  onTargetValues,
  onSaveTarget,
  activeProfile,
  onRoomProfile,
  onSaveHeadphoneProfile,
  onMakeHeadphoneActive,
  eq,
  busy,
  notice,
}: {
  activeTab: AppTabId
  onTabChange: (tab: AppTabId) => void
  profile: ProfileSummary
  profiles: ReadonlyArray<ProfileSummary>
  onProfileSelect: (profile: ProfileSummary) => void
  profileError: string | null
  onRetryProfiles: () => void
  correction: CorrectionSnapshot | null
  soundView: 'eq' | 'target'
  onSoundViewChange: (view: 'eq' | 'target') => void
  targetPreset: TargetPresetId
  targetValues: TargetValues
  targetPoints: ReturnType<typeof useTargetCurve>
  targetDirty: boolean
  onTargetPreset: (id: TargetPresetId) => void
  onTargetValues: (values: TargetValues) => void
  onSaveTarget: () => Promise<void>
  activeProfile: Profile | null
  onRoomProfile: (profile: Profile) => void
  onSaveHeadphoneProfile: (correction: HeadphoneCorrection) => Promise<Profile>
  onMakeHeadphoneActive: (profile: Profile) => Promise<void>
  eq: EqController
  busy: boolean
  notice: DockMessage
}) {
  const { enabled, bypassed } = useCorrection()
  const audio = useSystemAudio()
  const check = useCheck()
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
  const running = audio.audio.running
  const faulted = audio.audio.correctionFaulted === true
  const statusLabel = correctionStatusWord(
    enabled,
    bypassed,
    running,
    faulted,
    audio.audio.steppedAside === true,
  )
  const statusTone = !enabled
    ? 'danger'
    : !running
      ? 'warning'
      : faulted
        ? 'danger'
        : bypassed
          ? 'bypassed'
          : 'live'

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if ((event.metaKey || event.ctrlKey) && !event.altKey && /^[1-7]$/.test(event.key)) {
        event.preventDefault()
        onTabChange(APP_TABS[Number(event.key) - 1].id)
        return
      }
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [onTabChange])

  return (
    <AppShell
      activeTab={activeTab}
      onTabChange={onTabChange}
      profile={profile}
      profiles={profiles}
      onProfileSelect={onProfileSelect}
      statusLabel={statusLabel}
      statusTone={statusTone}
      signalActive={enabled && running}
      sampleRate={snapshot.sampleRate}
      hideTabs={activeTab === 'calibrate' && calibrateImmersive}
      notice={notice}
      checkLabel={check.active ? checkSummary(check.settings) : null}
    >
      <CrashReportBanner />
      {profileError && (
        <div
          role="alert"
          className="mx-4 mt-3 rounded-control border border-[var(--nf-color-feedback-danger)] bg-[var(--nf-color-feedback-danger-surface)] px-3 py-2 text-[11px] text-[var(--nf-color-feedback-danger)]"
        >
          <div className="flex items-center justify-between gap-3">
            <span>{profileError}</span>
            <Button size="sm" variant="secondary" onClick={onRetryProfiles}>
              Retry
            </Button>
          </div>
        </div>
      )}
      {activeTab === 'home' && (
        <HomePage
          settings={snapshot.settings}
          correction={correction}
          targetValues={targetValues}
          targetPoints={targetPoints}
          targetPreset={targetPreset}
          profileName={profile.name}
          profileMeta={profile.meta}
          profileId={activeProfile?.id ?? null}
          onTabChange={onTabChange}
          sampleRate={snapshot.sampleRate}
        />
      )}
      {activeTab === 'sound' && (
        <SoundPage
          snapshot={snapshot}
          busy={busy}
          view={soundView}
          onViewChange={onSoundViewChange}
          onReset={() => void eq.resetAll()}
          onPreamp={eq.setPreamp}
          onGraphicBand={eq.setGraphicBand}
          onBand={eq.setBand}
          onPreviewBand={eq.previewBand}
          onCommitBands={eq.commitBands}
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
          activeProfile={activeProfile}
          onRoomProfile={onRoomProfile}
          onLoadEntry={eq.loadEntry}
          onEntry={eq.setEntry}
          onAudition={eq.audition}
          onSaveHeadphoneProfile={onSaveHeadphoneProfile}
          eqLoadError={eq.loadError}
          onRetryEqLoad={() => void eq.refresh()}
        />
      )}
      {activeTab === 'calibrate' && (
        <CalibratePage
          onImmersiveChange={setCalibrateImmersive}
          onSaveAsProfile={onSaveHeadphoneProfile}
          onMakeActive={onMakeHeadphoneActive}
          activeProfileId={activeProfile?.id ?? null}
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
