import { useCallback, useRef, useState } from 'react'

/** The question of a pairing with the typed code (protocol §6.1), while it is on screen. */
export interface CheckQuestion {
  /** Six digits. */
  number: string
  /** The person said yes; the computer has not let this phone in yet. */
  confirmed: boolean
}

export function useCheckNumber() {
  const [checkQuestion, setCheckQuestion] = useState<CheckQuestion | null>(null)
  const answer = useRef<((same: boolean) => void) | null>(null)

  const confirmNumber = useCallback(
    (number: string) =>
      new Promise<boolean>((resolve) => {
        answer.current = resolve
        setCheckQuestion({ number, confirmed: false })
      }),
    [],
  )

  const answerCheck = useCallback((same: boolean) => {
    answer.current?.(same)
    setCheckQuestion((question) => question && { ...question, confirmed: same })
  }, [])

  const endCheck = useCallback(() => {
    answer.current = null
    setCheckQuestion(null)
  }, [])

  return { checkQuestion, confirmNumber, answerCheck, endCheck }
}
