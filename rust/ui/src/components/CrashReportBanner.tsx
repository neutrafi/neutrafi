import { useEffect, useState } from 'react'
import { PlatformNote } from '@/components/apps/PlatformNote'
import { Button } from '@/components/ui/button'
import * as diag from '@/lib/diagnosticsApi'
import { readPref, writePref } from '@/lib/uiPrefs'
import { saveReportBundle } from '@/lib/reportBundle'

/** The newest crash file the person has dealt with (saved, reported or dismissed). */
export const CRASH_OFFER_KEY = 'neutrafi.crashOffer.v1'

/**
 * Offers the report after an unexpected quit. It shows once per crash file:
 * acting on the offer records the file name, so the same crash never returns.
 */
export function CrashReportBanner() {
  const [crash, setCrash] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [savedTo, setSavedTo] = useState<string | null>(null)

  useEffect(() => {
    let cancelled = false
    diag
      .diagnosticsPendingCrash()
      .then((name) => {
        if (!cancelled && name && name !== readPref<string | null>(CRASH_OFFER_KEY, null)) {
          setCrash(name)
        }
      })
      .catch(() => undefined)
    return () => {
      cancelled = true
    }
  }, [])

  if (crash === null) return null

  const dealtWith = () => {
    writePref(CRASH_OFFER_KEY, crash)
    setCrash(null)
  }

  const run = async (action: () => Promise<void>) => {
    setBusy(true)
    setError(null)
    try {
      await action()
    } catch (caught) {
      setError(caught instanceof Error ? caught.message : String(caught))
    } finally {
      setBusy(false)
    }
  }

  // Both report actions save the zip first: the crash file is inside it.
  // Saving keeps the banner open so the path is visible; Dismiss ends the offer.
  const saveReport = () =>
    run(async () => {
      const saved = await saveReportBundle([], '')
      if (saved === null) return
      writePref(CRASH_OFFER_KEY, crash)
      setSavedTo(saved.path)
    })

  const reportOnGitHub = () =>
    run(async () => {
      const saved = await saveReportBundle([], '')
      if (saved === null) return
      await diag.diagnosticsOpenBugReport([])
      dealtWith()
    })

  return (
    <div className="mx-4 mt-3" data-testid="crash-report-banner">
      <PlatformNote
        tone="warning"
        title="Neutrafi quit unexpectedly"
        actions={
          <>
            {savedTo === null && (
              <Button size="sm" disabled={busy} onClick={() => void saveReport()}>
                Save report
              </Button>
            )}
            <Button
              variant="secondary"
              size="sm"
              disabled={busy}
              onClick={() => void reportOnGitHub()}
            >
              Report on GitHub
            </Button>
            <Button variant="ghost" size="sm" disabled={busy} onClick={dealtWith}>
              Dismiss
            </Button>
          </>
        }
      >
        {savedTo === null
          ? 'A crash report was written on this computer. Save the report, then attach the zip to a GitHub issue. The zip includes the crash file and stays here until you attach it.'
          : `Report saved to ${savedTo}. Attach this zip to a GitHub issue. It includes the crash file.`}
      </PlatformNote>
      {error && (
        <p role="alert" className="mt-2 text-[12px] text-[var(--nf-color-feedback-warning)]">
          {error}
        </p>
      )}
    </div>
  )
}
