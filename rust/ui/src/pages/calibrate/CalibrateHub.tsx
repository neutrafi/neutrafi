import { useState, type ReactNode } from 'react'
import {
  AlertTriangle,
  ArrowRight,
  FileAudio,
  Headphones,
  Import,
  Mic,
  Pause,
  ShieldCheck,
  Sparkles,
} from 'lucide-react'
import { Button } from '@/components/ui/button'
import { cn } from '@/lib/utils'
import {
  HUB_HEADPHONES,
  HUB_IR_IMPORT,
  defaultMicrophone,
  hubRoomModel,
  mockDraft,
} from '@/pages/calibrate/calibrateMock'
import type { HubStateTone } from '@/pages/calibrate/calibrateMock'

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

const STATE_STYLES: Record<HubStateTone, { background: string; color: string; border: string }> = {
  done: {
    background: 'var(--nf-color-feedback-live-surface)',
    color: 'var(--nf-color-feedback-live)',
    border: 'var(--nf-color-feedback-live-surface)',
  },
  partly: {
    background: 'var(--nf-color-feedback-measuring-surface)',
    color: 'var(--nf-color-feedback-measuring)',
    border: 'var(--nf-color-feedback-measuring-surface)',
  },
  empty: {
    background: 'var(--nf-color-feedback-neutral-surface)',
    color: 'var(--nf-color-feedback-neutral)',
    border: 'var(--nf-color-feedback-neutral-surface)',
  },
  stale: {
    background: 'var(--nf-color-feedback-warning-surface)',
    color: 'var(--nf-color-feedback-warning)',
    border: 'var(--nf-color-feedback-warning-surface)',
  },
  draft: {
    background: 'var(--nf-color-feedback-info-surface)',
    color: 'var(--nf-color-feedback-info)',
    border: 'var(--nf-color-feedback-info-surface)',
  },
}

function StatePill({ tone, label }: { tone: HubStateTone; label: string }) {
  const style = STATE_STYLES[tone]
  return (
    <span
      className="inline-flex items-center gap-1 rounded-full border px-2 py-0.5 font-mono text-[8px] font-semibold leading-4"
      style={{ background: style.background, color: style.color, borderColor: style.border }}
    >
      <span className="h-1 w-1 rounded-full bg-current" aria-hidden="true" />
      {label}
    </span>
  )
}

function HubCard({
  title,
  icon,
  tone,
  stateLabel,
  meta,
  detail,
  accent,
  children,
}: {
  title: string
  icon: ReactNode
  tone: HubStateTone
  stateLabel: string
  meta: string
  detail?: string
  accent?: boolean
  children?: ReactNode
}) {
  return (
    <section
      aria-labelledby={`hub-${title.toLowerCase().replace(/[^a-z]+/g, '-')}`}
      className={cn(
        'flex min-h-[154px] flex-col rounded-card border bg-[var(--nf-color-surface-raised)] p-4 shadow-raised',
        accent
          ? 'border-[var(--nf-color-feedback-warning)]'
          : 'border-[var(--nf-color-border-default)]',
      )}
    >
      <div className="flex items-start gap-2.5">
        <span
          className="mt-0.5 flex h-7 w-7 shrink-0 items-center justify-center rounded-field bg-[var(--nf-color-surface-sunken)] text-[var(--nf-color-text-secondary)]"
          aria-hidden="true"
        >
          {icon}
        </span>
        <div className="min-w-0 flex-1">
          <div className="flex flex-wrap items-center gap-2">
            <h2
              id={`hub-${title.toLowerCase().replace(/[^a-z]+/g, '-')}`}
              className="text-[13px] font-semibold leading-5"
            >
              {title}
            </h2>
            <StatePill tone={tone} label={stateLabel} />
          </div>
          <p className="mt-1 font-mono text-[9px] leading-4 text-[var(--nf-color-text-secondary)]">
            {meta}
          </p>
          {detail && (
            <p className="mt-0.5 text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
              {detail}
            </p>
          )}
        </div>
      </div>
      {children && <div className="mt-3 flex flex-wrap items-center gap-2">{children}</div>}
    </section>
  )
}

