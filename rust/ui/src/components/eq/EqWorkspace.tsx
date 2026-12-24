import { useEffect, useReducer, useRef, useState, type DragEvent, type KeyboardEvent } from 'react'
import { CircleAlert, RotateCcw } from 'lucide-react'
import { ApoPanel } from '@/components/ApoPanel'
import { BandStrip } from '@/components/eq/BandStrip'
import { ImportSheet, readSource } from '@/components/eq/ImportSheet'
import { LibraryRail } from '@/components/eq/LibraryRail'
import { MenuButton } from '@/components/eq/MenuButton'
import { UndoButtons } from '@/components/eq/UndoButtons'
import { GraphicEq } from '@/components/GraphicEq'
import { EqGraph, EqGraphHelp } from '@/components/EqGraph'
import { EqInspector } from '@/components/EqInspector'
import { PreampPanel } from '@/components/PreampPanel'
import { Button } from '@/components/ui/button'
import { useEqLibrary } from '@/hooks/useEqLibrary'
import { useOutputView } from '@/hooks/useOutputView'
import { defaultBand, defaultSettings, sameEq } from '@/lib/eq'
import { canAddBand, EQ_LIMITS, selectionReducer } from '@/lib/eqGraph'
import {
  applyImport,
  EXPORT_FORMATS,
  eqSummary,
  exportEq,
  nextUntitledName,
  unsavedDraft,
  type ImportChoice,
  type ImportSource,
} from '@/lib/eqLibrary'
import type { TargetPresetId } from '@/lib/target'
import { cn } from '@/lib/utils'
import type {
  EqExportFormat,
  EqLibraryDraft,
  EqLibraryEntry,
  GlobalEq,
  HeadphoneCorrection,
  ParametricBand,
  UiState,
} from '@/types'

export type EditorMode = 'parametric' | 'graphic' | 'text'
type Compare = 'A' | 'B'

const MODES: ReadonlyArray<{ id: EditorMode; label: string }> = [
  { id: 'parametric', label: 'Parametric' },
  { id: 'graphic', label: 'Graphic' },
  { id: 'text', label: 'Text' },
]

export interface EqWorkspaceProps {
  snapshot: UiState
  canUndo: boolean
  canRedo: boolean
  onUndo: () => void
  onRedo: () => void
  onReset: () => void
  onPreamp: (value: number) => void
  onGraphicBand: (index: number, gainDb: number) => void
  onBand: (index: number, patch: Partial<ParametricBand>) => void
  onPreviewBand: (index: number, patch: Partial<ParametricBand>) => void
  onCommitBands: () => void
  onAddBand: (band?: ParametricBand) => void
  onRemoveBand: (index: number) => void
  onApplyApo: (text: string) => Promise<void>
  onExportApo: () => Promise<string>
  /** Loads a library entry, or a new EQ for a null entry, into the editor and the engine. */
  onLoadEntry: (eq: GlobalEq, entryId: string | null, message: string) => Promise<void>
  /** Records the library entry the EQ belongs to; the sound does not change. */
  onEntry: (entryId: string | null) => Promise<void>
  /** Plays `eq` (or the editor's EQ for null) without changing the editor. */
  onAudition: (eq: GlobalEq | null) => Promise<void>
  onSaveHeadphoneProfile: (correction: HeadphoneCorrection) => Promise<unknown>
  targetPreset: TargetPresetId
  /** Picking a target in the rail opens the Target view with that preset. Absent, the rail has none. */
  onTarget?: (id: TargetPresetId) => void
}

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

function isEditable(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false
  return target.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(target.tagName)
}

