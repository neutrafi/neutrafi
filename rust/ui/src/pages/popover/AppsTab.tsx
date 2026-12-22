import { Volume2 } from 'lucide-react'
import { useEffect, useId, useLayoutEffect, useRef, useState, type CSSProperties } from 'react'
import { AppIcon } from '@/components/apps/AppIcon'
import { EmptyState } from '@/components/EmptyState'
import type { MasterVolume } from '@/hooks/useMasterVolume'
import { perAppAccess } from '@/lib/appsAccess'
import { setAppLevel, setAppMuted, type AppLevel, type AppsState } from '@/lib/appsApi'
import { VolumeThrottle } from '@/lib/volumeThrottle'

const NO_OUTPUT = 'No output · choose one in Outputs'
const HELP_NOTE =
  'Click an app icon to mute it. Skips correction means Correction leaves the app alone.'

/**
 * The Apps tab: a small mixer. The first row is the master volume; then one
 * row per app with its icon (click to mute), a level and the level in percent.
 * Levels and mutes follow the Apps page's rules and reasons (lib/appsAccess).
 */
export function AppsTab({
  master,
  outputMissing,
  state,
  error,
  onState,
}: {
  master: MasterVolume
  outputMissing: boolean
  state: AppsState | null
  error: string | null
  onState: (next: AppsState) => void
}) {
  const masterReasonId = useId()
  const appsReasonId = useId()
  const [notice, setNotice] = useState<string | null>(null)
  const access = perAppAccess(state)
  const maxLevel = state?.capabilities?.maxLevel ?? 100
  const masterReason = outputMissing ? NO_OUTPUT : master.reason
  const masterDisabled = !master.writable || outputMissing
  const systemMixer = state?.capabilities?.systemMixer === true

  const run = (action: () => Promise<AppsState>) =>
    action().then(
      (next) => {
        setNotice(null)
        onState(next)
      },
      (caught: unknown) => setNotice(caught instanceof Error ? caught.message : String(caught)),
    )

  if (!state) {
    return (
      <p role="alert" className="pt-3 text-[12px] leading-4 text-[var(--nf-color-feedback-danger)]">
        {error ? `Couldn't load apps. ${error}` : 'Loading apps…'}
      </p>
    )
  }

  return (
    <section aria-label="App mixer" className="flex min-h-0 flex-1 flex-col pt-3">
      <div className="grid grid-cols-[32px_minmax(0,1fr)_minmax(0,1.6fr)_44px] items-center gap-2.5">
        <span className="flex h-8 w-8 items-center justify-center rounded-full bg-[var(--nf-color-surface-sunken)]">
          <Volume2 className="h-4 w-4" aria-hidden="true" />
        </span>
        <label htmlFor="mixer-master" className="truncate text-[13px] font-semibold">
          Everything
        </label>
        <input
          id="mixer-master"
          type="range"
          className="nf-range min-w-0"
          min={0}
          max={100}
          step={1}
          value={master.value ?? 0}
          disabled={masterDisabled}
          aria-describedby={masterReason ? masterReasonId : undefined}
          aria-label="Everything"
          aria-valuetext={master.muted ? 'Muted' : `${master.value ?? 0} percent`}
          style={{ '--range-progress': `${master.value ?? 0}%` } as CSSProperties}
          onChange={(event) => master.setValue(Number(event.target.value))}
        />
        <span
          className={
            master.muted
              ? 'text-right text-[12px] font-semibold text-[var(--nf-color-feedback-danger)]'
              : 'text-right text-[13px] font-semibold tabular-nums'
          }
        >
          {master.muted ? 'Muted' : `${master.value ?? 0}%`}
        </span>
      </div>

      {masterReason && (
        <p
          id={masterReasonId}
          className="mt-2 text-[11.5px] leading-4 text-[var(--nf-color-text-secondary)]"
        >
          {masterReason}
        </p>
      )}
      {access.disabledReason && (
        <p
          id={appsReasonId}
          className="mt-2 text-[11.5px] leading-4 text-[var(--nf-color-text-secondary)]"
        >
          {access.disabledReason}
        </p>
      )}
      {master.writeError && (
        <p
          role="alert"
          className="mt-1 text-[11px] leading-[14px] text-[var(--nf-color-feedback-warning)]"
        >
          {master.writeError}
        </p>
      )}
      {notice && (
        <p
          role="alert"
          className="mt-1 text-[11px] leading-[14px] text-[var(--nf-color-feedback-danger)]"
        >
          {notice}
        </p>
      )}

      {state.apps.length === 0 ? (
        <div className="mt-3">
          <EmptyState
            title="No app is playing"
            body="Apps appear here while they play, so you can set each level or mute it."
            icon={<Volume2 className="h-5 w-5" aria-hidden="true" />}
          />
        </div>
      ) : (
        <ul aria-label="App levels" className="mt-3 flex min-h-0 flex-col gap-2.5 overflow-y-auto">
          {state.apps.map((app) => (
            <AppMixRow
              key={app.id}
              app={app}
              levelsDisabled={access.levelsDisabled}
              reasonId={appsReasonId}
              notPlaying={systemMixer && !app.playing}
              maxLevel={maxLevel}
              onLevel={(level) => run(() => setAppLevel(app.id, level))}
              onMute={(muted) => void run(() => setAppMuted(app.id, muted))}
            />
          ))}
        </ul>
      )}

      {state.apps.length > 0 && (
        <p className="mt-3 text-[11px] leading-[14px] text-[var(--nf-color-text-tertiary)]">
          {HELP_NOTE}
        </p>
      )}
    </section>
  )
}

