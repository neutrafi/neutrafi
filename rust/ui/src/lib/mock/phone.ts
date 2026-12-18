/** Desktop-only phone and tracking commands: the browser preview has no phone, so they do nothing. */
const noop = () => undefined

export const phoneCommands: Record<string, (args: Record<string, unknown>) => unknown> = {
  room_tracking_start: noop,
  room_tracking_start_wired: noop,
  room_tracking_hold: noop,
  room_tracking_stop: noop,
  remote_view_publish: noop,
  remote_view_clear: noop,
}