/** Library rail plus the EQ editor for the EQ tab's User EQ view. */
export function EqWorkspace({
  snapshot,
  canUndo,
  canRedo,
  onUndo,
  onRedo,
  onReset,
  onPreamp,
  onGraphicBand,
  onBand,
  onPreviewBand,
  onCommitBands,
  onAddBand,
  onRemoveBand,
  onApplyApo,
  onExportApo,
  onLoadEntry,
  onEntry,
  onAudition,
  onSaveHeadphoneProfile,
  targetPreset,
  onTarget,
}: EqWorkspaceProps) {
  const { settings, entryId } = snapshot
  const { live, playing } = useOutputView()
  const library = useEqLibrary()
  const [mode, setMode] = useState<EditorMode>('parametric')
  const [compare, setCompare] = useState<Compare>('B')
  const [notice, setNotice] = useState('')
  const [confirmReset, setConfirmReset] = useState(false)
  const [importOpen, setImportOpen] = useState<{ source: ImportSource | null } | null>(null)
  const [dropping, setDropping] = useState(false)
  const [selection, dispatchSelection] = useReducer(selectionReducer, { selected: null })
  const graphRef = useRef<HTMLDivElement>(null)

  const selected: EqLibraryEntry | null =
    library.entries.find((entry) => entry.id === entryId) ?? null
  const bands = settings.parametric.bands
  const activeBand =
    selection.selected !== null && selection.selected < bands.length
      ? selection.selected
      : bands.length > 0
        ? 0
        : null
  const dirty = selected === null || !sameEq(selected.eq, settings)
  /** Why A and B cannot be compared by ear now, or null when they can. */
  const compareBlocked = !live
    ? `A and B can be compared on the output that plays${playing ? `, ${playing.name}` : ''}.`
    : selected === null
      ? 'Save or pick an EQ to compare'
      : null

  // Leaving the page ends compare mode on B: the engine plays the editor again.
  const auditionRef = useRef(onAudition)
  const compareRef = useRef(compare)
  useEffect(() => {
    auditionRef.current = onAudition
    compareRef.current = compare
  })
  useEffect(
    () => () => {
      if (compareRef.current === 'A') void auditionRef.current(null)
    },
    [],
  )

  // Pasting EQ text anywhere on the page (outside a field) opens the import sheet.
  const importOpenNow = importOpen !== null
  useEffect(() => {
    if (importOpenNow) return
    const onPaste = (event: ClipboardEvent) => {
      if (isEditable(event.target)) return
      const text = event.clipboardData?.getData('text/plain') ?? ''
      if (!text.trim()) return
      event.preventDefault()
      setImportOpen({
        source: { text, name: null, size: new TextEncoder().encode(text).length, origin: 'pasted' },
      })
    }
    window.addEventListener('paste', onPaste)
    return () => window.removeEventListener('paste', onPaste)
  }, [importOpenNow])

  /** Any edit while playing A returns the engine to B first. */
  const endCompare = () => {
    if (compare !== 'A') return
    setCompare('B')
    void onAudition(null).catch(() => undefined)
  }
  const edit =
    <Args extends unknown[], Result>(fn: (...args: Args) => Result) =>
    (...args: Args) => {
      endCompare()
      return fn(...args)
    }

  const chooseCompare = async (next: Compare) => {
    if (next === 'A' && compareBlocked !== null) return
    setCompare(next)
    try {
      await onAudition(next === 'A' && selected ? selected.eq : null)
    } catch (error) {
      setCompare('B')
      setNotice(`Could not play that version: ${messageOf(error)}`)
    }
  }

  /**
   * Saves unsaved edits as a My EQ entry before the editor is replaced.
   * Throws if that fails, so the caller can stop and nothing is lost.
   */
  const keepUnsaved = async () => {
    const draft = unsavedDraft(selected, settings, library.entries)
    if (!draft) return
    const kept = await library.save(draft)
    setNotice(`Kept your unsaved EQ as ${kept.name}.`)
  }

  /** Runs `replace` after keeping unsaved edits; reports and stops if they could not be kept. */
  const replaceEditor = async (replace: () => Promise<void>) => {
    setNotice('')
    try {
      await keepUnsaved()
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error)
      setNotice(`Your unsaved EQ could not be saved, so nothing was replaced: ${message}`)
      return
    }
    await replace()
  }

  const loadEntry = (entry: EqLibraryEntry) =>
    replaceEditor(async () => {
      endCompare()
      try {
        await onLoadEntry(entry.eq, entry.id, `Loaded ${entry.name}.`)
      } catch (error) {
        setNotice(`Could not load ${entry.name}: ${messageOf(error)}`)
      }
    })

  const newEq = () =>
    replaceEditor(async () => {
      endCompare()
      try {
        await onLoadEntry(defaultSettings(), null, 'New EQ loaded.')
      } catch (error) {
        setNotice(`Could not start a new EQ: ${messageOf(error)}`)
      }
    })

  const saveCurrent = async () => {
    const draft: EqLibraryDraft =
      selected?.kind === 'my'
        ? { id: selected.id, name: selected.name, kind: 'my', eq: settings }
        : { name: nextUntitledName(library.entries), kind: 'my', eq: settings }
    setNotice('')
    try {
      const saved = await library.save(draft)
      await onEntry(saved.id)
      endCompare()
    } catch (error) {
      setNotice(error instanceof Error ? error.message : String(error))
    }
  }

  const runExport = async (eq: GlobalEq, format: EqExportFormat, name: string) => {
    setNotice('')
    try {
      await exportEq(eq, format, name)
    } catch (error) {
      setNotice(error instanceof Error ? error.message : String(error))
    }
  }

  const onImport = async (choice: ImportChoice) => {
    // An EQ import replaces the editor; a failure here keeps the sheet open with the error.
    if (choice.target === 'eq') await keepUnsaved()
    await applyImport(choice, {
      saveEntry: library.save,
      loadEq: onLoadEntry,
      saveCorrection: onSaveHeadphoneProfile,
    })
    setImportOpen(null)
    endCompare()
  }

  const addBand = (band = defaultBand()) => {
    if (!canAddBand(bands.length)) return
    edit(onAddBand)(band)
    dispatchSelection({ type: 'added', index: bands.length })
  }

  const removeBand = (index: number) => {
    edit(onRemoveBand)(index)
    dispatchSelection({ type: 'removed', index, remaining: bands.length - 1 })
    // Keep keyboard users on the graph: focus the neighbouring node.
    requestAnimationFrame(() => {
      const nodes = graphRef.current?.querySelectorAll<HTMLElement>('[data-band-index]')
      if (!nodes || nodes.length === 0) return
      nodes[Math.min(index, nodes.length - 1)]?.focus()
    })
  }

  const onDragOver = (event: DragEvent<HTMLDivElement>) => {
    if (!event.dataTransfer.types.includes('Files')) return
    event.preventDefault()
    setDropping(true)
  }
  const onDrop = (event: DragEvent<HTMLDivElement>) => {
    event.preventDefault()
    setDropping(false)
    const file = event.dataTransfer.files[0]
    if (!file) return
    void readSource(file, 'dropped').then((source) => setImportOpen({ source }))
  }
  const onDragLeave = (event: DragEvent<HTMLDivElement>) => {
    if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setDropping(false)
  }

  const modeKeys = (event: KeyboardEvent<HTMLButtonElement>, index: number) => {
    const next =
      event.key === 'ArrowRight' ? index + 1 : event.key === 'ArrowLeft' ? index - 1 : null
    if (next === null) return
    event.preventDefault()
    const target = MODES[(next + MODES.length) % MODES.length]
    setMode(target.id)
    document.getElementById(`eq-mode-${target.id}`)?.focus()
  }

  return (
    <div
      className={cn(
        'mt-5 grid gap-4 rounded-card md:grid-cols-[240px_minmax(0,1fr)] lg:grid-cols-[272px_minmax(0,1fr)]',
        dropping && 'ring-2 ring-[var(--accent)]',
      )}
      onDragOver={onDragOver}
      onDragLeave={onDragLeave}
      onDrop={onDrop}
      data-testid="eq-workspace"
    >
      <LibraryRail
        entries={library.entries}
        error={library.error}
        selectedId={entryId}
        targetPreset={targetPreset}
        onTarget={onTarget}
        onSelect={(entry) => void loadEntry(entry)}
        onImport={() => setImportOpen({ source: null })}
        onNewEq={() => void newEq()}
        onRename={async (entry, name) => {
          await library.rename(entry, name)
        }}
        onDelete={async (entry) => {
          await library.remove(entry)
          if (entry.id !== entryId) return
          endCompare()
          await onEntry(null)
        }}
        onExport={(entry, format) => void runExport(entry.eq, format, entry.name)}
      />

      <section
        aria-label="EQ editor"
        className="nf-card flex min-w-0 flex-col p-5"
        data-testid="eq-editor"
      >
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div className="min-w-0">
            <p className="nf-eyebrow">EQ</p>
            <h2 className="mt-0.5 truncate text-[20px] font-semibold leading-7 tracking-[-0.02em]">
              {selected?.name ?? 'Untitled EQ'}
            </h2>
            <p className="text-[12.5px] text-[var(--nf-color-text-secondary)]">
              {eqSummary(settings)} ·{' '}
              {selected === null ? 'not saved' : dirty ? 'unsaved edits' : 'saved'}
            </p>
          </div>
          <div className="flex flex-wrap items-center gap-3">
            <UndoButtons
              canUndo={canUndo}
              canRedo={canRedo}
              onUndo={edit(onUndo)}
              onRedo={edit(onRedo)}
            />
            <div className="nf-segmented nf-segmented-md" role="group" aria-label="Editor mode">
              {MODES.map((item, index) => (
                <button
                  key={item.id}
                  id={`eq-mode-${item.id}`}
                  type="button"
                  className="nf-segment"
                  aria-pressed={mode === item.id}
                  tabIndex={mode === item.id ? 0 : -1}
                  onKeyDown={(event) => modeKeys(event, index)}
                  onClick={() => setMode(item.id)}
                >
                  {item.label}
                </button>
              ))}
            </div>
            <MenuButton
              label="Export EQ"
              items={EXPORT_FORMATS.map((format) => ({
                label: format.label,
                onSelect: () => void runExport(settings, format.id, selected?.name ?? 'EQ'),
              }))}
            >
              Export
            </MenuButton>
          </div>
        </div>

        {notice && (
          <p role="alert" className="nf-note mt-3" data-tone="danger">
            <CircleAlert aria-hidden="true" />
            {notice}
          </p>
        )}

        {mode === 'parametric' && (
          <div className="mt-4 flex min-w-0 flex-col">
            <div ref={graphRef}>
              <EqGraph
                settings={settings}
                response={snapshot.response}
                responseRight={snapshot.responseRight}
                selected={activeBand}
                onSelect={(index) => dispatchSelection({ type: 'select', index })}
                onPreview={edit(onPreviewBand)}
                onCommit={onCommitBands}
                onAdd={addBand}
                onRemove={removeBand}
                height={300}
              />
            </div>
            <div className="mt-1.5 flex flex-wrap items-start justify-between gap-x-6 gap-y-1">
              <div className="min-w-0 max-w-[78ch] flex-1">
                <EqGraphHelp />
              </div>
              <span className="nf-meta whitespace-nowrap">
                {snapshot.stageCount} {snapshot.stageCount === 1 ? 'stage' : 'stages'} · curve at{' '}
                {(snapshot.sampleRate / 1000).toFixed(0)} kHz
              </span>
            </div>
            <div className="mt-4">
              <BandStrip
                bands={bands}
                selected={activeBand}
                canAdd={canAddBand(bands.length)}
                onSelect={(index) => dispatchSelection({ type: 'select', index })}
                onAdd={() => addBand()}
              />
            </div>
            <div className="mt-3">
              <EqInspector
                band={activeBand === null ? null : bands[activeBand]}
                index={activeBand ?? 0}
                count={bands.length}
                maxBands={EQ_LIMITS.maxBands}
                onChange={edit(onBand)}
                onRemove={removeBand}
              />
            </div>
          </div>
        )}

        {mode === 'graphic' && (
          <div className="mt-4">
            <GraphicEq settings={settings.graphic} enabled onChange={edit(onGraphicBand)} />
          </div>
        )}

        {mode === 'text' && (
          <div className="mt-4">
            <ApoPanel onApply={edit(onApplyApo)} onExport={onExportApo} />
          </div>
        )}

        <div className="mt-5 border-t border-[var(--nf-ink-line)] pt-4">
          <PreampPanel
            preampDb={settings.preampDb}
            suggestedDb={snapshot.suggestedPreampDb}
            onChange={edit(onPreamp)}
            onAuto={() => edit(onPreamp)(snapshot.suggestedPreampDb)}
          />
        </div>

        {confirmReset && (
          <div
            role="group"
            aria-label="Confirm reset"
            data-tone="danger"
            className="nf-notice mt-4 flex flex-wrap items-center gap-2 px-3 py-2"
          >
            <span className="mr-auto text-[12px]">
              Reset to flat? The bands and preamp in the editor are replaced.
            </span>
            <Button
              size="sm"
              variant="destructive"
              onClick={() => {
                setConfirmReset(false)
                edit(onReset)()
              }}
            >
              Reset to flat
            </Button>
            <Button size="sm" variant="ghost" onClick={() => setConfirmReset(false)}>
              Cancel
            </Button>
          </div>
        )}

        {!live && (
          <p id="eq-compare-blocked" className="nf-meta mt-4">
            {compareBlocked}
          </p>
        )}

        <div className="mt-auto flex flex-wrap items-center justify-between gap-3 pt-5">
          <div className="flex flex-wrap items-center gap-2">
            <div
              className="nf-segmented nf-segmented-md"
              role="group"
              aria-label="Compare version"
              aria-describedby={live ? undefined : 'eq-compare-blocked'}
            >
              <button
                type="button"
                className="nf-segment"
                aria-pressed={compare === 'A'}
                disabled={compareBlocked !== null}
                title={compareBlocked ?? undefined}
                onClick={() => void chooseCompare('A')}
              >
                A · saved
              </button>
              <button
                type="button"
                className="nf-segment"
                aria-pressed={compare === 'B'}
                disabled={!live}
                title={live ? undefined : (compareBlocked ?? undefined)}
                onClick={() => void chooseCompare('B')}
              >
                B · edits
              </button>
            </div>
            <Button variant="secondary" onClick={() => setConfirmReset(true)}>
              <RotateCcw className="h-3.5 w-3.5" aria-hidden="true" />
              Reset
            </Button>
          </div>
          <Button className="min-w-[96px]" onClick={() => void saveCurrent()} disabled={!dirty}>
            Save
          </Button>
        </div>
      </section>

      {importOpen && (
        <ImportSheet
          initial={importOpen.source}
          onClose={() => setImportOpen(null)}
          onImport={onImport}
        />
      )}
    </div>
  )
}
