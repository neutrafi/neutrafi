import { useId, useMemo, useState, type FormEvent } from 'react'
import { Check, Pencil, Plus } from 'lucide-react'
import { LegendItem, ResponseCurve } from '@/components/ResponseCurve'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import { Slider } from '@/components/ui/slider'
import { Switch } from '@/components/ui/switch'
import type { RoomCurveInfo } from '@/lib/roomApi'
import {
  FINE_TUNE_RANGE_DB,
  FINE_TUNE_STEP_DB,
  MAX_SAVED_TARGETS,
  addOnActive,
  buildRoomTarget,
  isPersonalised,
  isRoomPreset,
  predictTowardTarget,
  roomAddOns,
  roomCardGroups,
  roomPresetName,
  sameRoomTarget,
  withAddOn,
  withFineTune,
  withRoomPreset,
  comparePreset,
  NO_COMPARE,
  type SavedRoomTarget,
} from '@/lib/roomTargets'
import type { ResponsePoint, RoomTarget } from '@/types'
import { useRoomTargetCurve } from './useRoomTargetCatalog'

export interface TargetLibraryProps {
  catalog: RoomCurveInfo[] | null
  catalogError?: string | null
  target: RoomTarget
  onTarget: (target: RoomTarget) => void
  measured?: ResponsePoint[]
  /** The designer's prediction; absent, the graph estimates it from `measured`. */
  predicted?: ResponsePoint[]
  savedTargets?: SavedRoomTarget[]
  /** Save the current target by name; absent hides "Save as…". Rejects with a message to show. */
  onSaveAs?: (name: string) => Promise<void>
  /** Delete a saved target; absent hides "Delete…". Rejects with a message to show. */
  onDeleteSaved?: (name: string) => Promise<void>
  /** Open the Custom target editor; absent disables the button. */
  onCustom?: () => void
  /** "Compare with", when the caller keeps it (the survey carries it to Listen). */
  compareChoice?: string
  onCompareChoice?: (choice: string) => void
}

function formatDb(value: number): string {
  const sign = value > 0 ? '+' : value < 0 ? '−' : ''
  return `${sign}${Math.abs(value).toFixed(1)} dB`
}

