import { deleteSurvey } from '@/lib/capturePersistence'
import { useCallback, useEffect, useMemo, useState } from 'react'
import { ArrowLeft } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { useHostPermissions } from '@/hooks/useHostPermissions'
import { CalibrateHub, type CalibrateRoute } from '@/pages/calibrate/CalibrateHub'
import { HeadphonesRoute } from '@/pages/calibrate/HeadphonesRoute'
import { IrImportPage } from '@/pages/calibrate/IrImportPage'
import { MicrophonePage } from '@/pages/calibrate/MicrophonePage'
import { RoomSurvey } from '@/pages/calibrate/RoomSurvey'
import { verifyPath } from '@/onboarding/navigation'
import { verifyBlockReason } from '@/pages/calibrate/verify/verifyReadiness'
import {
  clearSavedDraft,
  isKeptForRefine,
  loadRefineRecord,
  findRoomProfile,
  loadRoomProfile,
  loadSavedDraft,
  savedDraftId,
  type RefineRecord,
} from '@/lib/survey'
import { mockDraft } from '@/pages/calibrate/calibrateMock'
import type { HeadphoneCorrection, Profile } from '@/types'

type View = 'hub' | 'survey' | 'microphones' | 'import-ir' | 'verify' | 'headphones'

interface CalibratePageProps {
  /** The survey is full-window, so the shell hides the tab row while it runs. */
  onImmersiveChange?: (immersive: boolean) => void
  /** Persist W8-2's imported headphone correction as a profile. */
  onSaveAsProfile: (correction: HeadphoneCorrection) => Promise<Profile>
  onMakeActive: (profile: Profile) => Promise<void>
  activeProfileId: string | null
}

function viewFromLocation(): {
  view: View
  resume: boolean
  demo: boolean
  /** A new measurement would replace a draft with measured spots, so the hub asks first. */
  askDiscard?: boolean
  /** Refine: the saved profile and the survey it kept. */
  refine?: { profileId: string; record: RefineRecord }
  /** Verify mode: the profile of the room to check; without one the last room. */
  verifyId?: string
} {
  if (typeof window === 'undefined') return { view: 'hub', resume: false, demo: false }
  const path = window.location.pathname.replace(/\/+$/, '') || '/'
  const params = new URLSearchParams(window.location.search)
  if (path === '/calibrate/survey') {
    const mode = params.get('mode')
    if (mode === 'refine') {
      const profileId = params.get('profile') ?? ''
      const record = profileId ? loadRefineRecord(profileId) : null
      // Nothing kept to refine (the profile was deleted): back to the hub.
      if (!record) return { view: 'hub', resume: false, demo: false }
      return { view: 'survey', resume: false, demo: false, refine: { profileId, record } }
    }
    if (mode === 'new' && loadSavedDraft()?.points.some((point) => point.captured)) {
      return { view: 'hub', resume: false, demo: false, askDiscard: true }
    }
    return {
      view: 'survey',
      resume: mode === 'resume' || (mode === null && loadSavedDraft() !== null),
      demo: mode === 'demo',
    }
  }
  if (path === '/calibrate/microphones') return { view: 'microphones', resume: false, demo: false }
  if (path === '/calibrate/import-ir') return { view: 'import-ir', resume: false, demo: false }
  if (path === '/calibrate/verify') {
    const verifyId = params.get('profile') ?? undefined
    return { view: 'verify', resume: false, demo: false, verifyId }
  }
  if (path === '/calibrate/headphones') return { view: 'headphones', resume: false, demo: false }
  return { view: 'hub', resume: false, demo: false }
}

function pathForRoute(route: CalibrateRoute, profileId?: string): string {
  switch (route) {
    case 'survey':
      return '/calibrate/survey?mode=new'
    case 'survey-resume':
      return '/calibrate/survey?mode=resume'
    case 'survey-demo':
      return '/calibrate/survey?mode=demo'
    case 'survey-refine':
      return `/calibrate/survey?mode=refine&profile=${encodeURIComponent(profileId ?? '')}`
    case 'microphones':
      return '/calibrate/microphones'
    case 'import-ir':
      return '/calibrate/import-ir'
    case 'verify':
      return verifyPath(profileId)
    case 'headphones':
      return '/calibrate/headphones'
    default:
      return '/calibrate'
  }
}

/**
 * Calibrate section router. Paths are the contract used by the hub and by
 * W8-2's headphone import route; the app has no external router dependency.
 */
