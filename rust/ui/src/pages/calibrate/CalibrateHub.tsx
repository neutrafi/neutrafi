import { useState, type ReactNode } from 'react'
import {
  AlertTriangle,
  ArrowRight,
  Check,
  Headphones,
  Import,
  Mic,
  Pause,
  ShieldCheck,
  Sparkles,
} from 'lucide-react'
import { Button } from '@/components/ui/button'
import { cn } from '@/lib/utils'
import { loadSavedDraft } from '@/lib/survey'
import { HUB_IR_IMPORT, hubRoomModel, mockDraft } from '@/pages/calibrate/calibrateMock'
import type { HubStateTone } from '@/pages/calibrate/calibrateMock'
import { useHeadphoneProfiles } from '@/pages/calibrate/useHeadphoneProfiles'

export type CalibrateRoute =
  | 'hub'
  | 'survey'
  | 'survey-resume'
  | 'survey-demo'
  | 'microphones'
  | 'import-ir'
  | 'verify'
  | 'headphones'

interface CalibrateHubProps {
  onNavigate: (route: CalibrateRoute) => void
  onDiscardDraft: () => Promise<void>
  revision?: number
}

/** Status pill tone (styles.css .nf-badge): status colours stay fixed, a draft uses the accent. */
const STATE_TONES: Record<HubStateTone, string> = {
  done: 'live',
  partly: 'accent',
  empty: 'neutral',
  stale: 'warning',
  draft: 'accent',
}

function StatePill({ tone, label }: { tone: HubStateTone; label: string }) {
  return (
    <span className="nf-badge !h-5 !gap-1.5 !px-2 !text-[10.5px]" data-tone={STATE_TONES[tone]}>
      <span className="nf-badge-dot !h-1.5 !w-1.5" aria-hidden="true" />
      {label}
    </span>
  )
}

/** One row of the setup checklist. Rows carry secondary actions only. */
function ChecklistRow({
  title,
  icon,
  tone,
  stateLabel,
  meta,
  detail,
  optional,
  children,
}: {
  title: string
  icon: ReactNode
  tone: HubStateTone
  stateLabel: string
  meta: string
  detail?: string
  optional?: boolean
  children?: ReactNode
}) {
  const id = `hub-${title.toLowerCase().replace(/[^a-z]+/g, '-')}`
  return (
    <li>
      <section
        aria-labelledby={id}
        className="flex flex-wrap items-center gap-3 px-5 py-3.5"
        data-testid={`hub-row-${title.toLowerCase().replace(/[^a-z]+/g, '-')}`}
      >
        <span
          className={cn(
            'flex h-8 w-8 shrink-0 items-center justify-center rounded-full',
            tone === 'done'
              ? 'nf-step-badge !h-8 !w-8'
              : 'nf-well !rounded-full text-[var(--nf-color-text-secondary)]',
          )}
          data-state={tone === 'done' ? 'done' : undefined}
          aria-hidden="true"
        >
          {tone === 'done' ? <Check className="h-4 w-4" strokeWidth={2.5} /> : icon}
        </span>
        <div className="min-w-0 flex-1">
          <div className="flex flex-wrap items-center gap-2">
            <h2 id={id} className="text-[13px] font-semibold leading-5">
              {title}
            </h2>
            <StatePill tone={tone} label={stateLabel} />
            {optional && stateLabel !== 'Optional' && (
              <span className="text-[11px] text-[var(--nf-color-text-tertiary)]">Optional</span>
            )}
          </div>
          <p className="mt-0.5 text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]">
            {meta}
          </p>
          {detail && (
            <p className="text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">{detail}</p>
          )}
        </div>
        {children && <div className="flex flex-wrap items-center gap-2">{children}</div>}
      </section>
    </li>
  )
}

/**
 * S-CAL-HUB as a checklist (audit F-11). One primary next action sits on top;
 * the rows below carry secondary actions, and a saved draft is a quiet row.
 */
