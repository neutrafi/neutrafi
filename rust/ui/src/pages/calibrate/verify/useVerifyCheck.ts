import { useCallback, useEffect, useRef, useState } from 'react'
import * as api from '@/lib/api'
import { ApiError } from '@/lib/api'
import { measureErrorCopy } from '@/lib/measureApi'
import { normalizeRoomTarget } from '@/lib/roomTargets'
import { adaptDesign } from '@/lib/roomApiAdapt'
import { cancelSurveyCapture, roomRedesign, verifyPosition } from '@/lib/roomApi'
import { NO_DESIGN_INPUT_REASON } from './verifyReadiness'
import {
  loadRoomProfile,
  saveRoomProfile,
  type SurveyDraft,
  type VerificationResult,
} from '@/lib/survey'

export interface VerifyBlocker {
  kind: 'profile' | 'correction' | 'bypass' | 'audio'
  action: 'start' | 'restart'
  text: string
  label: string
}

export interface VerifyCheckState {
  blockers: VerifyBlocker[]
  blockersLoaded: boolean
  fixing: VerifyBlocker['kind'] | null
  busy: boolean
  progress: number
  result: VerificationResult | null
  error: string | null
  needsNewMeasurement: boolean
  refresh: () => Promise<void>
  fix: (blocker: VerifyBlocker) => Promise<void>
  run: () => Promise<void>
  cancel: () => void
}

/** Read what must be true before a sweep measures the saved Correction. */
export async function readVerifyBlockers(profileId: string): Promise<VerifyBlocker[]> {
  const [list, correction] = await Promise.all([api.profileList(), api.getCorrection()])
  let audio: Awaited<ReturnType<typeof api.audioStatus>> | null = null
  try {
    audio = await api.audioStatus()
  } catch {
    // An older desktop without audio_status cannot process audio for the check.
  }
  const blockers: VerifyBlocker[] = []
  if (list.activeId !== profileId) {
    blockers.push({
      kind: 'profile',
      action: 'start',
      text: 'This saved room is not the active profile.',
      label: 'Activate profile',
    })
  }
  if (!correction.settings.enabled) {
    blockers.push({
      kind: 'correction',
      action: 'start',
      text: 'Correction is off, so the sweep would measure the room without it.',
      label: 'Turn Correction on',
    })
  }
  if (correction.bypassed) {
    blockers.push({
      kind: 'bypass',
      action: 'start',
      text: 'Correction is bypassed, so the sweep would hear the original sound.',
      label: 'Clear bypass',
    })
  }
  if (!audio?.running || audio.steppedAside) {
    blockers.push({
      kind: 'audio',
      action: 'start',
      text: 'Neutrafi is not processing audio. Start system audio before checking.',
      label: 'Start',
    })
  } else if (audio.correctionFaulted) {
    blockers.push({
      kind: 'audio',
      action: 'restart',
      text: 'Correction stopped after an error. Restart it before checking.',
      label: 'Restart',
    })
  }
  return blockers
}

function failure(error: unknown): { message: string; needsNewMeasurement: boolean } {
  if (error instanceof ApiError) {
    if (error.code === 'room.redesign.no_input') {
      return {
        message: NO_DESIGN_INPUT_REASON,
        needsNewMeasurement: true,
      }
    }
    if (error.code === 'measure.cancelled') {
      return {
        message: 'Check cancelled. Nothing was saved or changed.',
        needsNewMeasurement: false,
      }
    }
    if (
      error.code.startsWith('measure.') ||
      error.code.startsWith('room.analyze') ||
      error.code.startsWith('room.verify') ||
      error.code.startsWith('room.design')
    ) {
      return { message: measureErrorCopy(error), needsNewMeasurement: false }
    }
    return { message: error.message, needsNewMeasurement: false }
  }
  return {
    message: error instanceof Error ? error.message : String(error),
    needsNewMeasurement: false,
  }
}

