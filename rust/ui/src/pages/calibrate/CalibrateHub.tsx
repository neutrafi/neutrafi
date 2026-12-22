import { useEffect, useState } from 'react'
import { createPortal } from 'react-dom'
import {
  AlertTriangle,
  Armchair,
  AudioWaveform,
  Box,
  Check,
  FileAudio,
  Headphones,
  Lock,
  Mic,
  Pause,
  Plus,
  QrCode,
  Speaker,
  Volume2,
  Wifi,
} from 'lucide-react'
import { Button } from '@/components/ui/button'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { ProfileManagerSheet } from '@/components/ProfileManagerSheet'
import { PairingSheet } from '@/components/remote/PairingSheet'
import { ResponseCurve } from '@/components/ResponseCurve'
import { useOutputView } from '@/hooks/useOutputView'
import { hasUnresumableDraft, loadRefineRecord, loadSavedDraft } from '@/lib/survey'
import { NO_DESIGN_INPUT_REASON, verifyBlockReason } from '@/pages/calibrate/verify/verifyReadiness'
import * as api from '@/lib/api'
import { defaultMic, loadMicLibrary } from '@/lib/micLibrary'
import { HUB_IR_IMPORT, hubRoomModel, mockDraft } from '@/pages/calibrate/calibrateMock'
import type { HubStateTone } from '@/pages/calibrate/calibrateMock'
import { useHeadphoneProfiles } from '@/pages/calibrate/useHeadphoneProfiles'
import { useHostPermissions } from '@/hooks/useHostPermissions'
import { RoomUnavailableNote, StatePill, TextButton } from '@/pages/calibrate/HubParts'

function dbValue(value: number | null, digits = 1): string {
  return value === null ? '—' : `${value.toFixed(digits)} dB`
}

export type CalibrateRoute =
  | 'hub'
  | 'survey'
  | 'survey-resume'
  | 'survey-demo'
  | 'survey-refine'
  | 'microphones'
  | 'import-ir'
  | 'verify'
  | 'headphones'

interface CalibrateHubProps {
  /** Refine and Verify name the room they are for. */
  onNavigate: (route: CalibrateRoute, profileId?: string) => void
  onDiscardDraft: () => Promise<void>
  revision?: number
}

/**
 * S-CAL-HUB as a side rail: the room card leads (steps when unmeasured, the
 * graph and stats when measured), the rail carries prep and the next action,
 * and the two tiles stay one click from Headphones and the IR import.
 */
