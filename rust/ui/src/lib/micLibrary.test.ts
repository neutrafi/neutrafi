import { beforeEach, describe, expect, it } from 'vitest'
import {
  addMic,
  loadMicLibrary,
  MIC_LIBRARY_KEY,
  removeMic,
  setDefaultMic,
  type SavedMic,
} from '@/lib/micLibrary'

function micInput(model: string, calibrationText: string): Omit<SavedMic, 'id' | 'addedAt'> {
  return {
    model,
    serial: null,
    orientation: 0,
    sensitivityDb: null,
    range: 'Relative only',
    points: 2,
    fileName: `${model}.txt`,
    calibrationText,
  }
}

beforeEach(() => {
  localStorage.clear()
})

describe('micLibrary', () => {
  it('returns an empty library from empty storage', () => {
    expect(loadMicLibrary()).toEqual({ mics: [], defaultId: null })
  })

  it('round-trips an added mic and makes it the default', () => {
    addMic(micInput('UMIK-1', 'raw text one'))
    const loaded = loadMicLibrary()
    expect(loaded.mics).toHaveLength(1)
    expect(loaded.mics[0]).toMatchObject({
      model: 'UMIK-1',
      fileName: 'UMIK-1.txt',
      calibrationText: 'raw text one',
    })
    expect(loaded.defaultId).toBe(loaded.mics[0].id)
  })

  it('keeps one mic when the same calibration text is added twice', () => {
    addMic(micInput('UMIK-1', 'same text'))
    addMic(micInput('UMIK-1', 'same text'))
    const loaded = loadMicLibrary()
    expect(loaded.mics).toHaveLength(1)
    expect(loaded.defaultId).toBe(loaded.mics[0].id)
  })

  it('moves the default to the next mic and clears it with the last one', () => {
    const first = addMic(micInput('Mic One', 'text one'))
    const second = addMic(micInput('Mic Two', 'text two'))
    expect(second.defaultId).toBe(second.mics[1].id)

    const afterRemove = removeMic(second.mics[1].id)
    expect(afterRemove.mics).toHaveLength(1)
    expect(afterRemove.defaultId).toBe(first.mics[0].id)

    const empty = removeMic(afterRemove.mics[0].id)
    expect(empty).toEqual({ mics: [], defaultId: null })
    expect(loadMicLibrary()).toEqual({ mics: [], defaultId: null })
  })

  it('keeps an explicit empty default after a phone calibration', () => {
    const saved = addMic(micInput('Phone', 'phone text'))
    expect(saved.defaultId).toBe(saved.mics[0].id)
    setDefaultMic(null)
    expect(loadMicLibrary().defaultId).toBeNull()
  })

  it('reads corrupt JSON as an empty library without throwing', () => {
    localStorage.setItem(MIC_LIBRARY_KEY, '{nope')
    expect(loadMicLibrary()).toEqual({ mics: [], defaultId: null })
  })

  it('drops an entry without calibrationText', () => {
    localStorage.setItem(
      MIC_LIBRARY_KEY,
      JSON.stringify({
        mics: [
          { id: 'a', model: 'Mic A', fileName: 'a.txt', calibrationText: 'text a' },
          { id: 'b', model: 'Mic B', fileName: 'b.txt' },
        ],
        defaultId: 'b',
      }),
    )
    const loaded = loadMicLibrary()
    expect(loaded.mics.map((mic) => mic.id)).toEqual(['a'])
    expect(loaded.defaultId).toBe('a')
  })
})
