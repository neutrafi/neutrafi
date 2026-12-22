import { call } from './api'
import type { OutputSounds, TargetRef } from '../types'

/** The sound of every output that has one, and which output plays. */
export const outputSounds = (): Promise<OutputSounds> => call<OutputSounds>('outputs_sounds')

export const setOutputTarget = (output: string, target: TargetRef): Promise<OutputSounds> =>
  call<OutputSounds>('outputs_set_target', { output, target })

/** Give `to` the target and the EQ of `from`. Its correction stays. */
export const copyOutputSound = (from: string, to: string): Promise<OutputSounds> =>
  call<OutputSounds>('outputs_copy_sound', { from, to })

/** Forget the correction, the target and the EQ of an output: it plays like a new one. */
export const forgetOutputSound = (output: string): Promise<OutputSounds> =>
  call<OutputSounds>('outputs_forget_sound', { output })
