import { deleteSurvey } from '@/lib/capturePersistence'
import { useCallback, useEffect, useMemo, useState } from 'react'
import { CalibrateHub, type CalibrateRoute } from '@/pages/calibrate/CalibrateHub'
import { HeadphonesRoute } from '@/pages/calibrate/HeadphonesRoute'
import { IrImportPage } from '@/pages/calibrate/IrImportPage'
import { MicrophonePage } from '@/pages/calibrate/MicrophonePage'
import { RoomSurvey } from '@/pages/calibrate/RoomSurvey'
import { VerifyPage } from '@/pages/calibrate/VerifyPage'
import {
  clearSavedDraft,
  loadRefineRecord,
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
  /** Refine: the saved profile and the survey it kept. */
  refine?: { profileId: string; record: RefineRecord }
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
    return {
      view: 'survey',
      resume: mode === 'resume' || (mode === null && loadSavedDraft() !== null),
      demo: mode === 'demo',
    }
  }
  if (path === '/calibrate/microphones') return { view: 'microphones', resume: false, demo: false }
  if (path === '/calibrate/import-ir') return { view: 'import-ir', resume: false, demo: false }
  if (path === '/calibrate/verify') return { view: 'verify', resume: false, demo: false }
  if (path === '/calibrate/headphones') return { view: 'headphones', resume: false, demo: false }
  return { view: 'hub', resume: false, demo: false }
}

function pathForRoute(route: CalibrateRoute): string {
  switch (route) {
    case 'survey':
      return '/calibrate/survey?mode=new'
    case 'survey-resume':
      return '/calibrate/survey?mode=resume'
    case 'survey-demo':
      return '/calibrate/survey?mode=demo'
    case 'survey-refine':
      return `/calibrate/survey?mode=refine&profile=${encodeURIComponent(loadRoomProfile()?.profileId ?? '')}`
    case 'microphones':
      return '/calibrate/microphones'
    case 'import-ir':
      return '/calibrate/import-ir'
    case 'verify':
      return '/calibrate/verify'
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

  useEffect(() => {
    const onPopState = () => setLocation(viewFromLocation())
    window.addEventListener('popstate', onPopState)
    return () => window.removeEventListener('popstate', onPopState)
  }, [])

  useEffect(() => {
    onImmersiveChange?.(location.view === 'survey')
    return () => onImmersiveChange?.(false)
  }, [location.view, onImmersiveChange])

  const navigate = useCallback((route: CalibrateRoute) => {
    const path = pathForRoute(route)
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
            refine={
              refine
                ? { profileId: refine.profileId, seatAnchor: refine.record.seatAnchor }
                : undefined
            }
            onExit={(keepDraft) => {
              // A refine never touches the resumable draft of another survey.
              if (!keepDraft && !refine) clearSavedDraft()
              setRevision((value) => value + 1)
              navigate('hub')
            }}
            onComplete={finishSurvey}
            onRefine={() => {
              setSurveyRun((value) => value + 1)
              navigate('survey-refine')
            }}
          />
        )
      }
      case 'microphones':
        return <MicrophonePage onBack={() => navigate('hub')} />
      case 'import-ir':
        return <IrImportPage onBack={() => navigate('hub')} />
      case 'verify':
        return <VerifyPage onBack={() => navigate('hub')} />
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
            onNavigate={navigate}
            onDiscardDraft={async () => {
              const id = savedDraftId()
              if (id) await deleteSurvey(id)
              clearSavedDraft()
              setRevision((value) => value + 1)
            }}
          />
        )
    }
  }, [
    activeProfileId,
    finishSurvey,
    location.demo,
    location.refine,
    location.resume,
    location.view,
    navigate,
    onMakeActive,
    onSaveAsProfile,
    revision,
    surveyRun,
  ])

  return body
}
