import { afterEach, describe, expect, it } from 'vitest'
import { buildVerification } from '@/lib/mock'
import { createSurveyEngineCore } from './engine'
import type { SurveyProviders } from './engineTypes'
import type { SavedRoomProfile } from './types'

const saved = { version: 1, name: 'Den', profileId: 'room-den' } as SavedRoomProfile

/** A survey whose save and check only write down when they ran. */
function applying(providers: SurveyProviders = {}) {
  const steps: string[] = []
  const engine = createSurveyEngineCore({
    persist: false,
    providers: {
      save: async () => {
        steps.push('save')
        return saved
      },
      verify: async () => {
        steps.push('verify')
        return { verification: buildVerification('pass') }
      },
      ...providers,
    },
  })
  engine.startSurvey()
  return { engine, steps }
}

afterEach(() => window.localStorage.clear())

describe('Apply', () => {
  it('starts live audio before it saves and checks', async () => {
    const { engine, steps } = applying()
    const applied = engine.saveAndVerify(async () => {
      steps.push('start')
    })
    expect(engine.getState().busy).toBe('save')
    await applied
    expect(steps).toEqual(['start', 'save', 'verify'])
    expect(engine.getState().verification?.outcome).toBe('pass')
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
})
