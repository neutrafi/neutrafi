import { afterEach, describe, expect, it } from 'vitest'
import { ApiError } from '@/lib/api'
import { buildVerification } from '@/lib/mock'
import { createSurveyEngineCore } from './engine'
import type { SurveyProviders } from './engineTypes'
import type { SavedRoomProfile, SeatResponse } from './types'

const saved = { version: 1, name: 'Den', profileId: 'room-den' } as SavedRoomProfile
const seat: SeatResponse = { average: [{ hz: 100, db: 2 }], left: null, right: null }

/** A survey whose save and check only write down when they ran. */
function applying(override: SurveyProviders | ((steps: string[]) => SurveyProviders) = {}) {
  const steps: string[] = []
  const providers = typeof override === 'function' ? override(steps) : override
  const compared: Array<SeatResponse | null> = []
  const engine = createSurveyEngineCore({
    persist: false,
    providers: {
      measurePrevious: async () => {
        steps.push('previous')
        return seat
      },
      save: async () => {
        steps.push('save')
        return saved
      },
      verify: async (_draft, _design, previous) => {
        steps.push('verify')
        compared.push(previous)
        return { verification: buildVerification('pass') }
      },
      ...providers,
    },
  })
  engine.startSurvey()
  return { engine, steps, compared }
}

/** The sound plays on other channels until Apply moves it. */
function route(override: SurveyProviders = {}) {
  let moved = false
  return (steps: string[]): SurveyProviders => ({
    playOnMeasured: async () => {
      steps.push('move')
      if (moved) return null
      moved = true
      return { from: null }
    },
    playAsBefore: async () => {
      steps.push('back')
      return true
    },
    ...override,
  })
}

afterEach(() => window.localStorage.clear())

describe('Apply', () => {
  it('starts live audio before it saves and checks', async () => {
    const { engine, steps } = applying()
    const applied = engine.saveAndVerify(async () => {
      steps.push('start')
    })
    expect(engine.getState().busy).not.toBeNull()
    await applied
    expect(steps).toEqual(['start', 'previous', 'save', 'verify'])
    expect(engine.getState().verification?.outcome).toBe('pass')
  })

  it('checks the new filter against the one it replaced, also when it is checked again', async () => {
    const { engine, compared } = applying()
    await engine.saveAndVerify()
    await engine.verify()
    expect(compared).toEqual([seat, seat])
  })

  it('still saves when the previous filter could not be measured', async () => {
    const { engine, steps, compared } = applying({
      measurePrevious: async () => {
        throw new ApiError({ code: 'measure.too_noisy', message: 'Noise.' })
      },
    })
    await engine.saveAndVerify()
    expect(steps).toEqual(['save', 'verify'])
    expect(compared).toEqual([null])
  })

  it('saves nothing when the sweep of the previous filter is stopped', async () => {
    const { engine, steps } = applying({
      measurePrevious: async () => {
        throw new ApiError({ code: 'measure.cancelled', message: 'Stopped.' })
      },
    })
    await engine.saveAndVerify()
    expect(steps).toEqual([])
    expect(engine.getState()).toMatchObject({ busy: null, savedProfile: null })
  })

  it('checks both filters on the measured channels and leaves the sound there', async () => {
    const { engine, steps } = applying(route())
    await engine.saveAndVerify()
    expect(steps).toEqual(['move', 'previous', 'save', 'move', 'verify'])
    expect(engine.getState().soundMove).toEqual({ from: null })
  })

  it('leaves the sound on the measured channels when only the check fails', async () => {
    const { engine, steps } = applying(route({ verify: () => Promise.reject(new Error('Noise.')) }))
    await engine.saveAndVerify()
    expect(engine.getState()).toMatchObject({ error: 'Noise.', soundMove: { from: null } })
    expect(steps).not.toContain('back')
  })

  it.each<[string, SurveyProviders]>([
    ['the save fails', { save: () => Promise.reject(new Error('Disk full.')) }],
    [
      'the first sweep is stopped',
      {
        measurePrevious: async () => {
          throw new ApiError({ code: 'measure.cancelled', message: 'Stopped.' })
        },
      },
    ],
  ])('puts the sound back when %s', async (_, failing) => {
    const { engine, steps } = applying(route(failing))
    await engine.saveAndVerify()
    expect(steps.at(-1)).toBe('back')
    expect(engine.getState()).toMatchObject({ savedProfile: null, soundMove: null })
  })

  it('saves the room and says why when the sound cannot move', async () => {
    const { engine, steps } = applying(
      route({ playOnMeasured: () => Promise.reject(new Error('Those channels are gone.')) }),
    )
    await engine.saveAndVerify()
    expect(steps).toEqual(['previous', 'save'])
    expect(engine.getState().savedProfile?.profileId).toBe('room-den')
    expect(engine.getState().error).toContain('Those channels are gone.')
  })

  it('goes on under the name the room was saved as', async () => {
    const { engine } = applying({ save: async () => ({ ...saved, name: 'Studio room 2' }) })
    await engine.saveAndVerify()
    expect(engine.getState().draft.name).toBe('Studio room 2')
  })

  it('starts live audio again when only the check is repeated', async () => {
    const { engine, steps } = applying()
    await engine.verify(async () => {
      steps.push('start')
    })
    expect(steps).toEqual(['start', 'verify'])
  })

  it('saves nothing when the survey is left while live audio starts', async () => {
    const { engine, steps } = applying()
    await engine.saveAndVerify(async () => engine.exitSurvey(false))
    expect(steps).toEqual([])
  })

  it('checks nothing when the page closes during the save', async () => {
    const { engine, steps } = applying({
      save: async () => {
        engine.dispose()
        return saved
      },
    })
    await engine.saveAndVerify()
    expect(steps).toEqual(['previous'])
    expect(engine.getState().savedProfile?.profileId).toBe('room-den')
  })
})