export function CalibrateHub({ onNavigate, onDiscardDraft, revision = 0 }: CalibrateHubProps) {
  const host = useHostPermissions()
  const canMeasure = host?.roomMeasurement !== false
  const [discardOpen, setDiscardOpen] = useState(false)
  const [discardError, setDiscardError] = useState<string | null>(null)
  const [discardBusy, setDiscardBusy] = useState(false)
  const [draftDismissed, setDraftDismissed] = useState(false)
  const [pairOpen, setPairOpen] = useState(false)
  const [managing, setManaging] = useState(false)
  const [micDefault, setMicDefault] = useState(() => defaultMic(loadMicLibrary()))
  // The row reports the saved default, so re-read it when the hub revisits.
  useEffect(() => {
    const refresh = () => setMicDefault(defaultMic(loadMicLibrary()))
    refresh()
    window.addEventListener('neutrafi:mics-changed', refresh)
    return () => window.removeEventListener('neutrafi:mics-changed', refresh)
  }, [revision])
  const micLabel = micDefault ? `${micDefault.model} · default file` : null
  const { shown } = useOutputView()
  const room = hubRoomModel(shown && { id: shown.id, correction: shown.sound.correction })
  const draft = mockDraft()
  const headphones = useHeadphoneProfiles(revision)
  const showDraft = !draftDismissed && (draft.captured > 0 || loadSavedDraft() !== null)
  const showRestart = !draftDismissed && !showDraft && hasUnresumableDraft()
  const headphoneCount = headphones?.length ?? 0
  const profile = room.profile
  const measured = profile !== null
  const showMeasuredResult = profile !== null && profile.rmsDb !== null
  const stale = measured && (room.stale || !showMeasuredResult)
  const curves = profile?.curves ?? null
  // Refine stays on the profile while its survey is kept.
  const refineRecord = profile?.profileId ? loadRefineRecord(profile.profileId) : null
  const refinable = refineRecord !== null
  const baseVerifyBlocked = profile ? verifyBlockReason(profile, refineRecord, canMeasure) : null
  const verifyProfileId = profile?.profileId ?? null
  const [missingDesignFor, setMissingDesignFor] = useState<string | null>(null)
  useEffect(() => {
    let cancelled = false
    if (!verifyProfileId || baseVerifyBlocked) return
    void api
      .roomHasDesignInput(verifyProfileId)
      .then((available) => {
        if (!cancelled) setMissingDesignFor(available ? null : verifyProfileId)
      })
      .catch(() => {
        // A profile that cannot be read is reported when the check opens.
      })
    return () => {
      cancelled = true
    }
  }, [baseVerifyBlocked, revision, verifyProfileId])
  const designInputMissing =
    !baseVerifyBlocked && missingDesignFor === verifyProfileId && verifyProfileId !== null
  const verifyBlocked =
    baseVerifyBlocked ??
    (designInputMissing ? { code: 'no-design' as const, reason: NO_DESIGN_INPUT_REASON } : null)

  const subtitle = !measured
    ? canMeasure
      ? 'Measure your speakers and room. Correction then aims for a target you choose.'
      : 'Try the demo room, or import a headphone profile.'
    : !showMeasuredResult
      ? 'Your room is measured, but not checked at your seat yet.'
      : stale
        ? 'The last check didn’t pass. Re-verify, or measure again.'
        : 'Your room is measured and verified. Measure again after you move speakers or furniture.'

  const roomTone: HubStateTone = !measured ? 'stale' : stale ? 'stale' : 'done'
  const roomLabel = !measured
    ? 'Not measured'
    : profile.rmsDb === null
      ? 'Not verified'
      : stale
        ? 'Check failed'
        : 'Verified'

  return (
    <div className="nf-page" data-revision={revision}>
      <div>
        <h1 className="text-[28px] font-semibold leading-9 tracking-[-0.03em]">Calibrate</h1>
        <p className="mt-1 max-w-[72ch] text-[13px] leading-5 text-[var(--nf-color-text-secondary)]">
          {subtitle}
        </p>
      </div>

      <div className="mt-5 grid items-stretch gap-4 lg:grid-cols-[minmax(0,2fr)_minmax(0,1fr)]">
        <section
          data-testid="hub-room"
          aria-labelledby="hub-room-title"
          className="nf-card flex flex-col !p-0 overflow-hidden"
        >
          <div className="flex items-start gap-3 px-6 pt-5">
            <span
              className="nf-well flex h-8 w-8 shrink-0 items-center justify-center !rounded-full"
              aria-hidden="true"
            >
              <Box className="h-4 w-4" />
            </span>
            <div className="min-w-0">
              <h2 id="hub-room-title" className="text-[17px] font-semibold">
                Speakers &amp; room
              </h2>
              {measured && (
                <p className="text-[12px] text-[var(--nf-color-text-tertiary)]">
                  {profile.name} · {room.ageLabel}
                </p>
              )}
            </div>
            <span className="ml-auto">
              <StatePill tone={roomTone} label={roomLabel} />
            </span>
          </div>

          {!measured ? (
            <>
              <div className="px-6 pt-5">
                <span
                  className="nf-well flex h-12 w-12 shrink-0 items-center justify-center !rounded-full"
                  aria-hidden="true"
                >
                  <Speaker className="h-5 w-5" />
                </span>
                <h2
                  id="hub-room-title"
                  className="mt-4 text-[24px] font-semibold leading-8 tracking-[-0.02em]"
                >
                  Calibrate speakers
                </h2>
                <p className="mt-2 max-w-[560px] text-[13px] leading-5 text-[var(--nf-color-text-secondary)]">
                  {canMeasure ? (
                    'Hold the mic at each speaker, set your level, then measure a few spots around your seat.'
                  ) : (
                    <RoomUnavailableNote onNavigate={onNavigate} />
                  )}
                </p>
              </div>
              <div className="px-6 pt-5">
                <p className="nf-eyebrow">What you need</p>
                <ul className="mt-3 space-y-3">
                  <li className="flex items-center gap-3">
                    <Mic
                      className="h-4 w-4 shrink-0 text-[var(--nf-color-text-secondary)]"
                      aria-hidden="true"
                    />
                    <p className="text-[13px]">A measurement mic, or your phone</p>
                    <TextButton className="ml-auto" onClick={() => onNavigate('microphones')}>
                      {micDefault ? 'Change' : 'Add calibration file'}
                    </TextButton>
                  </li>
                  <li className="flex items-center gap-3">
                    <Volume2
                      className="h-4 w-4 shrink-0 text-[var(--nf-color-text-secondary)]"
                      aria-hidden="true"
                    />
                    <p className="text-[13px]">Speakers at your usual volume</p>
                  </li>
                  <li className="flex items-center gap-3">
                    <Armchair
                      className="h-4 w-4 shrink-0 text-[var(--nf-color-text-secondary)]"
                      aria-hidden="true"
                    />
                    <p className="text-[13px]">A quiet room</p>
                  </li>
                </ul>
              </div>
              <div className="mt-auto px-6 pb-5 pt-6">
                {canMeasure ? (
                  <Button onClick={() => onNavigate('survey')}>
                    <AudioWaveform className="h-4 w-4" aria-hidden="true" />
                    Calibrate speakers
                  </Button>
                ) : null}
                <p className="mt-3 text-[12px] leading-[18px] text-[var(--nf-color-text-tertiary)]">
                  Your current Correction stays on until you apply a new one.
                </p>
                <p className="mt-1.5 flex flex-wrap items-center gap-1.5 text-[12px] text-[var(--nf-color-text-secondary)]">
                  No mic yet?
                  <button
                    type="button"
                    onClick={() => onNavigate('survey-demo')}
                    className="font-semibold text-[var(--nf-accent-ink)] hover:underline"
                  >
                    Try with a demo room
                  </button>
                </p>
              </div>
            </>
          ) : (
            <>
              {curves ? (
                <>
                  <div className="px-4 pt-3" data-testid="hub-room-chart">
                    <ResponseCurve
                      measured={curves.before}
                      target={curves.target}
                      response={curves.after}
                      height={214}
                      showLegend={false}
                      showNodes={false}
                      ariaLabel="Room response before and after correction, against the target"
                    />
                  </div>
                  <ul className="mt-2 flex gap-[18px] px-6 text-[12px] text-[var(--nf-color-text-secondary)]">
                    <li className="flex items-center gap-2">
                      <span
                        className="h-[2px] w-[18px] bg-[var(--nf-color-chart-series-measured)]"
                        aria-hidden="true"
                      />
                      Before
                    </li>
                    <li className="flex items-center gap-2">
                      <span
                        className="w-[18px] border-t-[1.5px] border-dashed border-[var(--nf-color-chart-series-target)]"
                        aria-hidden="true"
                      />
                      Target
                    </li>
                    <li className="flex items-center gap-2">
                      <span
                        className="h-[3px] w-[18px] rounded-full bg-[var(--nf-color-chart-series-corrected)] shadow-[0_0_6px_var(--nf-glow)]"
                        aria-hidden="true"
                      />
                      After
                    </li>
                  </ul>
                </>
              ) : (
                <div className="nf-well mx-6 mt-3 flex h-[214px] items-center justify-center text-center text-[12px] text-[var(--nf-color-text-secondary)]">
                  Before and after curves appear here after your next measurement.
                </div>
              )}
              <div className="mt-auto flex flex-wrap items-end gap-x-10 gap-y-3 border-t border-[var(--nf-color-border-subtle)] px-6 py-4">
                <div>
                  <p className="text-[17px] font-semibold tabular-nums">{dbValue(profile.rmsDb)}</p>
                  <p className="text-[11.5px] text-[var(--nf-color-text-tertiary)]">RMS error</p>
                </div>
                <div>
                  <p className="text-[17px] font-semibold tabular-nums">
                    {profile.rt60S === null ? '—' : `${profile.rt60S.toFixed(2)} s`}
                  </p>
                  <p className="text-[11.5px] text-[var(--nf-color-text-tertiary)]">RT60</p>
                </div>
                <div>
                  <p className="text-[17px] font-semibold tabular-nums">
                    {profile.latencyMs === null ? '—' : `${profile.latencyMs.toFixed(1)} ms`}
                  </p>
                  <p className="text-[11.5px] text-[var(--nf-color-text-tertiary)]">Latency</p>
                </div>
                <div>
                  <p className="text-[17px] font-semibold tabular-nums">
                    {profile.safetyGainDb === null
                      ? '—'
                      : `${profile.safetyGainDb.toFixed(1).replace('-', '−')} dB`}
                  </p>
                  <p className="text-[11.5px] text-[var(--nf-color-text-tertiary)]">Safety gain</p>
                </div>
              </div>
            </>
          )}
        </section>

        {!measured ? (
          <section
            data-testid="hub-phone"
            aria-labelledby="hub-phone-title"
            className="nf-card flex flex-col !p-0"
          >
            <div className="flex flex-wrap items-center gap-2 px-5 pt-5">
              <h2 id="hub-phone-title" className="text-[15px] font-semibold">
                Use your phone as the mic
              </h2>
              <StatePill tone="empty" label="Optional" />
            </div>
            <p className="mt-3 px-5 text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]">
              A USB or interface mic works on its own. With your phone you can also follow each step
              from your seat.
            </p>
            <div className="mt-auto px-5 pb-5 pt-4">
              {/* Pairing turns Remote on, so the code shows only after the person asks. */}
              {pairOpen ? (
                <PairingSheet variant="pair" inline onClose={() => setPairOpen(false)} />
              ) : (
                <Button variant="secondary" onClick={() => setPairOpen(true)}>
                  <QrCode className="h-4 w-4" aria-hidden="true" />
                  Pair phone
                </Button>
              )}
              <p className="nf-notice mt-4 flex items-start gap-2.5 px-3.5 py-2.5 text-[12px] leading-[18px]">
                <Wifi
                  className="mt-0.5 h-4 w-4 shrink-0 text-[var(--nf-color-text-secondary)]"
                  aria-hidden="true"
                />
                Local network only. Nothing is uploaded.
              </p>
            </div>
          </section>
        ) : (
          <div className="flex flex-col gap-4">
            <section data-testid="hub-steps" aria-label="Calibration" className="nf-card !p-0">
              <h2 className="px-5 pt-4 text-[12.5px] font-semibold text-[var(--nf-color-text-secondary)]">
                Calibration
              </h2>
              <div className="flex items-center gap-3 px-5 py-2.5" data-testid="hub-mic">
                <span
                  className="nf-well flex h-7 w-7 shrink-0 items-center justify-center !rounded-full"
                  aria-hidden="true"
                >
                  <Mic className="h-3.5 w-3.5" />
                </span>
                <div className="min-w-0 flex-1">
                  <p className="text-[13px] font-semibold">Microphone</p>
                  <p className="text-[11.5px] text-[var(--nf-color-text-tertiary)] tabular-nums">
                    {micLabel ?? 'Optional · flat mic assumed'}
                  </p>
                </div>
                <TextButton onClick={() => onNavigate('microphones')}>
                  {micDefault ? 'Change' : 'Add file'}
                </TextButton>
              </div>
              <div className="flex items-center gap-3 px-5 py-2.5">
                <span
                  className="nf-step-badge !h-7 !w-7 shrink-0"
                  data-state="done"
                  aria-hidden="true"
                >
                  <Check className="h-3.5 w-3.5" strokeWidth={2.5} />
                </span>
                <div className="min-w-0 flex-1">
                  <p className="text-[13px] font-semibold">Measured</p>
                  <p className="text-[11.5px] text-[var(--nf-color-text-tertiary)] tabular-nums">
                    {profile.activePoints} {profile.activePoints === 1 ? 'spot' : 'spots'} ·{' '}
                    {room.ageLabel}
                  </p>
                </div>
                {refinable && (
                  <Button
                    variant="secondary"
                    size="sm"
                    data-testid="hub-refine"
                    onClick={() => onNavigate('survey-refine', profile.profileId)}
                  >
                    <Plus className="h-3.5 w-3.5" aria-hidden="true" />
                    Refine
                  </Button>
                )}
              </div>
              <div className="flex items-center gap-3 px-5 py-2.5">
                {stale ? (
                  <span
                    className="nf-well flex h-7 w-7 shrink-0 items-center justify-center !rounded-full text-[var(--nf-color-feedback-warning)]"
                    aria-hidden="true"
                  >
                    <AlertTriangle className="h-3.5 w-3.5" />
                  </span>
                ) : (
                  <span
                    className="nf-step-badge !h-7 !w-7 shrink-0"
                    data-state="done"
                    aria-hidden="true"
                  >
                    <Check className="h-3.5 w-3.5" strokeWidth={2.5} />
                  </span>
                )}
                <div className="min-w-0 flex-1">
                  <p className="text-[13px] font-semibold">{stale ? 'Verify' : 'Verified'}</p>
                  <p className="text-[11.5px] text-[var(--nf-color-text-tertiary)] tabular-nums">
                    {stale
                      ? profile.rmsDb === null
                        ? 'No seat check is recorded yet.'
                        : `Last check didn’t pass · ${dbValue(profile.rmsDb)} RMS`
                      : `${dbValue(profile.rmsDb)} from target at your seat`}
                  </p>
                  {verifyBlocked && (
                    <p
                      id="hub-reverify-reason"
                      data-testid="hub-reverify-reason"
                      className="mt-0.5 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]"
                    >
                      {verifyBlocked.reason}{' '}
                      <TextButton className="inline" onClick={() => onNavigate('survey')}>
                        New measurement
                      </TextButton>
                    </p>
                  )}
                </div>
                {verifyBlocked ? (
                  <Button
                    variant="secondary"
                    size="sm"
                    disabled
                    aria-describedby="hub-reverify-reason"
                  >
                    Re-verify
                  </Button>
                ) : (
                  <TextButton onClick={() => onNavigate('verify', profile.profileId)}>
                    Re-verify
                  </TextButton>
                )}
              </div>
            </section>

            <section
              data-testid="hub-new-measurement"
              aria-labelledby="hub-new-title"
              className="nf-card flex flex-1 flex-col !border-[var(--accent)] p-5 shadow-[var(--nf-accent-glow)]"
            >
              <div className="flex items-center gap-3">
                <span
                  className="nf-well flex h-8 w-8 shrink-0 items-center justify-center !rounded-full"
                  aria-hidden="true"
                >
                  <AudioWaveform className="h-4 w-4" />
                </span>
                <h2 id="hub-new-title" className="text-[15px] font-semibold">
                  New measurement
                </h2>
              </div>
              <p className="mt-3 text-[12px] leading-[17px] text-[var(--nf-color-text-secondary)]">
                Moved speakers or furniture? Your current Correction stays on until you apply a new
                one.
              </p>
              <div className="mt-auto flex flex-wrap items-center gap-3 pt-4">
                {canMeasure ? (
                  <Button onClick={() => onNavigate('survey')}>Start measurement</Button>
                ) : (
                  <p className="text-[12px] leading-[17px] text-[var(--nf-color-text-secondary)]">
                    <RoomUnavailableNote onNavigate={onNavigate} />
                  </p>
                )}
              </div>
            </section>
          </div>
        )}
      </div>

      <div className="mt-4 grid gap-4 md:grid-cols-2">
        <section
          className="nf-card flex items-center gap-4 px-5 py-4"
          data-testid="hub-tile-headphones"
        >
          <span
            className="nf-well flex h-10 w-10 shrink-0 items-center justify-center !rounded-full"
            aria-hidden="true"
          >
            <Headphones className="h-4 w-4" />
          </span>
          <div className="min-w-0 flex-1">
            <div className="flex flex-wrap items-center gap-2">
              <p className="text-[14px] font-semibold">Headphones</p>
              {headphones === null && <StatePill tone="empty" label="Checking…" />}
              {headphones !== null && headphoneCount > 0 && (
                <StatePill tone="done" label={`${headphoneCount} saved`} />
              )}
            </div>
            <p className="text-[12px] text-[var(--nf-color-text-secondary)]">
              {headphoneCount > 0
                ? (headphones ?? []).map((summary) => summary.name).join(' · ')
                : 'Import an AutoEQ or Equalizer APO file for your model.'}
            </p>
          </div>
          {headphoneCount > 0 ? (
            <Button variant="secondary" size="sm" onClick={() => setManaging(true)}>
              Manage
            </Button>
          ) : (
            <Button variant="secondary" size="sm" asChild>
              <a
                href="/calibrate/headphones"
                onClick={(event) => {
                  event.preventDefault()
                  onNavigate('headphones')
                }}
              >
                Set up
              </a>
            </Button>
          )}
          {managing &&
            createPortal(<ProfileManagerSheet onClose={() => setManaging(false)} />, document.body)}
        </section>

        <section
          className="nf-card flex items-center gap-4 px-5 py-4"
          data-testid="hub-tile-impulse"
        >
          <span
            className="nf-well flex h-10 w-10 shrink-0 items-center justify-center !rounded-full"
            aria-hidden="true"
          >
            <FileAudio className="h-4 w-4" />
          </span>
          <div className="min-w-0 flex-1">
            <p className="text-[14px] font-semibold">Impulse response</p>
            <p className="text-[12px] text-[var(--nf-color-text-secondary)]">
              Preview a .wav correction. {HUB_IR_IMPORT.note}
            </p>
          </div>
          <Button variant="secondary" size="sm" onClick={() => onNavigate('import-ir')}>
            Import…
          </Button>
        </section>
      </div>

      {showDraft && (
        <section
          aria-labelledby="hub-draft-title"
          data-testid="hub-draft"
          className="nf-tile mt-3 flex flex-wrap items-center gap-3 px-5 py-3"
        >
          <span
            className="nf-well flex h-8 w-8 shrink-0 items-center justify-center !rounded-full text-[var(--nf-color-text-secondary)]"
            aria-hidden="true"
          >
            <Pause className="h-3.5 w-3.5" />
          </span>
          <div className="min-w-0 flex-1">
            <p className="flex items-center gap-2 text-[13px] font-semibold" id="hub-draft-title">
              Draft measurement
              <StatePill tone="draft" label="In progress" />
            </p>
            <p className="text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]">
              {draft.captured} of {draft.planned} spots · saved {draft.ageLabel} ·{' '}
              {draft.draft.name}
            </p>
          </div>
          {canMeasure && (
            <Button size="sm" onClick={() => onNavigate('survey-resume')}>
              Resume
            </Button>
          )}
          <Button variant="ghost" size="sm" onClick={() => setDiscardOpen(true)}>
            Discard
          </Button>
        </section>
      )}

      {showRestart && (
        <section
          aria-labelledby="hub-restart-title"
          data-testid="hub-draft-restart"
          className="nf-tile mt-3 flex flex-wrap items-center gap-3 px-5 py-3"
        >
          <div className="min-w-0 flex-1">
            <p className="text-[13px] font-semibold" id="hub-restart-title">
              Draft measurement
            </p>
            <p className="text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]">
              This draft is from an older version of the measurement and can’t be resumed.
            </p>
          </div>
          <Button
            size="sm"
            onClick={() =>
              void onDiscardDraft()
                .catch(() => undefined)
                .then(() => onNavigate('survey'))
            }
          >
            Start over
          </Button>
        </section>
      )}

      <p className="mt-4 flex items-center gap-1.5 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
        <Lock className="h-3 w-3" aria-hidden="true" />
        Calibration files stay in Neutrafi’s data folder. Nothing is uploaded.
      </p>

      {discardOpen && (
        <AccessibleDialog
          title="Discard this draft?"
          description={`${
            draft.captured === 0
              ? 'No spot is measured yet.'
              : draft.captured === 1
                ? '1 spot will be lost.'
                : `${draft.captured} spots will be lost.`
          } No profile has been saved from this survey.`}
          onClose={() => setDiscardOpen(false)}
          widthClass="max-w-[420px]"
          footer={
            <>
              <Button
                variant="ghost"
                size="sm"
                onClick={() => setDiscardOpen(false)}
                disabled={discardBusy}
              >
                Keep draft
              </Button>
              <Button
                variant="destructive"
                size="sm"
                disabled={discardBusy}
                onClick={() => {
                  setDiscardBusy(true)
                  setDiscardError(null)
                  void onDiscardDraft()
                    .then(() => {
                      setDiscardOpen(false)
                      setDraftDismissed(true)
                    })
                    .catch((error: unknown) => setDiscardError(String(error)))
                    .finally(() => setDiscardBusy(false))
                }}
              >
                Discard draft
              </Button>
            </>
          }
        >
          {discardError && (
            <p
              role="alert"
              data-tone="danger"
              className="nf-notice px-3.5 py-2.5 text-[12px] leading-[18px]"
            >
              {discardError}
            </p>
          )}
        </AccessibleDialog>
      )}
    </div>
  )
}
