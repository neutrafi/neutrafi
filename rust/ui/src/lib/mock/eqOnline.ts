import { ApiError } from '../api'

/** The browser mock has no source with permission, so every source is refused. */
function notAllowed(): never {
  throw new ApiError({
    code: 'eq.online.not_allowed',
    message: 'This source has not given permission to share its measurements.',
  })
}

/** Command name to mock handler, merged into the browser mock's dispatch. */
export const eqOnlineCommands: Record<string, (args: Record<string, unknown>) => unknown> = {
  eq_online_sources: () => [],
  eq_online_search: notAllowed,
  eq_online_fetch: notAllowed,
}
