import { describe, expect, it, vi } from 'vitest'
import { defaultBand, defaultSettings } from './eq'
import {
  applyImport,
  filterEntries,
  importedEq,
  matchesQuery,
  nextUntitledName,
  unsavedDraft,
  upsertEntry,
  type ImportChoice,
  type ImportSource,
} from './eqLibrary'
import type { EqImport, EqLibraryEntry, GlobalEq, HeadphoneCorrection } from '../types'

function entry(id: string, name: string, kind: EqLibraryEntry['kind']): EqLibraryEntry {
  return {
    id,
    name,
    kind,
    createdAtMs: 0,
    updatedAtMs: 0,
    eq: defaultSettings(),
  }
}

const ROWS = [
  entry('a', 'Vocal clarity', 'my'),
  entry('b', 'Late night', 'my'),
  entry('c', 'HD 650', 'imported'),
  entry('d', 'Room fix', 'imported'),
]

describe('library search and grouping', () => {
  it('matches case-insensitively and ignores surrounding spaces', () => {
    expect(matchesQuery('Vocal clarity', '  CLAR ')).toBe(true)
    expect(matchesQuery('Vocal clarity', 'late')).toBe(false)
    expect(matchesQuery('Vocal clarity', '')).toBe(true)
  })

  it('groups entries by kind and filters each group by the query', () => {
    expect(filterEntries(ROWS, 'my', '').map((row) => row.id)).toEqual(['a', 'b'])
    expect(filterEntries(ROWS, 'imported', '').map((row) => row.id)).toEqual(['c', 'd'])
    expect(filterEntries(ROWS, 'imported', 'room').map((row) => row.id)).toEqual(['d'])
    expect(filterEntries(ROWS, 'my', 'hd 650')).toEqual([])
  })

  it('upserts by id and keeps name order', () => {
    const renamed = { ...ROWS[0], name: 'Aardvark' }
    const next = upsertEntry(ROWS, renamed)
    expect(next).toHaveLength(4)
    expect(next[0].name).toBe('Aardvark')
    const added = upsertEntry(next, entry('e', 'Car', 'imported'))
    expect(added.map((row) => row.name)).toEqual([
      'Aardvark',
      'Car',
      'HD 650',
      'Late night',
      'Room fix',
    ])
  })

  it('names new EQs without clashing with existing names', () => {
    expect(nextUntitledName([])).toBe('Untitled EQ')
    expect(nextUntitledName([entry('x', 'Untitled EQ', 'my')])).toBe('Untitled EQ 2')
    const taken = [entry('x', 'Untitled EQ', 'my'), entry('y', 'Untitled EQ 2', 'my')]
    expect(nextUntitledName(taken)).toBe('Untitled EQ 3')
  })
})

describe('import apply', () => {
  const eq: GlobalEq = { ...defaultSettings(), preampDb: -6.2 }
  eq.parametric = { ...eq.parametric, bands: [defaultBand()] }

  const preview: EqImport = {
    format: 'apo',
    formatLabel: 'Equalizer APO config',
    sha256: 'a'.repeat(64),
    eq,
    filterCount: 1,
    pointCount: 0,
    maxFilters: 16,
    overBudget: false,
    skipped: [],
    correction: null,
    correctionError: null,
  }
  const source: ImportSource = {
    text: 'Preamp: -6.2 dB',
    name: 'Desk speakers.txt',
    size: 15,
    origin: 'chosen',
  }

  function choice(target: ImportChoice['target'], autoPreamp = true): ImportChoice {
    return { target, preview, autoPreamp, source }
  }

  it('uses a suggested preamp when auto preamp is on, the file value otherwise', () => {
    expect(importedEq(preview, false).preampDb).toBe(-6.2)
    expect(importedEq(preview, true).preampDb).not.toBeNaN()
    expect(importedEq(preview, true).parametric.bands).toEqual(eq.parametric.bands)
  })

  it('saves to Imported and loads the EQ for Tone EQ', async () => {
    const saveEntry = vi.fn(async (draft) => ({
      ...entry('new', draft.name, 'imported'),
      ...draft,
    }))
    const loadEq = vi.fn(async () => undefined)
    const saveCorrection = vi.fn(async () => undefined)
    const saved = await applyImport(choice('tone'), { saveEntry, loadEq, saveCorrection })
    expect(saveEntry).toHaveBeenCalledWith(
      expect.objectContaining({
        name: 'Desk speakers',
        kind: 'imported',
        fileName: 'Desk speakers.txt',
        sourceFormat: 'apo',
      }),
    )
    expect(loadEq).toHaveBeenCalledWith(
      expect.objectContaining({ parametric: eq.parametric }),
      'Imported Desk speakers.',
    )
    expect(saveCorrection).not.toHaveBeenCalled()
    expect(saved.id).toBe('new')
  })

  it('saves the correction profile and leaves the editor alone for Correction', async () => {
    const correction: HeadphoneCorrection = {
      modelName: 'HD 650',
      source: 'AutoEQ',
      fileSha256: 'b'.repeat(64),
      kind: 'parametric',
      bands: [defaultBand()],
      points: [],
      preampDb: -4,
    }
    const saveEntry = vi.fn(async (draft) => ({ ...entry('new', draft.name, 'imported') }))
    const loadEq = vi.fn(async () => undefined)
    const saveCorrection = vi.fn(async () => undefined)
    await applyImport(
      { ...choice('correction'), preview: { ...preview, correction } },
      { saveEntry, loadEq, saveCorrection },
    )
    expect(saveCorrection).toHaveBeenCalledWith(correction)
    expect(loadEq).not.toHaveBeenCalled()
    expect(saveEntry).toHaveBeenCalledTimes(1)
  })

  it('refuses a correction target when the file has no correction', async () => {
    const deps = {
      saveEntry: vi.fn(async (draft) => entry('new', draft.name, 'imported')),
      loadEq: vi.fn(async () => undefined),
      saveCorrection: vi.fn(async () => undefined),
    }
    await expect(applyImport(choice('correction'), deps)).rejects.toThrow('no correction')
    expect(deps.saveCorrection).not.toHaveBeenCalled()
  })
})

describe('unsavedDraft', () => {
  const edited = (): GlobalEq => ({ ...defaultSettings(), preampDb: -4 })

  it('keeps nothing when the editor matches the selection or is flat with no selection', () => {
    expect(unsavedDraft(null, defaultSettings(), ROWS)).toBeNull()
    expect(unsavedDraft(ROWS[0], defaultSettings(), ROWS)).toBeNull()
  })

  it('keeps an unsaved, never-saved EQ as the next Untitled My EQ', () => {
    expect(unsavedDraft(null, edited(), ROWS)).toEqual({
      name: 'Untitled EQ',
      kind: 'my',
      eq: edited(),
    })
  })

  it('keeps edits to a selected entry as a new "(edited)" My EQ', () => {
    expect(unsavedDraft(ROWS[2], edited(), ROWS)).toEqual({
      name: 'HD 650 (edited)',
      kind: 'my',
      eq: edited(),
    })
  })
})
