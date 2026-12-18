import { Meta } from '../../components/ui'
import { setStrength } from '../../state/remoteActions'
import type { RemoteAction, RemoteView, StrengthData } from '../../protocol/types'
import { ChoiceCard } from './ViewParts'

export function StrengthView({
  view,
  data,
  onAction,
}: {
  view: RemoteView
  data: StrengthData
  onAction: (action: RemoteAction) => void
}) {
  const selected = data.selected
  const rangeNote = data.rangeNote
  const choices = (data.choices ?? []).map((choice) => ({
    strength: choice.strength ?? '',
    label: choice.label ?? '',
    description: choice.description ?? '',
  }))
  return (
    <>
      {choices.map((choice) => (
        <ChoiceCard
          key={choice.strength}
          title={choice.label}
          description={choice.description}
          selected={selected === choice.strength}
          disabled={!view.actions.includes('set_strength')}
          onPress={() =>
            onAction(
              setStrength(
                { surveyId: view.surveyId, revision: view.revision },
                choice.strength === 'gentle' || choice.strength === 'strong'
                  ? choice.strength
                  : 'normal',
              ),
            )
          }
        />
      ))}
      {rangeNote ? <Meta>{rangeNote}</Meta> : null}
    </>
  )
}