function AppMixRow({
  app,
  levelsDisabled,
  notPlaying,
  reasonId,
  maxLevel,
  onLevel,
  onMute,
}: {
  app: AppLevel
  /** Levels are paused for every app (permission, Correction off, build). */
  levelsDisabled: boolean
  /** The system mixer cannot set this app's level until it plays. */
  notPlaying: boolean
  /** Explains `levelsDisabled`; shown once above the list. */
  reasonId: string
  maxLevel: number
  /** Resolves once the level is applied, so the slider can drop its draft. */
  onLevel: (level: number) => Promise<void>
  onMute: (muted: boolean) => void
}) {
  const noteId = useId()
  const excluded = app.status === 'excluded'
  const controlDisabled = levelsDisabled || notPlaying || excluded
  // While dragging, show the thumb where the pointer is and send at most one
  // level per 50 ms; a reply that arrives mid-drag cannot pull it back.
  const [draft, setDraft] = useState<number | null>(null)
  const onLevelRef = useRef(onLevel)
  useLayoutEffect(() => {
    onLevelRef.current = onLevel
  })
  const throttleRef = useRef<VolumeThrottle | null>(null)
  const throttle = () =>
    (throttleRef.current ??= new VolumeThrottle({
      intervalMs: 50,
      commit: (value) => onLevelRef.current(value),
    }))
  useEffect(() => () => throttleRef.current?.cancel(), [])
  const level = draft ?? app.level
  const settle = () => {
    if (draft === null) return
    void throttle()
      .flush()
      .finally(() => setDraft(null))
  }
  // Every disabled control names its reason: the shared one above, or the row's own note.
  const describedBy = levelsDisabled ? reasonId : notPlaying ? noteId : undefined

  const icon = (
    <AppIcon
      identifier={app.identifier}
      name={app.name}
      color={app.color}
      initial={app.initial}
      className="h-8 w-8 text-[13px]"
    />
  )

  return (
    <li
      className="grid grid-cols-[32px_minmax(0,1fr)_minmax(0,1.6fr)_44px] items-center gap-2.5"
      data-testid={`mixer-row-${app.identifier}`}
    >
      {excluded ? (
        icon
      ) : (
        <button
          type="button"
          className="flex h-8 w-8 items-center justify-center rounded-full disabled:opacity-45"
          aria-label={app.muted ? `Unmute ${app.name}` : `Mute ${app.name}`}
          aria-pressed={app.muted}
          aria-describedby={describedBy}
          disabled={controlDisabled}
          onClick={() => onMute(!app.muted)}
        >
          {icon}
        </button>
      )}
      <div className="min-w-0">
        <p className="truncate text-[13px] font-semibold">{app.name}</p>
        {notPlaying && !levelsDisabled && (
          <p
            id={noteId}
            className="truncate text-[11px] leading-[14px] text-[var(--nf-color-text-tertiary)]"
          >
            Starts when this app plays.
          </p>
        )}
      </div>

      {excluded ? (
        <span className="col-span-2 text-[12px] text-[var(--nf-color-text-secondary)]">
          Skips correction
        </span>
      ) : (
        <>
          <input
            type="range"
            className="nf-range min-w-0"
            min={0}
            max={maxLevel}
            step={1}
            value={level}
            disabled={controlDisabled}
            aria-label={`${app.name} level`}
            aria-describedby={describedBy}
            aria-valuetext={`${level} percent${app.muted ? ', muted' : ''}`}
            style={
              {
                '--range-progress': `${maxLevel > 0 ? Math.min(100, (level / maxLevel) * 100) : 0}%`,
              } as CSSProperties
            }
            onChange={(event) => {
              const next = Number(event.target.value)
              setDraft(next)
              throttle().push(next)
            }}
            onPointerUp={settle}
            onKeyUp={settle}
            onBlur={settle}
          />
          <span
            className={
              app.muted
                ? 'text-right text-[12px] font-semibold text-[var(--nf-color-feedback-danger)]'
                : 'text-right text-[13px] font-semibold tabular-nums'
            }
          >
            {app.muted ? 'Muted' : `${level}%`}
          </span>
        </>
      )}
    </li>
  )
}
