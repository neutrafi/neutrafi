import { describe, expect, it } from 'vitest'
import { keptTargetProfile } from './profileManage'
import { seedProfiles } from './profiles'

describe('keptTargetProfile', () => {
  it('keeps unsaved target edits as a new profile named My target', () => {
    const [active] = seedProfiles()
    const rows = [
      { id: active.id, name: active.name },
      { id: 'other', name: 'Other' },
    ]
    const kept = keptTargetProfile(active, rows)

    expect(kept.name).toBe('My target')
    expect(kept.id).not.toBe(active.id)
    expect(kept.id).not.toBe('other')
  })

  it('numbers a second My target instead of reusing the name', () => {
    const [active] = seedProfiles()
    const first = keptTargetProfile(active, [{ id: active.id, name: active.name }])
    const second = keptTargetProfile(active, [
      { id: active.id, name: active.name },
      { id: first.id, name: first.name },
    ])

    expect(second.name).toBe('My target (2)')
    expect(second.id).not.toBe(first.id)
  })
})
