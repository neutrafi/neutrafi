import { describe, expect, it, vi } from 'vitest'

vi.mock('@/lib/measureApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/measureApi')>()),
  isLiveMeasurementAvailable: () => true,
}))

import { createDraft, migrateDraft } from './draft'

describe('live survey drafts', () => {
  it('start empty without a mock microphone, output or timing test', () => {
    const draft = createDraft()
    expect(draft.setup.input).toBe('')
    expect(draft.setup.inputUid).toBe('')
    expect(draft.setup.output).toBe('')
    expect(draft.setup.outputUid).toBe('')
    expect(draft.setup.sampleRate).toBe(0)
    expect(draft.setup.inputChannels).toBe(0)
    expect(draft.setup.outputChannels).toBe(0)
    expect(draft.setup.timingTested).toBe(false)
    expect(draft.setup.timingMessage).toBe('')
  })

  it('strips a mock microphone from a stored draft', () => {
    const stored = {
      ...createDraft({ id: 'stored' }),
      setup: {
        ...createDraft().setup,
        input: 'UMIK-1',
        inputUid: 'mock-umik-1',
        output: 'System output',
        outputUid: 'mock-system-output',
        timingTested: true,
        timingMessage: 'Reference heard on both channels, 3.1 ms',
      },
    }
    const migrated = migrateDraft({ ...stored, version: 2 })
    expect(migrated?.setup.input).toBe('')
    expect(migrated?.setup.inputUid).toBe('')
    expect(migrated?.setup.output).toBe('')
    expect(migrated?.setup.outputUid).toBe('')
    expect(migrated?.setup.timingTested).toBe(false)
    expect(migrated?.setup.timingMessage).toBe('')
  })
})