export function CalibratePage({
  onImmersiveChange,
  onSaveAsProfile,
  onMakeActive,
  activeProfileId,
}: CalibratePageProps) {
  const [location, setLocation] = useState(viewFromLocation)
  const [revision, setRevision] = useState(0)
  /** Bumped by Refine on All set, so a refine of a refine opens a fresh survey. */
  const [surveyRun, setSurveyRun] = useState(0)
  const host = useHostPermissions()
  const measurementAvailable = host?.liveCorrection !== false

  useEffect(() => {
    const onPopState = () =>
      setLocation((open) => {
        const next = viewFromLocation()
        // The tray asked for a new measurement while one is open: that one goes on.
        const measuring = open.view === 'survey' && !open.demo && !open.refine
        return measuring && next.askDiscard ? open : next
      })
    window.addEventListener('popstate', onPopState)
    return () => window.removeEventListener('popstate', onPopState)
  }, [])

  useEffect(() => {
    onImmersiveChange?.(location.view === 'survey' || location.view === 'verify')
    return () => onImmersiveChange?.(false)
  }, [location.view, onImmersiveChange])

  const navigate = useCallback((route: CalibrateRoute, profileId?: string) => {
    const path = pathForRoute(route, profileId)
    window.history.pushState(null, '', path)
    setLocation(viewFromLocation())
  }, [])

  const finishSurvey = useCallback(() => {
    setRevision((value) => value + 1)
    navigate('hub')
  }, [navigate])

  const body = useMemo(() => {
    switch (location.view) {
      case 'survey': {
        const refine = location.refine
        const mode = refine ? 'refine' : location.demo ? 'demo' : location.resume ? 'resume' : 'new'
        return (
          <RoomSurvey
            // Refine from All set opens a fresh survey, not the finished one.
            key={`${mode}-${surveyRun}`}
            mode={mode}
            initialDraft={
              refine
                ? refine.record.draft
                : location.resume
                  ? (loadSavedDraft() ?? mockDraft().draft)
                  : null
            }
            refine={refine && { profileId: refine.profileId, ...refine.record }}
            onExit={() => {
              setRevision((value) => value + 1)
              navigate('hub')
            }}
            onComplete={finishSurvey}
            onRefine={() => {
              setSurveyRun((value) => value + 1)
              // All set has just saved this room, so it is the last one.
              navigate('survey-refine', loadRoomProfile()?.profileId)
            }}
          />
        )
      }
      case 'microphones':
        return <MicrophonePage onBack={() => navigate('hub')} />
      case 'import-ir':
        return <IrImportPage onBack={() => navigate('hub')} />
      case 'verify': {
        const profile = location.verifyId ? findRoomProfile(location.verifyId) : loadRoomProfile()
        const record = profile?.profileId ? loadRefineRecord(profile.profileId) : null
        const block = verifyBlockReason(profile, record, measurementAvailable)
        const profileId = profile?.profileId
        if (block || !profile || !record || !profileId) {
          return (
            <div className="nf-page">
              <Button variant="secondary" size="sm" onClick={() => navigate('hub')}>
                <ArrowLeft className="h-3.5 w-3.5" aria-hidden="true" />
                Calibrate
              </Button>
              <div className="mt-2">
                <h1 className="text-[28px] font-semibold leading-9 tracking-[-0.03em]">Verify</h1>
                <p className="mt-1 max-w-[72ch] text-[13px] leading-5 text-[var(--nf-color-text-secondary)]">
                  {block?.reason ?? 'This saved room cannot be checked.'}
                </p>
              </div>
              <Button className="mt-4" size="sm" onClick={() => navigate('survey')}>
                New measurement
              </Button>
            </div>
          )
        }
        return (
          <RoomSurvey
            key={`verify-${profileId}-${surveyRun}`}
            mode="verify"
            initialDraft={record.draft}
            verify={{ profileId, profile }}
            onExit={() => navigate('hub')}
            onComplete={() => navigate('hub')}
            onMeasureAgain={() => navigate('survey')}
          />
        )
      }
      case 'headphones':
        return (
          <HeadphonesRoute
            onBack={() => navigate('hub')}
            onSaveAsProfile={onSaveAsProfile}
            onMakeActive={onMakeActive}
            activeProfileId={activeProfileId}
          />
        )
      default:
        return (
          <CalibrateHub
            revision={revision}
            askDiscard={location.askDiscard}
            onNavigate={navigate}
            onDiscardDraft={async () => {
              const id = savedDraftId()
              if (id && !isKeptForRefine(id)) await deleteSurvey(id)
              clearSavedDraft()
              setRevision((value) => value + 1)
            }}
          />
        )
    }
  }, [
    activeProfileId,
    finishSurvey,
    location.askDiscard,
    location.demo,
    location.refine,
    location.verifyId,
    location.resume,
    location.view,
    measurementAvailable,
    navigate,
    onMakeActive,
    onSaveAsProfile,
    revision,
    surveyRun,
  ])

  return body
}
