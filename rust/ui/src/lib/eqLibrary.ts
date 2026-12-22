import { save } from '@tauri-apps/plugin-dialog'
import * as api from './api'
import { defaultSettings, formatDb, suggestedPreamp } from './eq'
import { roomTargetExportCurve } from './roomApi'
import type {
  CustomCurve,
  EqExportFormat,
  EqFileFormat,
  EqImport,
  EqLibraryDraft,
  EqLibraryEntry,
  GlobalEq,
  HeadphoneCorrection,
} from '../types'

export type ImportTarget = 'eq' | 'correction'

/** The file or text the import sheet is reading. */
export interface ImportSource {
  text: string
  /** File name, or null for pasted text. */
  name: string | null
  size: number
  origin: 'dropped' | 'chosen' | 'pasted' | 'online'
}

/** What the user chose in the import sheet; nothing is applied before Apply. */
export interface ImportChoice {
  target: ImportTarget
  preview: EqImport
  autoPreamp: boolean
  source: ImportSource
}

/** Short badge shown next to imported entries in the library rail. */
export const FORMAT_BADGE: Record<EqFileFormat, string> = {
  apo: 'APO',
  rew: 'REW',
  autoEq: 'AutoEQ',
  graphicEq: 'GraphicEQ',
  csv: 'CSV',
}

export const EXPORT_FORMATS: ReadonlyArray<{
  id: EqExportFormat
  label: string
  suffix: string
  extension: string
}> = [
  { id: 'apo', label: 'Equalizer APO config', suffix: '', extension: 'txt' },
  { id: 'autoEq', label: 'AutoEQ ParametricEQ.txt', suffix: ' ParametricEQ', extension: 'txt' },
  { id: 'graphicEq', label: 'GraphicEQ.txt', suffix: ' GraphicEQ', extension: 'txt' },
  { id: 'csv', label: 'CSV frequency,gain', suffix: '', extension: 'csv' },
]

export function sameEq(left: GlobalEq, right: GlobalEq): boolean {
  return JSON.stringify(left) === JSON.stringify(right)
}

function fileStem(name: string): string {
  return name.replace(/\.[^.]+$/, '').trim() || name
}

/** "6 bands · Preamp −3.0 dB" */
export function eqSummary(eq: GlobalEq): string {
  const bands = eq.parametric.bands.length
  const graphic = eq.graphic.enabled && eq.graphic.bandsDb.some((gain) => Math.abs(gain) > 0.05)
  const preamp = formatDb(eq.preampDb).replace('-', '−')
  return [
    `${bands} ${bands === 1 ? 'band' : 'bands'}`,
    ...(graphic ? ['graphic EQ'] : []),
    `Preamp ${preamp} dB`,
  ].join(' · ')
}

export function entryMeta(entry: EqLibraryEntry): string {
  const date = new Date(entry.updatedAtMs).toLocaleDateString(undefined, {
    day: 'numeric',
    month: 'short',
  })
  return entry.kind === 'imported'
    ? `${entry.fileName ?? 'Imported'} · imported ${date}`
    : `${eqSummary(entry.eq)} · edited ${date}`
}

/**
 * Save one text file. The desktop app asks where with the native Save panel and
 * Rust writes the file (its web view drops downloads on macOS); the browser
 * preview downloads it. Returns where it went, or null when the user cancelled.
 */
async function saveTextFile(
  file: { name: string; label: string; extension: string },
  write: (path: string) => Promise<void>,
  read: () => Promise<string>,
): Promise<string | null> {
  if (api.isTauri) {
    const path = await save({
      defaultPath: file.name,
      filters: [{ name: file.label, extensions: [file.extension] }],
    })
    if (!path) return null
    await write(path)
    return path
  }
  const link = document.createElement('a')
  link.href = `data:text/plain;charset=utf-8,${encodeURIComponent(await read())}`
  link.download = file.name
  link.click()
  return file.name
}

/** Export a custom target as a REW house curve. */
export function exportTarget(curve: CustomCurve, name: string): Promise<string | null> {
  return saveTextFile(
    { name: `${name}.txt`, label: 'REW house curve', extension: 'txt' },
    (path) => api.targetExportFile(curve, path),
    () => roomTargetExportCurve(curve),
  )
}

