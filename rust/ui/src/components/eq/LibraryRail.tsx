import { useState, type ReactNode } from 'react'
import { Check, MoreHorizontal, Plus, Search, Upload } from 'lucide-react'
import { MenuButton } from '@/components/eq/MenuButton'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import {
  entryMeta,
  EXPORT_FORMATS,
  filterEntries,
  FORMAT_BADGE,
  matchesQuery,
} from '@/lib/eqLibrary'
import { TARGET_PRESETS, type TargetPresetId } from '@/lib/target'
import { cn } from '@/lib/utils'
import type { EqExportFormat, EqLibraryEntry } from '@/types'

interface LibraryRailProps {
  entries: EqLibraryEntry[]
  error: string | null
  selectedId: string | null
  targetPreset: TargetPresetId
  onTarget: (id: TargetPresetId) => void
  onSelect: (entry: EqLibraryEntry) => void
  onImport: () => void
  onNewEq: () => void
  onRename: (entry: EqLibraryEntry, name: string) => Promise<void>
  onDelete: (entry: EqLibraryEntry) => Promise<void>
  onExport: (entry: EqLibraryEntry, format: EqExportFormat) => void
}

const rowClass =
  'flex min-h-[30px] min-w-0 flex-1 items-center gap-2 rounded-control px-2 text-left text-[12px] transition-colors hover:bg-[var(--nf-color-action-ghost-bg-hover)]'

/** Targets, saved and imported EQs. Selecting an entry loads it into the editor. */
export function LibraryRail({
  entries,
  error,
  selectedId,
  targetPreset,
  onTarget,
  onSelect,
  onImport,
  onNewEq,
  onRename,
  onDelete,
  onExport,
}: LibraryRailProps) {
  const [query, setQuery] = useState('')
  const searching = query.trim() !== ''
  const targets = TARGET_PRESETS.filter((preset) => matchesQuery(preset.name, query))
  const mine = filterEntries(entries, 'my', query)
  const imported = filterEntries(entries, 'imported', query)

  return (
    <nav
      aria-label="EQ library"
      className="flex flex-col gap-3 rounded-card border border-[var(--nf-color-border-default)] bg-card p-3"
      data-testid="eq-library"
    >
      <h2 className="px-1 text-[15px] font-semibold">Library</h2>
      <label className="relative block">
        <span className="sr-only">Search EQs</span>
        <Search
          className="pointer-events-none absolute left-2 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-[var(--nf-color-text-tertiary)]"
          aria-hidden="true"
        />
        <Input
          type="search"
          value={query}
          placeholder="Search EQs"
          onChange={(event) => setQuery(event.target.value)}
          className="h-8 pl-7 text-[12px]"
        />
      </label>

      <div className="flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto">
        <Section title="Targets" empty={targets.length === 0 ? 'No match' : null}>
          {targets.map((preset) => {
            const active = preset.id === targetPreset
            return (
              <li key={preset.id} className="flex">
                <button
                  type="button"
                  aria-current={active ? 'true' : undefined}
                  onClick={() => onTarget(preset.id)}
                  className={cn(rowClass, active && 'bg-[var(--accent-subtle)]')}
                >
                  <span className="min-w-0 flex-1 truncate">{preset.name}</span>
                  {active && (
                    <Check
                      className="h-3.5 w-3.5 text-[var(--accent)]"
                      aria-label="Active target"
                    />
                  )}
                </button>
              </li>
            )
          })}
        </Section>

        <Section
          title="My EQ"
          empty={mine.length === 0 ? (searching ? 'No match' : 'Saved EQs appear here.') : null}
        >
          {mine.map((entry) => (
            <EntryRow
              key={entry.id}
              entry={entry}
              selected={entry.id === selectedId}
              onSelect={onSelect}
              onRename={onRename}
              onDelete={onDelete}
              onExport={onExport}
            />
          ))}
        </Section>

        <Section
          title="Imported"
          empty={
            imported.length === 0 ? (searching ? 'No match' : 'Imported files appear here.') : null
          }
        >
          {imported.map((entry) => (
            <EntryRow
              key={entry.id}
              entry={entry}
              selected={entry.id === selectedId}
              onSelect={onSelect}
              onRename={onRename}
              onDelete={onDelete}
              onExport={onExport}
            />
          ))}
        </Section>
        {error && (
          <p role="alert" className="px-1 text-[11px] text-[var(--nf-color-feedback-danger)]">
            {error}
          </p>
        )}
      </div>

      <div className="grid grid-cols-2 gap-2">
        <Button variant="outline" size="sm" onClick={onImport}>
          <Upload className="h-3.5 w-3.5" aria-hidden="true" />
          Import…
        </Button>
        <Button size="sm" onClick={onNewEq}>
          <Plus className="h-3.5 w-3.5" aria-hidden="true" />
          New EQ
        </Button>
      </div>
    </nav>
  )
}