export function useVerifyCheck({
  profileId,
  draft,
  enabled,
}: {
  profileId: string
  draft: SurveyDraft
  enabled: boolean
}): VerifyCheckState {
  const [blockers, setBlockers] = useState<VerifyBlocker[]>([])
  const [blockersLoaded, setBlockersLoaded] = useState(false)
  const [fixing, setFixing] = useState<VerifyBlocker['kind'] | null>(null)
  const [busy, setBusy] = useState(false)
  const [progress, setProgress] = useState(0)
  const [result, setResult] = useState<VerificationResult | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [needsNewMeasurement, setNeedsNewMeasurement] = useState(false)
  const busyRef = useRef(false)
  const runId = useRef(0)
  const mounted = useRef(true)
  const draftRef = useRef(draft)
  useEffect(() => {
    draftRef.current = draft
  })

  useEffect(() => {
    mounted.current = true
    return () => {
      mounted.current = false
    }
  }, [])

  const refresh = useCallback(async () => {
    if (!enabled) return
    try {
      const next = await readVerifyBlockers(profileId)
      if (!mounted.current) return
      setBlockers(next)
      setBlockersLoaded(true)
    } catch (cause) {
      if (!mounted.current) return
      const info = failure(cause)
      setError(info.message)
      setNeedsNewMeasurement(info.needsNewMeasurement)
    }
  }, [enabled, profileId])

  const [seenProfile, setSeenProfile] = useState(profileId)
  if (seenProfile !== profileId) {
    setSeenProfile(profileId)
    setResult(null)
    setError(null)
    setProgress(0)
    setNeedsNewMeasurement(false)
    setBlockersLoaded(false)
  }

  useEffect(() => {
    const timer = window.setTimeout(() => {
      void refresh()
    }, 0)
    return () => window.clearTimeout(timer)
  }, [refresh])

  useEffect(
    () => () => {
      if (busyRef.current) {
        runId.current += 1
        void cancelSurveyCapture(draftRef.current).catch(() => undefined)
      }
      mounted.current = false
    },
    [],
  )

  const fix = useCallback(
    async (blocker: VerifyBlocker) => {
      setFixing(blocker.kind)
      setError(null)
      try {
        if (blocker.kind === 'profile') await api.profileActivate(profileId)
        else if (blocker.kind === 'correction') {
          const snapshot = await api.getCorrection()
          await api.setCorrection({ ...snapshot.settings, enabled: true })
        } else if (blocker.kind === 'bypass') await api.correctionSetBypass(false)
        else if (blocker.action === 'restart') await api.restartAudio()
        else await api.startAudio()
        await refresh()
      } catch (cause) {
        if (!mounted.current) return
        const info = failure(cause)
        setError(info.message)
        setNeedsNewMeasurement(info.needsNewMeasurement)
      } finally {
        if (mounted.current) setFixing(null)
      }
    },
    [profileId, refresh],
  )

  const cancel = useCallback(() => {
    if (!busyRef.current) return
    runId.current += 1
    busyRef.current = false
    void cancelSurveyCapture(draftRef.current).catch(() => undefined)
    if (!mounted.current) return
    setBusy(false)
    setProgress(0)
    setError('Check cancelled. Nothing was saved or changed.')
    setNeedsNewMeasurement(false)
  }, [])

  const run = useCallback(async () => {
    if (!enabled || busyRef.current) return
    const id = ++runId.current
    setResult(null)
    setError(null)
    setNeedsNewMeasurement(false)
    try {
      const fresh = await readVerifyBlockers(profileId)
      if (!mounted.current || id !== runId.current) return
      setBlockers(fresh)
      setBlockersLoaded(true)
      if (fresh.length > 0) return
      busyRef.current = true
      setBusy(true)
      setProgress(0)
      const profile = await api.profileGet(profileId)
      if (!mounted.current || id !== runId.current) return
      if (profile.correction.mode !== 'room') {
        throw new ApiError({
          code: 'room.verify.not_room',
          message: 'This profile is not a room profile.',
        })
      }
      const target = normalizeRoomTarget(profile.correction.target ?? null)
      const roomDesign = await roomRedesign(profileId, target)
      if (!mounted.current || id !== runId.current) return
      const design = adaptDesign(roomDesign, draftRef.current)
      const outcome = await verifyPosition(draftRef.current, design, (value) => {
        if (mounted.current && id === runId.current) setProgress(value)
      })
      if (!mounted.current || id !== runId.current) return
      const verification = outcome.verification
      const saved = loadRoomProfile()
      if (saved && saved.profileId === profileId) {
        saveRoomProfile({
          ...saved,
          verifiedAt: Date.now(),
          rmsDb: verification.rmsAfterDb,
          stale: verification.outcome === 'fail',
        })
      }
      setResult(verification)
      setProgress(100)
    } catch (cause) {
      if (!mounted.current || id !== runId.current) return
      const info = failure(cause)
      setError(info.message)
      setNeedsNewMeasurement(info.needsNewMeasurement)
    } finally {
      if (id === runId.current) {
        busyRef.current = false
        if (mounted.current) setBusy(false)
      }
    }
  }, [enabled, profileId])

  return {
    blockers,
    blockersLoaded,
    fixing,
    busy,
    progress,
    result,
    error,
    needsNewMeasurement,
    refresh,
    fix,
    run,
    cancel,
  }
}