/** Target cards, a graph with up to two comparisons, fine-tune, add-ons and saved targets. */
export function TargetLibrary({
  catalog,
  catalogError,
  target,
  onTarget,
  measured = [],
  predicted,
  savedTargets = [],
  onSaveAs,
  onDeleteSaved,
  onCustom,
  compareChoice: keptChoice,
  onCompareChoice,
}: TargetLibraryProps) {
  const [pro, setPro] = useState(false)
  const [localChoice, setLocalChoice] = useState<string | null>(null)
  const compareChoice = onCompareChoice ? keptChoice : localChoice
  const setCompareChoice = onCompareChoice ?? setLocalChoice
  const ids = useId()

  const groups = useMemo(() => roomCardGroups(catalog ?? [], pro), [catalog, pro])
  const addOns = useMemo(() => roomAddOns(catalog ?? []), [catalog])
  const presetCards = groups.flatMap((group) => group.cards).filter((card) => isRoomPreset(card.id))
  const compareOptions = presetCards.filter((card) => card.id !== target.preset)
  // Until the person picks, compare with the first other card (the board's Natural slope).
  const compare = comparePreset(presetCards, target, compareChoice)

  const targetCurve = useRoomTargetCurve(target)
  const compareCurve = useRoomTargetCurve(compare ? buildRoomTarget(compare) : null)
  const predictedCurve = useMemo(
    () => predicted ?? predictTowardTarget(measured, targetCurve),
    [predicted, measured, targetCurve],
  )

  const cardName =
    catalog?.find((card) => card.id === target.preset)?.name ?? roomPresetName(target.preset)
  const title = target.custom ? 'Custom' : isPersonalised(target) ? 'Your target' : cardName
  const compareName = compare
    ? (catalog?.find((card) => card.id === compare)?.name ?? roomPresetName(compare))
    : null

  return (
    <div className="grid gap-4 lg:grid-cols-[minmax(0,1fr)_minmax(0,1.35fr)]">
      <section className="nf-card flex min-w-0 flex-col p-5" aria-labelledby={`${ids}-targets`}>
        <div className="flex items-center justify-between gap-3">
          <h2 id={`${ids}-targets`} className="text-[14px] font-semibold leading-5">
            Targets
          </h2>
          <label className="flex items-center gap-2 text-[12px] font-medium">
            Pro curves
            <Switch checked={pro} onCheckedChange={setPro} aria-label="Pro curves" />
          </label>
        </div>
        {pro && (
          <p className="mt-1 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
            Pro curves add studio, cinema and QA overlay curves. Measuring works the same.
          </p>
        )}

        <div className="mt-3 max-h-[420px] min-h-0 flex-1 space-y-3 overflow-y-auto pr-1">
          {catalogError && (
            <p role="alert" className="text-[12px] text-[var(--nf-color-feedback-danger)]">
              Could not load targets: {catalogError}
            </p>
          )}
          {!catalog && !catalogError && <p className="nf-meta">Loading targets…</p>}
          {groups.map((group) => (
            <div key={group.group} role="group" aria-label={group.label} className="space-y-2">
              <h3 className="text-[11px] font-medium text-[var(--nf-color-text-secondary)]">
                {group.label}
              </h3>
              {group.cards.map((card) => {
                const body = (
                  <>
                    <span className="flex w-full items-center justify-between gap-2">
                      <span className="flex items-center gap-2 text-[13px] font-semibold">
                        {card.name}
                        {card.default && <span className="nf-tag">Default</span>}
                        {card.pro && <span className="nf-tag">Pro</span>}
                      </span>
                      {card.id === target.preset && !target.custom && (
                        <Check className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
                      )}
                    </span>
                    <span className="text-[11px] leading-4 text-[var(--nf-color-text-secondary)]">
                      {card.description}
                    </span>
                  </>
                )
                // QA overlays are tolerance windows, not targets to design toward.
                if (!isRoomPreset(card.id)) {
                  return (
                    <div
                      key={card.id}
                      className="nf-tile flex flex-col items-start gap-1 p-3 text-left"
                    >
                      {body}
                    </div>
                  )
                }
                const preset = card.id
                return (
                  <button
                    key={card.id}
                    type="button"
                    aria-pressed={card.id === target.preset && !target.custom}
                    onClick={() => onTarget(withRoomPreset(target, preset))}
                    className="nf-tile flex w-full flex-col items-start gap-1 p-3 text-left"
                  >
                    {body}
                  </button>
                )
              })}
            </div>
          ))}
        </div>

        <div className="mt-3 border-t border-[var(--nf-color-border-subtle)] pt-3">
          <Button variant="secondary" size="sm" onClick={onCustom} disabled={!onCustom}>
            <Pencil className="h-3.5 w-3.5" aria-hidden="true" />
            Custom target
          </Button>
          <p className="mt-2 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
            Harman, Brüel &amp; Kjær and Dolby are trademarks of their owners; Neutrafi is not
            affiliated.
          </p>
        </div>
      </section>

      <div className="flex min-w-0 flex-col gap-4">
        <section className="nf-card p-5" aria-labelledby={`${ids}-graph`}>
          <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
            <h2
              id={`${ids}-graph`}
              data-testid="target-graph-title"
              className="text-[14px] font-semibold leading-5"
            >
              {title}
            </h2>
            <label className="flex items-center gap-2 text-[12px] text-[var(--nf-color-text-secondary)]">
              Compare with
              <Select
                value={compare ?? NO_COMPARE}
                onValueChange={(value) => setCompareChoice(value)}
              >
                <SelectTrigger className="w-[180px]" aria-label="Compare with">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value={NO_COMPARE}>None</SelectItem>
                  {compareOptions.map((card) => (
                    <SelectItem key={card.id} value={card.id}>
                      {card.name}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </label>
          </div>
          <ResponseCurve
            response={predictedCurve}
            target={targetCurve}
            compare={compareCurve}
            measured={measured}
            height={234}
            ariaLabel={`Predicted result, ${title}${compareName ? `, ${compareName}` : ''} and measured`}
          />
          <div className="mt-2 flex flex-wrap gap-x-4 gap-y-1" data-testid="target-legend">
            <LegendItem colour="var(--nf-color-chart-series-corrected)" label="Predicted" />
            <LegendItem colour="var(--nf-color-chart-series-target)" label={title} dashed />
            {compareName && (
              <LegendItem colour="var(--nf-color-chart-series-right)" label={compareName} dotted />
            )}
            {measured.length > 0 && (
              <LegendItem colour="var(--nf-color-chart-series-measured)" label="Measured" />
            )}
          </div>
        </section>

        <section className="nf-card p-5" aria-label="Fine-tune">
          <div className="grid gap-5 md:grid-cols-2">
            {(['bassDb', 'trebleDb'] as const).map((key) => {
              const label = key === 'bassDb' ? 'Bass' : 'Treble'
              return (
                <div key={key}>
                  <div className="flex items-baseline justify-between gap-2">
                    <label className="text-[12px] font-semibold" htmlFor={`${ids}-${key}`}>
                      {label}
                    </label>
                    <span className="font-mono text-[11px] tabular-nums">
                      {formatDb(target.fineTune[key])}
                    </span>
                  </div>
                  <Slider
                    id={`${ids}-${key}`}
                    className="mt-2"
                    min={FINE_TUNE_RANGE_DB.min}
                    max={FINE_TUNE_RANGE_DB.max}
                    step={FINE_TUNE_STEP_DB}
                    value={[target.fineTune[key]]}
                    onValueChange={([value]) => onTarget(withFineTune(target, { [key]: value }))}
                    thumbLabel={label}
                  />
                </div>
              )
            })}

            {addOns.length > 0 && (
              <div>
                <p className="text-[12px] font-semibold">Add-ons</p>
                <div className="mt-2 flex flex-wrap gap-2" role="group" aria-label="Add-ons">
                  {addOns.map((addOn) => {
                    const on = addOnActive(target, addOn.id)
                    return (
                      <button
                        key={addOn.id}
                        type="button"
                        aria-pressed={on}
                        title={addOn.description}
                        onClick={() => onTarget(withAddOn(target, addOn.id, !on))}
                        className="nf-tile flex items-center gap-1.5 rounded-full px-3 py-1.5 text-[12px] font-medium"
                      >
                        {on ? (
                          <Check className="h-3.5 w-3.5" aria-hidden="true" />
                        ) : (
                          <Plus className="h-3.5 w-3.5" aria-hidden="true" />
                        )}
                        {addOn.name}
                      </button>
                    )
                  })}
                </div>
              </div>
            )}

            {(savedTargets.length > 0 || onSaveAs) && (
              <SavedTargets
                saved={savedTargets}
                target={target}
                onTarget={onTarget}
                onSaveAs={onSaveAs}
                onDelete={onDeleteSaved}
              />
            )}
          </div>
          <p className="mt-4 text-[11px] leading-4 text-[var(--nf-color-text-tertiary)]">
            Fine-tune makes “Your target”. The card stays as it is.
          </p>
        </section>
      </div>
    </div>
  )
}

function SavedTargets({
  saved,
  target,
  onTarget,
  onSaveAs,
  onDelete,
}: {
  saved: SavedRoomTarget[]
  target: RoomTarget
  onTarget: (target: RoomTarget) => void
  onSaveAs?: (name: string) => Promise<void>
  onDelete?: (name: string) => Promise<void>
}) {
  const [naming, setNaming] = useState(false)
  const [name, setName] = useState('')
  const [error, setError] = useState<string | null>(null)
  const [saving, setSaving] = useState(false)
  /** The saved target the question is about. */
  const [deleting, setDeleting] = useState<string | null>(null)
  const full = saved.length >= MAX_SAVED_TARGETS
  const chosen = saved.find((entry) => sameRoomTarget(entry.target, target))

  const remove = async (entry: string) => {
    setError(null)
    try {
      await onDelete?.(entry)
      setDeleting(null)
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason))
    }
  }

  const submit = async (event: FormEvent) => {
    event.preventDefault()
    if (!onSaveAs) return
    setSaving(true)
    setError(null)
    try {
      await onSaveAs(name)
      setNaming(false)
      setName('')
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason))
    } finally {
      setSaving(false)
    }
  }

  return (
    <div>
      <p className="text-[12px] font-semibold">Saved targets</p>
      <div
        className="mt-2 flex flex-wrap items-center gap-2"
        role="group"
        aria-label="Saved targets"
      >
        {saved.map((entry) => (
          <button
            key={entry.name}
            type="button"
            aria-pressed={sameRoomTarget(entry.target, target)}
            onClick={() => onTarget(entry.target)}
            className="nf-tile rounded-full px-3 py-1.5 text-[12px]"
          >
            {entry.name}
          </button>
        ))}
        {onSaveAs && !naming && (
          <Button
            variant="ghost"
            size="sm"
            onClick={() => setNaming(true)}
            disabled={full}
            title={full ? `At most ${MAX_SAVED_TARGETS} saved targets` : undefined}
          >
            Save as…
          </Button>
        )}
        {onDelete && chosen && !naming && !deleting && (
          <Button variant="ghost" size="sm" onClick={() => setDeleting(chosen.name)}>
            Delete…
          </Button>
        )}
      </div>
      {deleting && (
        <div className="nf-note mt-2 flex-col gap-2" data-tone="danger">
          <p className="text-[12px] text-[var(--nf-color-text-primary)]">
            Delete “{deleting}” from this room?
          </p>
          <div className="flex gap-1.5">
            <Button size="xs" variant="destructive" onClick={() => void remove(deleting)}>
              Delete
            </Button>
            <Button size="xs" variant="secondary" onClick={() => setDeleting(null)}>
              Cancel
            </Button>
          </div>
        </div>
      )}
      {naming && (
        <form className="mt-2 flex items-center gap-2" onSubmit={(event) => void submit(event)}>
          <Input
            aria-label="Target name"
            value={name}
            maxLength={64}
            autoFocus
            onChange={(event) => setName(event.target.value)}
            className="h-7 text-[12px]"
          />
          <Button
            type="submit"
            size="sm"
            disabled={saving || name.trim().length === 0}
            title={name.trim() ? undefined : 'Enter a name first.'}
          >
            {saving ? 'Saving…' : 'Save target'}
          </Button>
          <Button type="button" variant="ghost" size="sm" onClick={() => setNaming(false)}>
            Cancel
          </Button>
        </form>
      )}
      {error && (
        <p role="alert" className="mt-1 text-[11px] text-[var(--nf-color-feedback-danger)]">
          {error}
        </p>
      )}
    </div>
  )
}