function Section({
  title,
  empty,
  children,
}: {
  title: string
  empty: string | null
  children: ReactNode
}) {
  return (
    <section aria-label={title}>
      <h3 className="nf-eyebrow px-1">{title}</h3>
      {empty ? (
        <p className="px-2 py-1 text-[11px] text-[var(--nf-color-text-tertiary)]">{empty}</p>
      ) : (
        <ul className="mt-1 flex flex-col gap-0.5">{children}</ul>
      )}
    </section>
  )
}

function EntryRow({
  entry,
  selected,
  onSelect,
  onRename,
  onDelete,
  onExport,
}: {
  entry: EqLibraryEntry
  selected: boolean
  onSelect: (entry: EqLibraryEntry) => void
  onRename: (entry: EqLibraryEntry, name: string) => Promise<void>
  onDelete: (entry: EqLibraryEntry) => Promise<void>
  onExport: (entry: EqLibraryEntry, format: EqExportFormat) => void
}) {
  const [mode, setMode] = useState<'view' | 'rename' | 'delete'>('view')
  const [name, setName] = useState(entry.name)
  const [error, setError] = useState('')

  const run = async (action: () => Promise<void>) => {
    setError('')
    try {
      await action()
      setMode('view')
    } catch (caught) {
      setError(caught instanceof Error ? caught.message : String(caught))
    }
  }

  if (mode === 'rename') {
    return (
      <li className="flex flex-col gap-1 px-1 py-0.5">
        <form
          className="flex gap-1"
          onSubmit={(event) => {
            event.preventDefault()
            void run(() => onRename(entry, name))
          }}
        >
          <Input
            autoFocus
            aria-label={`New name for ${entry.name}`}
            value={name}
            onChange={(event) => setName(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === 'Escape') setMode('view')
            }}
            className="h-7 text-[12px]"
          />
          <Button type="submit" size="xs" disabled={!name.trim()}>
            Rename
          </Button>
        </form>
        {error && <p className="text-[11px] text-[var(--nf-color-feedback-danger)]">{error}</p>}
      </li>
    )
  }

  if (mode === 'delete') {
    return (
      <li className="flex flex-col gap-1 rounded-control bg-[var(--nf-color-feedback-danger-surface)] p-2">
        <p className="text-[11px]">Delete “{entry.name}” from the library?</p>
        <div className="flex gap-1">
          <Button size="xs" variant="destructive" onClick={() => void run(() => onDelete(entry))}>
            Delete
          </Button>
          <Button size="xs" variant="ghost" onClick={() => setMode('view')}>
            Cancel
          </Button>
        </div>
        {error && <p className="text-[11px] text-[var(--nf-color-feedback-danger)]">{error}</p>}
      </li>
    )
  }

  return (
    <li className="group flex items-center gap-0.5">
      <button
        type="button"
        aria-current={selected ? 'true' : undefined}
        title={entryMeta(entry)}
        onClick={() => onSelect(entry)}
        className={cn(rowClass, selected && 'bg-[var(--accent-subtle)] font-medium')}
      >
        <span className="min-w-0 flex-1 truncate">{entry.name}</span>
        {entry.kind === 'imported' && entry.sourceFormat && (
          <span className="rounded-chip border border-[var(--nf-color-border-default)] px-1.5 font-mono text-[10px] text-[var(--nf-color-text-secondary)]">
            {FORMAT_BADGE[entry.sourceFormat]}
          </span>
        )}
      </button>
      <MenuButton
        label={`More actions for ${entry.name}`}
        variant="ghost"
        size="icon-sm"
        items={[
          {
            label: 'Rename…',
            onSelect: () => {
              setName(entry.name)
              setMode('rename')
            },
          },
          ...EXPORT_FORMATS.map((format) => ({
            label: `Export as ${format.label}`,
            onSelect: () => onExport(entry, format.id),
          })),
          { label: 'Delete…', danger: true, onSelect: () => setMode('delete') },
        ]}
      >
        <MoreHorizontal className="h-3.5 w-3.5" aria-hidden="true" />
      </MenuButton>
    </li>
  )
}