/** S-CAL-HUB — route to room, headphones, mic, import and verify. */
export function CalibrateHub({ onNavigate, onDiscardDraft, revision = 0 }: CalibrateHubProps) {
  const [discardOpen, setDiscardOpen] = useState(false)
  const [discardError, setDiscardError] = useState<string | null>(null)
  const [discardBusy, setDiscardBusy] = useState(false)
  const [draftDismissed, setDraftDismissed] = useState(false)
  const room = hubRoomModel()
  const draft = mockDraft()
  const microphone = defaultMicrophone()
  const showDraft = !draftDismissed && draft.captured > 0

  return (
    <div className="nf-page" data-revision={revision}>
      <div className="flex flex-wrap items-end justify-between gap-3">
        <div>
          <h1 className="text-[28px] font-semibold leading-9 tracking-[-0.03em]">Calibrate</h1>
          <p className="mt-1 max-w-[72ch] text-[13px] leading-5 text-[var(--nf-color-text-secondary)]">
            Measure speakers and rooms, import headphones and microphone files, and verify the
            result. Everything stays on this machine.
          </p>
        </div>
        <span className="rounded-full border border-[var(--nf-color-border-default)] bg-[var(--nf-color-surface-raised)] px-2.5 py-1 font-mono text-[9px] text-[var(--nf-color-text-secondary)]">
          1 profile · 2 headphone files
        </span>
      </div>

      <div className="mt-5 grid gap-4 lg:grid-cols-2">
        <HubCard
          title="Speakers & room"
          icon={<ShieldCheck className="h-4 w-4" />}
          tone={room.stale ? 'stale' : 'done'}
          stateLabel={room.stale ? 'Stale · room changed' : 'Done · verified'}
          meta={`${room.profile.name} · ${room.profile.points} points · ${room.ageLabel}`}
          detail={
            room.stale
              ? 'Furniture or placement changed. Re-survey, or quick re-verify first.'
              : `14 bands · IIR · ${room.profile.latencyMs.toFixed(1)} ms · safety gain ${room.profile.safetyGainDb.toFixed(1)} dB`
          }
          accent={room.stale}
        >
          <Button size="sm" onClick={() => onNavigate('survey')}>
            New survey
          </Button>
          <Button variant="secondary" size="sm" onClick={() => onNavigate('survey-demo')}>
            Demo room (simulated)
          </Button>
          <Button variant="ghost" size="sm" onClick={() => onNavigate('verify')}>
            {room.stale ? 'Re-verify now' : 'Quick re-verify'}
          </Button>
        </HubCard>

        <HubCard
          title="Headphones"
          icon={<Headphones className="h-4 w-4" />}
          tone="partly"
          stateLabel={`Partly set up · ${HUB_HEADPHONES.count} files`}
          meta={HUB_HEADPHONES.names}
          detail={HUB_HEADPHONES.lastUsed}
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
          <span className="font-mono text-[9px] text-[var(--nf-color-text-tertiary)]">
            import only · v1
          </span>
        </HubCard>

        {showDraft ? (
          <HubCard
            title="Draft survey"
            icon={<Pause className="h-4 w-4" />}
            tone="draft"
            stateLabel="In progress"
            meta={`${draft.captured} of ${draft.budget} points · saved ${draft.ageLabel}`}
            detail={`${draft.draft.name} · ${draft.draft.seat} · ${
              draft.draft.points.filter((point) => point.skipped).length
            } skipped`}
          >
            <Button size="sm" onClick={() => onNavigate('survey-resume')}>
              Resume
            </Button>
            <Button variant="ghost" size="sm" onClick={() => setDiscardOpen(true)}>
              Discard
            </Button>
          </HubCard>
        ) : (
          <HubCard
            title="Draft survey"
            icon={<Pause className="h-4 w-4" />}
            tone="empty"
            stateLabel="None"
            meta="No survey in progress"
            detail="Surveys you start appear here until you save or discard them."
          >
            <Button variant="secondary" size="sm" onClick={() => onNavigate('survey')}>
              Start a new survey
            </Button>
          </HubCard>
        )}

        <HubCard
          title="Import"
          icon={<Import className="h-4 w-4" />}
          tone="empty"
          stateLabel="Not set up"
          meta={HUB_IR_IMPORT.last}
          detail={HUB_IR_IMPORT.note}
        >
          <Button variant="secondary" size="sm" onClick={() => onNavigate('import-ir')}>
            Import correction…
          </Button>
          <FileAudio
            className="h-3.5 w-3.5 text-[var(--nf-color-text-tertiary)]"
            aria-hidden="true"
          />
          <span className="font-mono text-[9px] text-[var(--nf-color-text-tertiary)]">
            WAV · REW text
          </span>
        </HubCard>

        <HubCard
          title="Microphone"
          icon={<Mic className="h-4 w-4" />}
          tone="done"
          stateLabel="Done · default"
          meta={`${microphone.model} · ${microphone.orientation ?? 0}° · serial ${
            microphone.serial ?? '—'
          }`}
          detail={`${microphone.range} · used by ${microphone.usedBy} profiles · hash checked`}
        >
          <Button variant="secondary" size="sm" onClick={() => onNavigate('microphones')}>
            Manage microphones
          </Button>
        </HubCard>

        <HubCard
          title="Verify"
          icon={
            room.stale ? <AlertTriangle className="h-4 w-4" /> : <Sparkles className="h-4 w-4" />
          }
          tone={room.stale ? 'stale' : 'done'}
          stateLabel={
            room.stale ? 'Stale · room changed' : `${room.profile.rmsDb.toFixed(1)} dB RMS`
          }
          meta={
            room.stale
              ? `Last verified ${room.ageLabel} · 1.4 dB RMS`
              : `Verified ${room.ageLabel} · 3 held-out points`
          }
          detail={
            room.stale
              ? 'A drift fingerprint changed. Quick re-verify one point, or re-survey.'
              : 'RT60 0.31 s · latency 2.1 ms · clipping none'
          }
          accent={room.stale}
        >
          <Button variant="secondary" size="sm" onClick={() => onNavigate('verify')}>
            Open verification
          </Button>
          <span className="font-mono text-[9px] text-[var(--nf-color-text-tertiary)]">⌘⇧R</span>
        </HubCard>
      </div>

      <p className="mt-4 flex items-center gap-1.5 text-[10px] leading-4 text-[var(--nf-color-text-tertiary)]">
        <ArrowRight className="h-3 w-3" aria-hidden="true" />
        Microphone and IR files are copied into Neutrafi’s data folder and hashed. Nothing is
        uploaded.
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
            className="relative z-10 w-full max-w-[420px] rounded-dialog border border-[var(--nf-color-border-default)] bg-[var(--nf-color-surface-overlay)] p-5 shadow-overlay"
          >
            <h2 id="discard-draft-title" className="text-[16px] font-semibold">
              Discard this draft?
            </h2>
            <p
              id="discard-draft-copy"
              className="mt-1 text-[12px] leading-5 text-[var(--nf-color-text-secondary)]"
            >
              {draft.captured} sample points will be lost. No profile has been saved from this
              survey.
            </p>
            {discardError && (
              <p role="alert" className="mt-2 text-[12px]">
                {discardError}
              </p>
            )}
            <div className="mt-4 flex justify-end gap-2">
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
