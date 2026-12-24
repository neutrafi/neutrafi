/**
 * Without this, a file dropped beside a drop zone replaces the page. The zones
 * take their files before the event gets here; dragged text is left alone.
 */
export function refuseStrayFileDrops(): void {
  for (const type of ['dragover', 'drop'] as const) {
    window.addEventListener(type, (event) => {
      if (event.defaultPrevented || !event.dataTransfer?.types.includes('Files')) return
      event.preventDefault()
      event.dataTransfer.dropEffect = 'none'
    })
  }
}
