import { useState } from 'react'
import { CheckOverview } from '@/pages/check/CheckOverview'
import { ComparePage } from '@/pages/check/ComparePage'
import { TranslationCheck } from '@/pages/check/TranslationCheck'

type CheckView = 'overview' | 'translation' | 'compare'

/** Check section router. Views are local because checks are temporary. */
export function CheckPage() {
  const [view, setView] = useState<CheckView>('overview')
  if (view === 'translation') return <TranslationCheck onExit={() => setView('overview')} />
  if (view === 'compare') return <ComparePage onBack={() => setView('overview')} />
  return (
    <CheckOverview
      onTranslation={() => setView('translation')}
      onCompare={() => setView('compare')}
    />
  )
}
