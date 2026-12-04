import { useEffect, useState } from 'react'
import { useCheck } from '@/hooks/useCheck'
import { CheckOverview } from '@/pages/check/CheckOverview'
import { ComparePage } from '@/pages/check/ComparePage'
import { TranslationCheck } from '@/pages/check/TranslationCheck'

type CheckView = 'overview' | 'translation' | 'compare'

/** Check section router. Views are local because checks are temporary. */
export function CheckPage() {
  const [view, setView] = useState<CheckView>('overview')
  const { clear } = useCheck()

  // Every Check override ends when its screen closes or the tab is left.
  useEffect(() => () => void clear(), [clear, view])

  // The desktop ends the override when the window closes or the output
  // changes; return to the overview so no screen claims a check still plays.
  useEffect(() => {
    let disposed = false
    let off: (() => void) | undefined
    import('@tauri-apps/api/event')
      .then(({ listen }) => listen('check://ended', () => setView('overview')))
      .then(
        (unlisten) => (disposed ? unlisten() : (off = unlisten)),
        () => {
          // Browser preview and the mock backend have no Tauri event bridge.
        },
      )
    return () => {
      disposed = true
      off?.()
    }
  }, [])

  if (view === 'translation') return <TranslationCheck onExit={() => setView('overview')} />
  if (view === 'compare') return <ComparePage onBack={() => setView('overview')} />
  return (
    <CheckOverview
      onTranslation={() => setView('translation')}
      onCompare={() => setView('compare')}
    />
  )
}
