/** Clock time of the next automatic reconnect try, for the offline copy. */
export function retryText(retryAt: number | null): string | null {
  if (retryAt === null) return null
  const time = new Date(retryAt).toLocaleTimeString([], {
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
  })
  return `Reconnecting… next try at ${time}`
}
