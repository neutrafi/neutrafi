import { chooseArea } from '../../state/remoteActions'
import type { AreaData, RemoteAction, RemoteView } from '../../protocol/types'
import { ChoiceCard } from './ViewParts'

export function AreaView({
  view,
  data,
  onAction,
}: {
  view: RemoteView
  data: AreaData
  onAction: (action: RemoteAction) => void
}) {
  const selected = data.selected
  const choices = (data.choices ?? []).map((choice) => ({
    area: choice.area ?? '',
    label: choice.label ?? '',
    description: choice.description ?? '',
  }))
  return (
    <>
      {choices.map((choice) => (
        <ChoiceCard
          key={choice.area}
          title={choice.label}
          description={choice.description}
          selected={selected === choice.area}
          disabled={!view.actions.includes('choose_area')}
          onPress={() =>
            onAction(
              chooseArea(
                { surveyId: view.surveyId, revision: view.revision },
                choice.area === 'sofa' ? 'sofa' : 'seat',
              ),
            )
          }
        />
      ))}
    </>
  )
}
