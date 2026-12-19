import { Pressable, Text, View } from 'react-native'
import { Card, Divider, Eyebrow } from '../../components/ui'
import { removeSpot } from '../../state/remoteActions'
import { useTheme } from '../../theme/ThemeProvider'
import type { RemoteAction, RemoteView, ResultsData } from '../../protocol/types'

export function ResultsView({
  view,
  data,
  onAction,
}: {
  view: RemoteView
  data: ResultsData
  onAction: (action: RemoteAction) => void
}) {
  const { theme } = useTheme()
  const lines = data.lines ?? []
  const spots = (data.spots ?? []).map((item) => ({
    pointId: item.pointId ?? '',
    label: item.label ?? '',
    excluded: item.excluded === true,
  }))
  const canRemove = view.actions.includes('remove_spot')
  return (
    <>
      <Card style={{ gap: 8 }}>
        {lines.map((line, index) => (
          <Text key={`line-${index}`} style={{ color: theme.color.ink, fontSize: 14 }}>
            {line}
          </Text>
        ))}
      </Card>
      <Eyebrow>Spots</Eyebrow>
      <Card style={{ gap: 0 }}>
        {spots.map((spot, index) => (
          <View key={spot.pointId || `spot-${index}`}>
            {index > 0 ? <Divider /> : null}
            <View
              style={{
                flexDirection: 'row',
                alignItems: 'center',
                justifyContent: 'space-between',
                minHeight: 40,
              }}
            >
              <Text
                style={{
                  color: spot.excluded ? theme.color.inkTertiary : theme.color.ink,
                  fontSize: 14,
                  flex: 1,
                }}
              >
                {spot.label}
              </Text>
              {spot.excluded ? (
                <Text style={{ color: theme.color.inkTertiary, fontSize: 14, fontWeight: '600' }}>
                  Left out
                </Text>
              ) : canRemove ? (
                <Pressable
                  accessibilityRole="button"
                  accessibilityLabel={`Remove ${spot.label}`}
                  hitSlop={6}
                  style={{ minHeight: 44, justifyContent: 'center' }}
                  onPress={() =>
                    onAction(
                      removeSpot(
                        { surveyId: view.surveyId, revision: view.revision },
                        spot.pointId,
                      ),
                    )
                  }
                >
                  <Text style={{ color: theme.color.accentInk, fontSize: 14, fontWeight: '600' }}>
                    Remove
                  </Text>
                </Pressable>
              ) : null}
            </View>
          </View>
        ))}
      </Card>
    </>
  )
}
