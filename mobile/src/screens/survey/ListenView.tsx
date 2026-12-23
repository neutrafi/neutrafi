import { Pressable, Text, View } from 'react-native'
import { Meta, accentPill, glass } from '../../components/ui'
import { abSelect } from '../../state/remoteActions'
import { useTheme } from '../../theme/ThemeProvider'
import type { ListenData, RemoteAction, RemoteView } from '../../protocol/types'

export function ListenView({
  view,
  data,
  onAction,
}: {
  view: RemoteView
  data: ListenData
  onAction: (action: RemoteAction) => void
}) {
  const { theme } = useTheme()
  const side = data.side ?? 'a'
  const labels = data.labels ?? {}
  const trialId = data.blind?.trialId
  const trial = data.blind?.trial ?? 0
  const trials = data.blind?.trials ?? 0
  const canCompare = view.actions.includes('ab_select')
  const segment = (value: 'a' | 'b', label: string) => {
    const current = side === value
    return (
      <Pressable
        key={value}
        accessibilityRole="button"
        accessibilityLabel={label}
        accessibilityState={{ selected: current }}
        onPress={() =>
          onAction(abSelect({ surveyId: view.surveyId, revision: view.revision }, value))
        }
        style={({ pressed }) => [
          current ? accentPill(theme, 999) : undefined,
          {
            flex: 1,
            minHeight: 44,
            alignItems: 'center',
            justifyContent: 'center',
            opacity: pressed ? 0.85 : 1,
          },
        ]}
      >
        <Text
          style={{
            color: current ? theme.color.onAccent : theme.color.ink,
            fontSize: 16,
            fontWeight: '600',
          }}
        >
          {label}
        </Text>
      </Pressable>
    )
  }
  return (
    <>
      {trialId ? <Meta>{`Round ${trial} of ${trials}`}</Meta> : null}
      {canCompare ? (
        <View
          style={[
            glass(theme.glass.control, 999),
            { flexDirection: 'row', padding: 4, alignSelf: 'center', minWidth: 200 },
          ]}
        >
          {segment('a', labels.a ?? 'A')}
          {segment('b', labels.b ?? 'B')}
        </View>
      ) : null}
    </>
  )
}
