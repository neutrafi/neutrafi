import { describe, expect, it } from 'vitest'
import { micFor } from '@/lib/roomApi'
import { createDraft } from '@/lib/survey'

describe('micFor', () => {
  it('sends no model or serial for a draft without a calibration file', () => {
    const mic = micFor(createDraft({ micId: 'native' }), null)
    expect(mic).not.toHaveProperty('model')
    expect(mic).not.toHaveProperty('serial')
    expect(mic).toEqual({ orientation: '0' })
  })
})