/** Export `eq` as `format`. */
export function exportEq(
  eq: GlobalEq,
  format: EqExportFormat,
  name: string,
): Promise<string | null> {
  const option = EXPORT_FORMATS.find((item) => item.id === format) ?? EXPORT_FORMATS[0]
  return saveTextFile(
    {
      name: `${name}${option.suffix}.${option.extension}`,
      label: option.label,
      extension: option.extension,
    },
    (path) => api.eqExportFile(eq, format, path),
    () => api.eqExport(eq, format),
  )
}

/** Case-insensitive substring match; an empty query matches everything. */
export function matchesQuery(name: string, query: string): boolean {
  const needle = query.trim().toLowerCase()
  return !needle || name.toLowerCase().includes(needle)
}

/** Library entries of one kind whose name matches `query`, in library order. */
export function filterEntries(
  entries: EqLibraryEntry[],
  kind: EqLibraryEntry['kind'],
  query: string,
): EqLibraryEntry[] {
  return entries.filter((entry) => entry.kind === kind && matchesQuery(entry.name, query))
}

/** Insert or replace `saved` by id; keeps the library's name order. */
export function upsertEntry(entries: EqLibraryEntry[], saved: EqLibraryEntry): EqLibraryEntry[] {
  const next = entries.filter((entry) => entry.id !== saved.id).concat(saved)
  return next.toSorted(
    (left, right) =>
      left.name.toLowerCase().localeCompare(right.name.toLowerCase()) ||
      left.id.localeCompare(right.id),
  )
}

/** "Untitled EQ", then "Untitled EQ 2", … skipping names already in use. */
export function nextUntitledName(entries: EqLibraryEntry[]): string {
  const taken = new Set(entries.map((entry) => entry.name))
  if (!taken.has('Untitled EQ')) return 'Untitled EQ'
  let index = 2
  while (taken.has(`Untitled EQ ${index}`)) index += 1
  return `Untitled EQ ${index}`
}

/**
 * A My EQ draft that keeps the editor's unsaved edits before something
 * replaces them, or null when nothing would be lost (the editor matches the
 * selected entry, or nothing is selected and the editor is flat).
 */
export function unsavedDraft(
  selected: EqLibraryEntry | null,
  eq: GlobalEq,
  entries: EqLibraryEntry[],
): EqLibraryDraft | null {
  if (sameEq(selected ? selected.eq : defaultSettings(), eq)) return null
  const name = selected ? `${selected.name} (edited)` : nextUntitledName(entries)
  return { name: name.slice(0, 120), kind: 'my', eq }
}

/** The EQ an import produces: the file's filters, preamp per the Auto preamp switch. */
export function importedEq(preview: EqImport, autoPreamp: boolean): GlobalEq {
  return {
    ...preview.eq,
    preampDb: autoPreamp ? suggestedPreamp(preview.eq) : preview.eq.preampDb,
  }
}

export interface ImportDeps {
  saveEntry: (draft: EqLibraryDraft) => Promise<EqLibraryEntry>
  loadEq: (eq: GlobalEq, entryId: string, message: string) => Promise<void>
  saveCorrection: (correction: HeadphoneCorrection) => Promise<unknown>
}

/**
 * Apply an import. Always keeps it in the Imported section; then either loads
 * it as the EQ or saves it as the correction for this output.
 */
export async function applyImport(choice: ImportChoice, deps: ImportDeps): Promise<EqLibraryEntry> {
  const { preview, source, target, autoPreamp } = choice
  const eq = importedEq(preview, autoPreamp)
  const entry = await deps.saveEntry({
    name: fileStem(source.name ?? 'Pasted EQ').slice(0, 120),
    kind: 'imported',
    sourceFormat: preview.format,
    fileName: source.name ?? undefined,
    sha256: preview.sha256,
    eq,
  })
  if (target === 'correction') {
    if (!preview.correction) throw new Error('This file has no correction to apply.')
    await deps.saveCorrection(preview.correction)
  } else {
    await deps.loadEq(eq, entry.id, `Imported ${entry.name}.`)
  }
  return entry
}
