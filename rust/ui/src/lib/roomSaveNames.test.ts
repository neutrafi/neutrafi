import { beforeEach, describe, expect, it } from 'vitest'
import * as api from './api'
import { resetMockBackend } from './mock'
import { roomAnalyzeCaptures, roomRedesign, roomSaveProfile } from './roomApi'
import { normalizeRoomTarget } from './roomTargets'

async function save(surveyId: string) {
  const analysis = await roomAnalyzeCaptures({
    surveyId,
    handles: [`${surveyId}/p0/left`],
    micText: null,
  })
  const design = await roomRedesign('room-test', normalizeRoomTarget())
  return (await roomSaveProfile({ name: 'Den', analysis, design })).profile
}

describe('saving rooms of one name in the browser preview', () => {
  beforeEach(() => resetMockBackend())

  it('keeps an earlier room and replaces only the same survey, as the desktop does', async () => {
    const first = await save('survey-a')
    const other = await save('survey-b')
    expect(other.id).not.toBe(first.id)
    expect([first.name, other.name]).toEqual(['Den', 'Den 2'])

    expect(await save('survey-a')).toMatchObject({ id: first.id, name: 'Den' })
    await expect(api.restoreProfileVersion(first.id, 'previous')).resolves.toMatchObject({
      id: first.id,
    })
  })
})
