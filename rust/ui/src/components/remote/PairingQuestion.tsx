import { useCallback, useEffect, useState } from 'react'
import { AccessibleDialog } from '@/components/apps/AccessibleDialog'
import { Button } from '@/components/ui/button'
import * as api from '@/lib/api'
import { formatCode } from '@/lib/utils'
import type { RemotePairingQuestion } from '@/types'

/**
 * Asks whether to let in a phone that sent the right code. The main window
 * mounts it once, last, so it shows over every page and over the pairing sheet.
 */
export function PairingQuestion() {
  const [question, setQuestion] = useState<RemotePairingQuestion | null>(null)

  const load = useCallback(async () => {
    const status = await api.remoteStatus()
    setQuestion(status.pairingQuestion ?? null)
  }, [])

  useEffect(() => {
    let cancelled = false
    let unlisten: (() => void) | undefined
    const update = () => {
      void load().catch(() => {
        // The next status change reads it again.
      })
    }
    update()
    void api
      .subscribeRemoteStatus(update)
      .then((off) => {
        if (cancelled) off()
        else unlisten = off
      })
      .catch(() => {
        // The browser preview has no event bridge.
      })
    return () => {
      cancelled = true
      unlisten?.()
    }
  }, [load])

  if (!question) return null
  const number = formatCode(question.number)
  // The question goes away with the status that has none any more.
  const answer = (allow: boolean) => {
    void api.remotePairingAnswer(question.id, allow).catch(() => {
      // It stays open, so the button can be pressed again.
    })
  }

  return (
    <AccessibleDialog
      key={question.id}
      title="Allow this phone?"
      description={
        <>
          <bdi className="inline-block max-w-full truncate align-bottom">{question.phoneName}</bdi>{' '}
          wants to pair. Allow it only if the phone shows this number.{' '}
          <span className="sr-only">{number}</span>
        </>
      }
      onClose={() => answer(false)}
      testId="pairing-question"
      closeLabel="Close and don't allow"
      // It opens by itself, so a click that was on its way must not answer it.
      closeOnOutsideClick={false}
      widthClass="max-w-[420px]"
      footer={
        <>
          <Button variant="secondary" data-autofocus onClick={() => answer(false)}>
            Don't allow
          </Button>
          <Button onClick={() => answer(true)}>Allow</Button>
        </>
      }
    >
      <p
        className="text-center font-mono text-[34px] font-semibold leading-10 tabular-nums"
        data-testid="pairing-question-number"
      >
        {number}
      </p>
    </AccessibleDialog>
  )
}
