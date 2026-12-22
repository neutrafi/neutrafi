import { Text, View } from 'react-native'
import { Body, Dot, Meta, tinted } from '../../components/ui'
import { useTheme } from '../../theme/ThemeProvider'
import type { LevelsData } from '../../protocol/types'
import { signed } from './format'

export function LevelsView({ data }: { data: LevelsData }) {
  const { theme } = useTheme()
  const prompt = data.prompt ?? ''
  const bodyText = data.body
  const hasMeter = data.meter !== undefined
  const levelDb = data.meter?.levelDb ?? 0
  const tone = data.meter?.tone ?? 'good'
  const toneColor =
    tone === 'bad'
      ? theme.signal.danger
      : tone === 'warn'
        ? theme.signal.warning
        : theme.signal.live
  // Amber until a test says the level is good.
  const cardColor = hasMeter ? toneColor : theme.signal.warning
  return (
    <View
      style={[tinted(theme, cardColor, theme.radius.card), { padding: 16, gap: 10 }]}
    >
      <View style={{ flexDirection: 'row', alignItems: 'center', gap: 10 }}>
        <Dot color={cardColor} />
        <Text
          style={{
            color: theme.color.ink,
            fontSize: 17,
            lineHeight: 22,
            fontWeight: '600',
            flex: 1,
          }}
        >
          {prompt}
        </Text>
      </View>
      {bodyText ? (
        <Body muted style={{ fontSize: 13, lineHeight: 19 }}>
          {bodyText}
        </Body>
      ) : null}
      {hasMeter ? (
        <View style={{ gap: 6, marginTop: 8 }}>
          <View style={{ flexDirection: 'row', justifyContent: 'space-between' }}>
            <Meta>Mic level</Meta>
            <Text
              style={{ color: toneColor, fontSize: 12, fontWeight: '600' }}
            >{`${signed(Math.round(levelDb))} dBFS`}</Text>
          </View>
          <View style={{ backgroundColor: theme.color.track, borderRadius: 4, height: 8 }}>
            <View
              style={{
                backgroundColor: toneColor,
                borderRadius: 4,
                height: 8,
                width: `${Math.min(100, Math.max(0, ((levelDb + 60) / 60) * 100))}%`,
              }}
            />
          </View>
        </View>
      ) : null}
    </View>
  )
}
