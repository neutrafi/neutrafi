import { useCallback, useEffect, useMemo, useState } from 'react'
import { CalibrateHub, type CalibrateRoute } from '@/pages/calibrate/CalibrateHub'
import { HeadphonesRoute } from '@/pages/calibrate/HeadphonesRoute'
import { IrImportPage } from '@/pages/calibrate/IrImportPage'
import { MicrophonePage } from '@/pages/calibrate/MicrophonePage'
import { RoomSurvey } from '@/pages/calibrate/RoomSurvey'
import { VerifyPage } from '@/pages/calibrate/VerifyPage'
import { clearSavedDraft, loadSavedDraft } from '@/lib/survey'
import { mockDraft } from '@/pages/calibrate/calibrateMock'
import type { HeadphoneCorrection, Profile } from '@/types'

type View = 'hub' | 'survey' | 'microphones' | 'import-ir' | 'verify' | 'headphones'

interface CalibratePageProps {
  /** The survey is full-window, so the shell hides the tab row while it runs. */
  onImmersiveChange?: (immersive: boolean) => void
  /** Persist W8-2's imported headphone correction as a profile. */
  onSaveAsProfile: (correction: HeadphoneCorrection) => Promise<Profile>
}

function viewFromLocation(): { view: View; resume: boolean } {
  if (typeof window === 'undefined') return { view: 'hub', resume: false }
  const path = window.location.pathname.replace(/\/+$/, '') || '/'
  const params = new URLSearchParams(window.location.search)
  if (path === '/calibrate/survey') {
    const mode = params.get('mode')
    return {
      view: 'survey',
      resume: mode === 'resume' || (mode !== 'new' && loadSavedDraft() !== null),
    }
  }
  if (path === '/calibrate/microphones') return { view: 'microphones', resume: false }
  if (path === '/calibrate/import-ir') return { view: 'import-ir', resume: false }
  if (path === '/calibrate/verify') return { view: 'verify', resume: false }
  if (path === '/calibrate/headphones') return { view: 'headphones', resume: false }
  return { view: 'hub', resume: false }
}

function pathForRoute(route: CalibrateRoute): string {
  switch (route) {
    case 'survey':
      return '/calibrate/survey?mode=new'
    case 'survey-resume':
      return '/calibrate/survey?mode=resume'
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
export function CalibratePage({ onImmersiveChange, onSaveAsProfile }: CalibratePageProps) {
  const [location, setLocation] = useState(viewFromLocation)
  const [revision, setRevision] = useState(0)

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
      case 'survey':
        return (
          <RoomSurvey
            mode={location.resume ? 'resume' : 'new'}
            initialDraft={location.resume ? (loadSavedDraft() ?? mockDraft().draft) : null}
            onExit={(keepDraft) => {
              if (!keepDraft) clearSavedDraft()
              setRevision((value) => value + 1)
              navigate('hub')
            }}
            onComplete={finishSurvey}
          />
        )
      case 'microphones':
        return <MicrophonePage onBack={() => navigate('hub')} />
      case 'import-ir':
        return <IrImportPage onBack={() => navigate('hub')} />
      case 'verify':
        return <VerifyPage onBack={() => navigate('hub')} />
      case 'headphones':
        return <HeadphonesRoute onBack={() => navigate('hub')} onSaveAsProfile={onSaveAsProfile} />
      default:
        return (
          <CalibrateHub
            revision={revision}
            onNavigate={navigate}
            onDiscardDraft={() => {
              clearSavedDraft()
              setRevision((value) => value + 1)
            }}
          />
        )
    }
  }, [finishSurvey, location.resume, location.view, navigate, onSaveAsProfile, revision])

  return body
}
