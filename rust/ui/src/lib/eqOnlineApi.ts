import { call } from './api'
import type { EqImport } from '../types'

/** Shown wherever online search is unavailable because no source has permission. */
export const NO_SOURCE_REASON =
  'No source has given permission to share its measurements yet, so online search is off.'

export interface OnlineSource {
  id: string
  name: string
  homepage: string
  licenceNote: string
  allowed: boolean
}

export interface OnlineHit {
  name: string
  url: string
}

export interface OnlineEq {
  name: string
  text: string
  preview: EqImport
}

/** Sources on the allowlist. Empty until a source gives permission. */
export const eqOnlineSources = (): Promise<OnlineSource[]> => call('eq_online_sources')

export const eqOnlineSearch = (sourceId: string, query: string): Promise<OnlineHit[]> =>
  call('eq_online_search', { sourceId, query })

/** Fetch one result and parse it. Changes nothing until the user imports it. */
export const eqOnlineFetch = (sourceId: string, url: string, name: string): Promise<OnlineEq> =>
  call('eq_online_fetch', { sourceId, url, name })
