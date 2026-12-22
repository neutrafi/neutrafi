import { useCallback, useEffect, useState } from 'react'
import { AppearanceProvider } from '@/components/AppearanceProvider'
import { AppShell } from '@/components/AppShell'
import { CrashReportBanner } from '@/components/CrashReportBanner'
import { Button } from '@/components/ui/button'
import type { DockMessage } from '@/components/ToastDock'
import { APP_TABS, type AppTabId } from '@/components/TabBar'
import { ViewedOutputNotice } from '@/components/ViewedOutputNotice'
import { useAppsState } from '@/hooks/useAppsState'
import { useCheck } from '@/hooks/useCheck'
import {
  CorrectionProvider,
  useCorrection,
  useCorrectionStage,
  useViewedCorrection,
} from '@/hooks/useCorrection'
import { useEq } from '@/hooks/useEq'
import { useOutputTarget } from '@/hooks/useOutputTarget'
import { OutputViewProvider, useOutputView, useOutputViewState } from '@/hooks/useOutputView'
import { useTargetCurve } from '@/hooks/useTargetCurve'
import { useSystemAudio } from '@/hooks/useSystemAudio'
import * as api from '@/lib/api'
import { syncExclusions } from '@/lib/appsApi'
import { checkSummary } from '@/lib/check'
import { subscribeOutputNotices } from '@/lib/outputsApi'
import { correctionStatus } from '@/lib/correctionStatus'
import { litStages } from '@/lib/signalStages'
import {
  FALLBACK_PROFILE_SUMMARIES,
  FLAT_PROFILE_ID,
  makeHeadphoneProfile,
  profileSummary,
} from '@/lib/profiles'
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
  const view = useOutputViewState()
  const eq = useEq(view.viewed)
  const target = useOutputTarget(view)
  const correction = useCorrectionStage()
  const { toast } = eq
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
  const [loadedProfile, setLoadedProfile] = useState<Profile | null>(null)
  const [profileError, setProfileError] = useState<string | null>(null)
  const [profilesRevision, setProfilesRevision] = useState(0)
  const targetPoints = useTargetCurve(target.values)
  const {
    snapshot: correctionSnapshot,
    setEnabled: setCorrectionEnabled,
    setBypass: setCorrectionBypass,
    refresh: refreshCorrection,
  } = correction
  const viewedCorrection = useViewedCorrection(view.viewed, profilesRevision)
  /** The profile that holds the correction of the output on screen. */
  const profileId = view.shown && (view.shown.sound.correction ?? FLAT_PROFILE_ID)
  const shownProfile = loadedProfile?.id === profileId ? loadedProfile : null
  const shownOutput = view.shown?.id || null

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
    // this window: re-read the profiles, follow Settings/Open links.
    const offs: Array<Promise<() => void>> = [
      onTrayEvent(TRAY_EVENTS.profileChanged, () => setProfilesRevision((value) => value + 1)),
      onTrayEvent<NavigateDetail>(TRAY_EVENTS.navigate, (detail) =>
        navigateTo(detail.tab, detail.section, detail.path),
      ),
    ]
    return () => offs.forEach((off) => void off.then((unlisten) => unlisten()))
  }, [])

  const adoptProfile = useCallback((profile: Profile) => {
    setLoadedProfile(profile)
    setProfiles((previous) => mergeProfileSummary(previous, profile))
    setProfileError(null)
  }, [])

  useEffect(() => {
    if (profileId === null) return
    let cancelled = false
    void (async () => {
      try {
        const list = await api.profileList()
        if (cancelled) return
        setProfiles(list.profiles)
        const profile = await api.profileGet(profileId)
        if (cancelled) return
        setLoadedProfile(profile)
        setProfileError(null)
        await refreshCorrection()
      } catch (error) {
        if (!cancelled) setProfileError(errorMessage(error))
      }
    })()
    return () => {
      cancelled = true
    }
  }, [profileId, profilesRevision, refreshCorrection])

  /** Give the output on screen the correction of a profile. */
  const activate = useCallback(
    async (id: string) => {
      const activated = await api.profileActivate(id, shownOutput)
      adoptProfile(activated)
      await refreshCorrection()
      return activated
    },
    [adoptProfile, refreshCorrection, shownOutput],
  )

  const onProfileSelect = useCallback(
    async (profile: ProfileSummary) => {
      try {
        await activate(profile.id)
      } catch (error) {
        setProfileError(errorMessage(error))
      }
    },
    [activate],
  )

  const onRoomProfile = useCallback(
    (saved: Profile) => {
      adoptProfile(saved)
      void refreshCorrection()
    },
    [adoptProfile, refreshCorrection],
  )

  const onSaveHeadphoneProfile = useCallback(
    async (imported: HeadphoneCorrection) => {
      const saved = await api.profileSave(makeHeadphoneProfile(imported))
      return activate(saved.id)
    },
    [activate],
  )

  const onMakeHeadphoneActive = useCallback(
    async (profile: Profile) => {
      await activate(profile.id)
    },
    [activate],
  )

  const shownSummary =
    profiles.find((profile) => profile.id === profileId) ??
    (shownProfile ? profileSummary(shownProfile) : FALLBACK_PROFILE_SUMMARIES[0])

  return (
    <OutputViewProvider value={view}>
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
          profile={shownSummary}
          profiles={profiles}
          onProfileSelect={onProfileSelect}
          profileError={profileError ?? view.error}
          onRetryProfiles={() => {
            view.refresh()
            setProfilesRevision((value) => value + 1)
          }}
          correction={correctionSnapshot}
          shownCorrection={view.live ? correctionSnapshot : viewedCorrection}
          soundView={soundView}
          onSoundViewChange={setSoundView}
          target={target}
          targetPoints={targetPoints}
          shownProfile={shownProfile}
          onRoomProfile={onRoomProfile}
          onSaveHeadphoneProfile={onSaveHeadphoneProfile}
          onMakeHeadphoneActive={onMakeHeadphoneActive}
          eq={eq}
          notice={notice}
        />
        <WindowControls />
      </CorrectionProvider>
    </OutputViewProvider>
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
  shownCorrection,
  soundView,
  onSoundViewChange,
  target,
  targetPoints,
  shownProfile,
  onRoomProfile,
  onSaveHeadphoneProfile,
  onMakeHeadphoneActive,
  eq,
  notice,
}: {
  activeTab: AppTabId
  onTabChange: (tab: AppTabId) => void
  profile: ProfileSummary
  profiles: ReadonlyArray<ProfileSummary>
  onProfileSelect: (profile: ProfileSummary) => void
  profileError: string | null
  onRetryProfiles: () => void
  /** What plays now. */
  correction: CorrectionSnapshot | null
  /** What the output on screen plays, or would play. */
  shownCorrection: CorrectionSnapshot | null
  soundView: 'eq' | 'target'
  onSoundViewChange: (view: 'eq' | 'target') => void
  target: ReturnType<typeof useOutputTarget>
  targetPoints: ReturnType<typeof useTargetCurve>
  shownProfile: Profile | null
  onRoomProfile: (profile: Profile) => void
  onSaveHeadphoneProfile: (correction: HeadphoneCorrection) => Promise<Profile>
  onMakeHeadphoneActive: (profile: Profile) => Promise<void>
  eq: EqController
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
      if (detail.tab === 'sound') onSoundViewChange('eq')
      onTabChange(detail.tab)
    }
    window.addEventListener(NAVIGATE_EVENT, onNavigate)
    return () => window.removeEventListener(NAVIGATE_EVENT, onNavigate)
  }, [onSoundViewChange, onTabChange])
  const { snapshot } = eq
  const { live, playing } = useOutputView()
  const running = audio.audio.running
  const apps = useAppsState()
  const status = correctionStatus({
    enabled,
    bypassed,
    running,
    faulted: audio.audio.correctionFaulted === true,
    steppedAside: audio.audio.steppedAside === true,
  })

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (!(event.metaKey || event.ctrlKey) || event.altKey) return
      // A French keyboard types "&" on the key of the 1, so its place counts too.
      const place = event.shiftKey ? undefined : /^Digit([1-7])$/.exec(event.code)?.[1]
      const digit = /^[1-7]$/.test(event.key) ? event.key : place
      // The page behind an open dialog stays where it is.
      if (!digit || document.querySelector('[role="dialog"][aria-modal="true"]')) return
      event.preventDefault()
      onTabChange(APP_TABS[Number(digit) - 1].id)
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
      statusLabel={status.label}
      statusTone={status.tone}
      litStages={litStages(running, correction, apps.state)}
      playingName={live ? null : (playing?.name ?? null)}
      sampleRate={running ? audio.audio.sampleRate : undefined}
      hideTabs={activeTab === 'calibrate' && calibrateImmersive}
      notice={notice}
      checkLabel={check.active ? checkSummary(check.settings) : null}
    >
      <CrashReportBanner />
      {(activeTab === 'home' ||
        activeTab === 'sound' ||
        (activeTab === 'calibrate' && !calibrateImmersive)) && <ViewedOutputNotice />}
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
          playing={correction}
          correction={shownCorrection}
          targetValues={target.values}
          targetPoints={targetPoints}
          targetPreset={target.preset}
          profileName={profile.name}
          profileMeta={profile.meta}
          profile={shownProfile}
          playingProfileName={
            profiles.find(({ id }) => id === (playing?.sound.correction ?? FLAT_PROFILE_ID))
              ?.name ?? profile.name
          }
          onTabChange={onTabChange}
        />
      )}
      {activeTab === 'sound' && (
        <SoundPage
          snapshot={snapshot}
          view={soundView}
          onViewChange={onSoundViewChange}
          canUndo={eq.canUndo}
          canRedo={eq.canRedo}
          onUndo={eq.undo}
          onRedo={eq.redo}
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
          targetPreset={target.preset}
          targetValues={target.values}
          targetPoints={targetPoints}
          targetError={target.error}
          onTargetPreset={target.choosePreset}
          onTargetValues={target.changeValues}
          activeProfile={shownProfile}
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
          activeProfileId={shownProfile?.id ?? null}
        />
      )}
      {activeTab === 'check' && <CheckPage />}
      {activeTab === 'apps' && <AppsPage />}
      {activeTab === 'outputs' && <OutputsPage profiles={profiles} />}
      {activeTab === 'settings' && (
        <SettingsPage key={settingsTarget.nonce} initialSection={settingsTarget.section} />
      )}
      <OnboardingHost />
    </AppShell>
  )
}