export function CalibrateHub({ onNavigate, onDiscardDraft, revision = 0 }: CalibrateHubProps) {
  const [discardOpen, setDiscardOpen] = useState(false)
  const [discardError, setDiscardError] = useState<string | null>(null)
  const [discardBusy, setDiscardBusy] = useState(false)
  const [draftDismissed, setDraftDismissed] = useState(false)
  const room = hubRoomModel()
  const draft = mockDraft()
  const headphones = useHeadphoneProfiles(revision)
  const showDraft = !draftDismissed && (draft.captured > 0 || loadSavedDraft() !== null)
  const headphoneCount = headphones?.length ?? 0

  return (
    <div className="nf-page" data-revision={revision}>
      <div>
        <h1 className="text-[28px] font-semibold leading-9 tracking-[-0.03em]">Calibrate</h1>
        <p className="mt-1 max-w-[72ch] text-[13px] leading-5 text-[var(--nf-color-text-secondary)]">
          Measure your speakers and room, add headphone corrections, and check the result.
          Everything stays on this machine.
        </p>
      </div>

      {room.stale ? (
        <section
          aria-labelledby="hub-next-title"
          data-testid="hub-next"
          className="nf-card mt-5 flex flex-wrap items-center gap-4 !border-[var(--accent)] p-5"
        >
          <div className="min-w-0 flex-1">
            <h2 id="hub-next-title" className="mt-0.5 text-[17px] font-semibold">
              Measure your room
            </h2>
            <p className="mt-1 max-w-[60ch] text-[12px] leading-5 text-[var(--nf-color-text-secondary)]">
              Quick takes about 5 minutes and three positions. Choose Detailed if you want every
              setting.
            </p>
          </div>
          <Button size="lg" onClick={() => onNavigate('survey')}>
            New measurement
            <ArrowRight className="h-4 w-4" aria-hidden="true" />
          </Button>
        </section>
      ) : (
        <section
          aria-labelledby="hub-next-title"
          data-testid="hub-next"
          className="nf-card mt-5 flex flex-wrap items-center gap-4 p-5"
        >
          <div className="min-w-0 flex-1">
            <p className="nf-eyebrow">Status</p>
            <h2 id="hub-next-title" className="mt-0.5 text-[17px] font-semibold">
              Your room is set up
            </h2>
            <p className="mt-1 text-[12px] leading-5 text-[var(--nf-color-text-secondary)]">
              Measure again if you move the speakers or change the room.
            </p>
          </div>
        </section>
      )}

      <ol
        className="nf-card mt-4 divide-y divide-[var(--nf-color-border-subtle)] overflow-hidden !p-0"
        aria-label="Calibration checklist"
      >
        <ChecklistRow
          title="Microphone"
          icon={<Mic className="h-3.5 w-3.5" />}
          optional
          tone="empty"
          stateLabel="Optional"
          meta="Add a calibration file for your measurement microphone."
          detail="Without one, measurements assume a flat microphone."
        >
          <Button variant="secondary" size="sm" onClick={() => onNavigate('microphones')}>
            Manage microphones
          </Button>
        </ChecklistRow>

        <ChecklistRow
          title="Speakers & room"
          icon={<ShieldCheck className="h-3.5 w-3.5" />}
          tone={room.stale ? 'stale' : 'done'}
          stateLabel={room.stale ? 'Needs measuring' : 'Done · verified'}
          meta={
            room.profile
              ? `${room.profile.name} · ${room.profile.points} points · ${room.ageLabel}`
              : 'No room measured yet'
          }
          detail={
            !room.profile
              ? 'Measure once to design a Correction for this room.'
              : room.stale
                ? 'The last verification failed. Measure again or re-verify.'
                : `${room.profile.latencyMs.toFixed(1)} ms latency · safety gain ${room.profile.safetyGainDb.toFixed(1)} dB`
          }
        >
          {!room.stale && (
            <Button variant="secondary" size="sm" onClick={() => onNavigate('survey')}>
              New measurement
            </Button>
          )}
        </ChecklistRow>

        <ChecklistRow
          title="Verify"
          icon={
            room.stale ? (
              <AlertTriangle className="h-3.5 w-3.5" />
            ) : (
              <Sparkles className="h-3.5 w-3.5" />
            )
          }
          tone={room.stale ? 'empty' : 'done'}
          stateLabel={
            room.profile && !room.stale
              ? `${room.profile.rmsDb.toFixed(1)} dB RMS`
              : 'After measuring'
          }
          meta={
            room.profile
              ? `Last verified ${room.ageLabel} · ${room.profile.rmsDb.toFixed(1)} dB RMS`
              : 'Nothing to verify yet'
          }
          detail={
            !room.profile
              ? 'Verification compares a new point against the saved measurement.'
              : room.stale
                ? 'A quick re-verify of one point shows whether the old correction still holds.'
                : `RT60 ${room.profile.rt60S.toFixed(2)} s · latency ${room.profile.latencyMs.toFixed(1)} ms`
          }
        >
          <Button
            variant="secondary"
            size="sm"
            onClick={() => onNavigate('verify')}
            disabled={!room.profile}
          >
            {room.stale ? 'Quick re-verify' : 'Open verification'}
          </Button>
        </ChecklistRow>

        <ChecklistRow
          title="Headphones"
          icon={<Headphones className="h-3.5 w-3.5" />}
          optional
          tone={headphoneCount > 0 ? 'done' : 'empty'}
          stateLabel={
            headphones === null
              ? 'Checking…'
              : headphoneCount > 0
                ? `${headphoneCount} saved`
                : 'None yet'
          }
          meta={
            headphoneCount > 0
              ? (headphones ?? []).map((profile) => profile.name).join(' · ')
              : 'No headphone corrections saved'
          }
          detail="Import a correction file you downloaded. Nothing is uploaded."
        >
          <Button variant="secondary" size="sm" asChild>
            <a
              href="/calibrate/headphones"
              onClick={(event) => {
                event.preventDefault()
                onNavigate('headphones')
              }}
            >
              Set up headphones
            </a>
          </Button>
        </ChecklistRow>

        <ChecklistRow
          title="Import"
          icon={<Import className="h-3.5 w-3.5" />}
          optional
          tone="empty"
          stateLabel="Not set up"
          meta="No impulse response imported"
          detail={HUB_IR_IMPORT.note}
        >
          <Button variant="secondary" size="sm" onClick={() => onNavigate('import-ir')}>
            Import correction…
          </Button>
        </ChecklistRow>
      </ol>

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
              {draft.captured} of {draft.budget} points · saved {draft.ageLabel} ·{' '}
              {draft.draft.name}
            </p>
          </div>
          <Button size="sm" onClick={() => onNavigate('survey-resume')}>
            Resume
          </Button>
          <Button variant="ghost" size="sm" onClick={() => setDiscardOpen(true)}>
            Discard
          </Button>
        </section>
      )}

      <p className="mt-4 flex flex-wrap items-center gap-x-3 gap-y-1 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
        <span className="flex items-center gap-1.5">
          <ArrowRight className="h-3 w-3" aria-hidden="true" />
          Microphone and IR files are copied into Neutrafi’s data folder and hashed. Nothing is
          uploaded.
        </span>
        <button
          type="button"
          onClick={() => onNavigate('survey-demo')}
          className="rounded-full font-medium text-[var(--nf-accent-ink)] underline-offset-2 hover:underline"
        >
          Try with a demo room
        </button>
      </p>

      {discardOpen && (
        <div className="fixed inset-0 z-[var(--nf-z-dialog)] flex items-center justify-center p-4">
          <div
            className="absolute inset-0 bg-[var(--nf-color-surface-scrim)]"
            onClick={() => setDiscardOpen(false)}
            aria-hidden="true"
          />
          <div
            role="alertdialog"
            aria-modal="true"
            aria-labelledby="discard-draft-title"
            aria-describedby="discard-draft-copy"
            className="nf-dialog relative z-10 w-full max-w-[420px] p-6 animate-nf-rise-in"
          >
            <h2 id="discard-draft-title" className="text-[17px] font-semibold leading-6">
              Discard this draft?
            </h2>
            <p
              id="discard-draft-copy"
              className="mt-1.5 text-[12px] leading-[18px] text-[var(--nf-color-text-secondary)]"
            >
              {draft.captured} sample points will be lost. No profile has been saved from this
              survey.
            </p>
            {discardError && (
              <p
                role="alert"
                data-tone="danger"
                className="nf-notice mt-3 px-3.5 py-2.5 text-[12px] leading-[18px]"
              >
                {discardError}
              </p>
            )}
            <div className="mt-5 flex justify-end gap-2">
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
            </div>
          </div>
        </div>
      )}
    </div>
  )
}
