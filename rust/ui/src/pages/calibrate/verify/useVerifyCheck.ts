import { useCallback, useEffect, useRef, useState } from 'react'
import * as api from '@/lib/api'
import { ApiError } from '@/lib/api'
import { measureErrorCopy } from '@/lib/measureApi'
import {
  getOutputsState,
  saveRoute,
  selectOutput,
  setActiveRoute,
  type OutputsState,
} from '@/lib/outputsApi'
import { normalizeRoomTarget } from '@/lib/roomTargets'
import { adaptDesign } from '@/lib/roomApiAdapt'
import { measuredChannels, otherChannels } from '@/lib/measuredChannels'
import { cancelSurveyCapture, roomRedesign, verifyPosition } from '@/lib/roomApi'
import { outputSounds } from '@/lib/soundsApi'
import { NO_DESIGN_INPUT_REASON } from './verifyReadiness'
import {
  loadRoomProfile,
  measuredOutput,
  saveRoomProfile,
  type SurveyDraft,
  type VerificationResult,
} from '@/lib/survey'

interface VerifyBlocker {
  kind: 'profile' | 'correction' | 'bypass' | 'audio' | 'output' | 'route'
  action: 'start' | 'restart' | 'select' | null
  text: string
  label: string | null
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

/**
 * Play the measured output on the measured channels, with a route it has or a
 * new one. A route that also mixes the sides would do more than the button says.
 */
async function playOnMeasuredChannels(draft: SurveyDraft, outputs: OutputsState): Promise<void> {
  const deviceId = draft.setup.outputUid
  const [leftChannel, rightChannel] = measuredChannels(draft)
  const match = (state: OutputsState) =>
    state.routes.find(
      (route) =>
        route.deviceId === deviceId &&
        route.leftChannel === leftChannel &&
        route.rightChannel === rightChannel &&
        route.mode === 'stereo',
    )
  const route =
    match(outputs) ??
    match(
      await saveRoute({
        name: `${draft.setup.output} ${leftChannel}-${rightChannel}`,
        deviceId,
        leftChannel,
        rightChannel,
        mode: 'stereo',
        trimDb: 0,
        balance: 0,
      }),
    )
  if (route) await setActiveRoute(route.id)
}

/** Read what must be true before a sweep measures the saved Correction. */
async function readVerifyBlockers(profileId: string, draft: SurveyDraft): Promise<VerifyBlocker[]> {
  const measuredUid = draft.setup.outputUid
  const [{ playing, sounds }, correction, outputs] = await Promise.all([
    outputSounds(),
    api.getCorrection(),
    getOutputsState(),
  ])
  let audio: Awaited<ReturnType<typeof api.audioStatus>> | null = null
  try {
    audio = await api.audioStatus()
  } catch {
    // An older desktop without audio_status cannot process audio for the check.
  }
  const blockers: VerifyBlocker[] = []
  if (sounds[measuredOutput(draft) ?? playing ?? '']?.correction !== profileId) {
    blockers.push({
      kind: 'profile',
      action: 'start',
      text: 'The measured output does not use this saved room.',
      label: 'Use this room',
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
  if (measuredUid) {
    const measured = outputs.devices.find((device) => device.id === measuredUid)
    const measuredName = measured?.name?.trim() || measuredUid
    if (!measured || !measured.connected) {
      blockers.push({
        kind: 'output',
        action: null,
        text: `${measuredName} is not connected. Connect it to check this room.`,
        label: null,
      })
    } else if (outputs.activeOutputId !== measuredUid) {
      const activeUid = outputs.activeOutputId ?? ''
      const active = outputs.devices.find((device) => device.id === activeUid)
      const activeName = active?.name?.trim() || activeUid || 'another output'
      blockers.push({
        kind: 'output',
        action: 'select',
        text: `Sound plays on ${activeName}, but this room was measured on ${measuredName}.`,
        label: `Use ${measuredName}`,
      })
    } else {
      const text = otherChannels(draft, outputs)
      if (text) {
        const [left, right] = measuredChannels(draft)
        blockers.push({
          kind: 'route',
          action: 'select',
          text,
          label: `Use channels ${left} and ${right}`,
        })
      }
    }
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
      const next = await readVerifyBlockers(profileId, draftRef.current)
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
        if (blocker.kind === 'profile') {
          await api.profileActivate(profileId, measuredOutput(draftRef.current))
        } else if (blocker.kind === 'correction') await api.correctionSetEnabled(true)
        else if (blocker.kind === 'bypass') await api.correctionSetBypass(false)
        else if (blocker.kind === 'output') {
          if (blocker.action === 'select') await selectOutput(draftRef.current.setup.outputUid)
        } else if (blocker.kind === 'route') {
          await playOnMeasuredChannels(draftRef.current, await getOutputsState())
        } else if (blocker.action === 'restart') await api.restartAudio()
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
      const fresh = await readVerifyBlockers(profileId, draftRef.current)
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
