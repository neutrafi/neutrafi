/**
 * Saves the report zip. The desktop asks for the file with the native Save
 * panel; the browser preview writes to the path typed on the page.
 */
import { save } from '@tauri-apps/plugin-dialog'
import { isTauri } from '@/lib/api'
import * as diag from '@/lib/diagnosticsApi'
import type { CheckInput, ExportResult } from '@/lib/diagnosticsApi'

/** Returns null when the person cancels the Save panel. */
export async function saveReportBundle(
  checks: CheckInput[],
  browserPath: string,
): Promise<ExportResult | null> {
  let path = browserPath
  if (isTauri) {
    const suggestion = await diag.diagnosticsReportPath().catch(() => null)
    const chosen = await save({
      defaultPath: suggestion?.path,
      filters: [{ name: 'Neutrafi report', extensions: ['zip'] }],
    })
    if (!chosen) return null
    path = chosen
  }
  return diag.diagnosticsExportReport(path, checks)
}
