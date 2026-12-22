import { useCallback, useEffect, useRef, useState } from 'react'
import {
  AlertTriangle,
  ArrowLeft,
  ChevronLeft,
  ChevronRight,
  CircleCheck,
  FileUp,
} from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Slider } from '@/components/ui/slider'
import { useCheck } from '@/hooks/useCheck'
import { ApiError } from '@/lib/api'
import {
  MAX_TRANSLATION_DEVICES,
  TRANSLATION_DEVICES,
  USER_FILE_DEVICE_ID,
  activeTranslationDevice,
  cycleTranslationDevice,
  toggleTranslationDevice,
  translationCheckSettings,
} from '@/lib/check'
import { CheckLiveNote } from '@/pages/check/CheckLiveNote'

interface UserFile {
  name: string
  text: string
}

function errorText(cause: unknown): string {
  if (cause instanceof ApiError && cause.line !== undefined) {
    return `Line ${cause.line}: ${cause.message}`
  }
  return cause instanceof Error ? cause.message : String(cause)
}

function formatDb(db: number): string {
  return `${db > 0 ? '+' : ''}${db.toFixed(1)} dB`
}

/** S-CHK-TRANSLATION — device cards, provenance, level-matched cycling. */
export function TranslationCheck({ onExit }: { onExit: () => void }) {
  const { set, live, active: checkActive, matchDb } = useCheck()
  const [selection, setSelection] = useState<string[]>(['laptop'])
  const [activeIndex, setActiveIndex] = useState(0)
  const [offsetDb, setOffsetDb] = useState(0)
  const [message, setMessage] = useState<string | null>(null)
  const [file, setFile] = useState<UserFile | null>(null)
  const fileInput = useRef<HTMLInputElement>(null)

  const active = activeTranslationDevice(selection, activeIndex)

  // Play the active card while the live chain runs (again after a restart).
  // A file the importer rejects is dropped again.
  useEffect(() => {
    if (!live) return
    set(translationCheckSettings(active, offsetDb, file)).catch((cause: unknown) => {
      setMessage(errorText(cause))
      if (active?.kind !== 'user-file') return
      setFile(null)
      setSelection((current) => current.filter((id) => id !== USER_FILE_DEVICE_ID))
      setActiveIndex(0)
    })
  }, [active, offsetDb, file, set, live])

  const select = (id: string) => {
    if (id === USER_FILE_DEVICE_ID && !file && !selection.includes(id)) {
      fileInput.current?.click()
      return
    }
    const result = toggleTranslationDevice(selection, id)
    setSelection(result.selection)
    setMessage(result.message)
    if (result.selection.length > 0) setActiveIndex(0)
  }

  const onFile = async (chosen: File | undefined) => {
    if (!chosen) return
    const text = await chosen.text()
    const result = selection.includes(USER_FILE_DEVICE_ID)
      ? { selection, accepted: true, message: null }
      : toggleTranslationDevice(selection, USER_FILE_DEVICE_ID)
    setMessage(result.message)
    if (!result.accepted) return
    setFile({ name: chosen.name, text })
    setSelection(result.selection)
    setActiveIndex(result.selection.indexOf(USER_FILE_DEVICE_ID))
  }

  const cycle = useCallback(
    (direction: 1 | -1) => {
      if (selection.length === 0) return
      setActiveIndex((current) => cycleTranslationDevice(selection, current, direction))
      setOffsetDb(0)
    },
    [selection],
  )

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null
      const editable =
        target instanceof HTMLElement &&
        (target.isContentEditable ||
          ['INPUT', 'TEXTAREA', 'SELECT'].includes(target.tagName) ||
          target.closest('[role="slider"]'))
      if (event.key === 'Escape') {
        event.preventDefault()
        onExit()
        return
      }
      if (editable) return
      if (event.key === 'ArrowRight') {
        event.preventDefault()
        if (selection.length > 0) cycle(1)
      }
      if (event.key === 'ArrowLeft') {
        event.preventDefault()
        if (selection.length > 0) cycle(-1)
      }
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [cycle, onExit, selection.length])

  const matchLabel =
    offsetDb === 0
      ? `Level match ${formatDb(matchDb)}`
      : `Level match ${formatDb(matchDb)} · offset ${formatDb(offsetDb)}`
  const activeName = active?.kind === 'user-file' && file ? file.name : active?.name

  return (
    <div className="nf-page">
      <div className="flex flex-wrap items-center gap-2">
        <Button variant="ghost" size="sm" onClick={onExit}>
          <ArrowLeft className="h-3.5 w-3.5" aria-hidden="true" />
          Check
        </Button>
        <div className="ml-auto flex items-center gap-2">
          {checkActive && (
            <span className="nf-badge tabular-nums" data-tone="live">
              <span className="nf-badge-dot" aria-hidden="true" />
              {matchLabel}
            </span>
          )}
          <Button variant="secondary" size="sm" onClick={onExit}>
            Exit
          </Button>
        </div>
      </div>

      <h1 className="mt-2 text-[28px] font-semibold leading-9 tracking-[-0.03em]">
        Translation Check
      </h1>
      <p className="mt-1 max-w-[72ch] text-[13px] leading-5 text-[var(--nf-color-text-secondary)]">
        Pick up to {MAX_TRANSLATION_DEVICES} playback systems. Cards state provenance: built-in
        models are original parametric approximations, not measured devices. Your files stay local.
      </p>
      <CheckLiveNote live={live} active={checkActive} />

      {message && (
        <p role="status" className="nf-note mt-3" data-tone="warning">
          <AlertTriangle aria-hidden="true" />
          {message}
        </p>
      )}

      <input
        ref={fileInput}
        type="file"
        accept=".txt,.cfg,text/plain"
        className="sr-only"
        tabIndex={-1}
        aria-label="Equalizer APO filter file"
        data-testid="translation-file"
        onChange={(event) => {
          void onFile(event.target.files?.[0])
          event.target.value = ''
        }}
      />

      {/* Stage controls only while the live chain plays them; CheckLiveNote says why. */}
      {live && (
        <>
          <div className="mt-4 grid grid-cols-2 gap-3 md:grid-cols-4">
            {TRANSLATION_DEVICES.map((device) => {
              const selected = selection.includes(device.id)
              const isFile = device.kind === 'user-file'
              return (
                <div
                  key={device.id}
                  data-selected={selected}
                  className="nf-well flex min-h-[112px] flex-col p-3.5"
                >
                  <button
                    type="button"
                    aria-pressed={selected}
                    onClick={() => select(device.id)}
                    className="flex flex-1 flex-col text-left"
                  >
                    <span className="flex items-center justify-between gap-1">
                      <span className="text-[13px] font-semibold">{device.name}</span>
                      {selected && (
                        <CircleCheck
                          className="h-4 w-4 shrink-0 text-[var(--nf-color-text-primary)]"
                          aria-hidden="true"
                        />
                      )}
                    </span>
                    <span className="nf-tag mt-1.5 self-start">
                      {device.provenance === 'built-in' ? 'Built-in model' : 'Your file'}
                    </span>
                    <span className="mt-2 text-[11.5px] leading-4 text-[var(--nf-color-text-secondary)]">
                      {isFile ? (file ? file.name : 'No file chosen') : device.summary}
                    </span>
                  </button>
                  {isFile && (
                    <Button
                      className="mt-2.5 self-start"
                      variant="secondary"
                      size="sm"
                      onClick={() => fileInput.current?.click()}
                    >
                      <FileUp className="h-3.5 w-3.5" aria-hidden="true" />
                      {file ? 'Choose another' : 'Choose file'}
                    </Button>
                  )}
                </div>
              )
            })}
          </div>

          <div className="mt-4 grid gap-4 lg:grid-cols-[minmax(0,1.2fr)_minmax(0,0.8fr)]">
            <section className="nf-card p-5" aria-labelledby="translation-now-title">
              <div className="flex flex-wrap items-baseline justify-between gap-2">
                <div>
                  <p className="nf-eyebrow">Now hearing</p>
                  <h2 id="translation-now-title" className="mt-1 text-[17px] font-semibold">
                    {activeName ?? 'Nothing selected'}
                  </h2>
                </div>
                <span className="nf-meta">
                  {selection.length} of {MAX_TRANSLATION_DEVICES} active
                </span>
              </div>
              <p className="mt-1.5 text-[12px] leading-[17px] text-[var(--nf-color-text-secondary)]">
                {active
                  ? 'Each device is level-matched on its average response from 100 Hz to 10 kHz, without boosting any frequency past +6 dB. Changes fade in and out, so switching does not click.'
                  : 'Pick at least one device to enable cycling.'}
              </p>
              <div className="mt-4 flex flex-wrap items-center gap-2">
                <Button
                  variant="secondary"
                  onClick={() => cycle(-1)}
                  disabled={selection.length === 0}
                >
                  <ChevronLeft className="h-3.5 w-3.5" aria-hidden="true" />
                  Prev
                </Button>
                <Button
                  onClick={() => cycle(1)}
                  disabled={selection.length === 0}
                  aria-describedby={selection.length === 0 ? 'translation-empty-reason' : undefined}
                >
                  Next
                  <ChevronRight className="h-3.5 w-3.5" aria-hidden="true" />
                </Button>
                <Button
                  variant="ghost"
                  onClick={() => {
                    setOffsetDb(0)
                    setMessage(null)
                  }}
                  disabled={selection.length === 0}
                >
                  Reset level
                </Button>
                {selection.length === 0 && (
                  <span
                    id="translation-empty-reason"
                    className="text-[12px] font-medium text-[var(--nf-color-feedback-warning)]"
                  >
                    Pick at least one device
                  </span>
                )}
              </div>
              <div className="mt-5 border-t border-[var(--nf-ink-line)] pt-4">
                <div className="flex items-baseline justify-between">
                  <label className="text-[13px] font-semibold" htmlFor="translation-offset">
                    Emulation level
                  </label>
                  <span className="text-[13px] font-semibold tabular-nums">
                    {formatDb(offsetDb).replace('-', '−')}
                  </span>
                </div>
                <Slider
                  id="translation-offset"
                  className="mt-2"
                  min={-6}
                  max={6}
                  step={0.1}
                  value={[offsetDb]}
                  onValueChange={([value]) => setOffsetDb(value)}
                  thumbLabel="Emulation level offset"
                />
                <p className="nf-meta mt-2 leading-4">
                  0 dB is the automatic match. Reset level returns here; the limiter still catches
                  any boost that is too loud.
                </p>
              </div>
            </section>

            <section className="nf-card p-5" aria-labelledby="translation-provenance-title">
              <p className="nf-eyebrow">Provenance</p>
              <h2 id="translation-provenance-title" className="mt-1 text-[17px] font-semibold">
                {active?.provenance === 'your-file' ? 'Your file' : 'Built-in model'}
              </h2>
              <p className="mt-1.5 text-[12px] leading-[17px] text-[var(--nf-color-text-secondary)]">
                {active?.detail ??
                  'Built-ins are original parametric approximations, not vendor curves. No third-party data is bundled.'}
              </p>
              <dl className="nf-well mt-4 px-3 py-1">
                {selection.map((id) => {
                  const device = TRANSLATION_DEVICES.find((candidate) => candidate.id === id)
                  if (!device) return null
                  return (
                    <div
                      key={id}
                      className="flex items-center justify-between gap-2 border-b border-[var(--nf-ink-line)] py-2 last:border-b-0"
                    >
                      <dt className="truncate text-[12.5px] font-medium">
                        {device.kind === 'user-file' && file ? file.name : device.name}
                      </dt>
                      <dd className="nf-tag">
                        {device.provenance === 'built-in' ? 'built-in' : 'your file'}
                      </dd>
                    </div>
                  )
                })}
              </dl>
              <p className="nf-meta mt-3 leading-4">
                Leaving this screen fades back to the plain path. Nothing here is saved to the
                profile.
              </p>
            </section>
          </div>
        </>
      )}
    </div>
  )
}
