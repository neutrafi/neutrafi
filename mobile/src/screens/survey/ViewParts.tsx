import type { ReactNode } from 'react'
import { Pressable, Text, View } from 'react-native'
import { Body, Title, glass, tinted } from '../../components/ui'
import { useTheme } from '../../theme/ThemeProvider'

export function ViewHead({
  title,
  bodyText,
  mark,
}: {
  title: string
  bodyText?: string
  /** A sign above the title; the text is centred under it. */
  mark?: ReactNode
}) {
  const center = mark !== undefined
  const { theme } = useTheme()
  return (
    <>
      <Title>Calibrate</Title>
      {mark}
      <Text
        style={{
          color: theme.color.ink,
          fontSize: 22,
          lineHeight: 28,
          fontWeight: '600',
          textAlign: center ? 'center' : 'left',
        }}
      >
        {title}
      </Text>
      {bodyText ? (
        <Body muted style={center ? { textAlign: 'center' } : undefined}>
          {bodyText}
        </Body>
      ) : null}
    </>
  )
}

export function ViewMark({ glyph, color, ink }: { glyph: string; color: string; ink: string }) {
  const { theme } = useTheme()
  return (
    <View
      style={[
        tinted(theme, color, 32),
        {
          width: 64,
          height: 64,
          alignItems: 'center',
          justifyContent: 'center',
          alignSelf: 'center',
        },
      ]}
    >
      <Text style={{ color: ink, fontSize: 30, fontWeight: '600' }}>{glyph}</Text>
    </View>
  )
}

export function ChoiceCard({
  title,
  description,
  selected,
  disabled,
  onPress,
}: {
  title: string
  description: string
  selected: boolean
  disabled: boolean
  onPress: () => void
}) {
  const { theme } = useTheme()
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={title}
      accessibilityState={{ selected, disabled }}
      disabled={disabled}
      onPress={onPress}
      style={({ pressed }) => [
        selected
          ? [
              tinted(theme, theme.color.accent, theme.radius.card),
              { borderWidth: 1.5, borderColor: theme.color.accent },
            ]
          : glass(theme.glass.control, theme.radius.card),
        { padding: 16, gap: 6, opacity: disabled ? 0.6 : pressed ? 0.85 : 1 },
      ]}
    >
      <View
        style={{
          flexDirection: 'row',
          alignItems: 'center',
          justifyContent: 'space-between',
          gap: 8,
        }}
      >
        <Text style={{ color: theme.color.ink, fontSize: 16, fontWeight: '600', flex: 1 }}>
          {title}
        </Text>
        {selected ? (
          <Text style={{ color: theme.color.accentInk, fontSize: 15, fontWeight: '600' }}>✓</Text>
        ) : null}
      </View>
      <Body muted style={{ fontSize: 13, lineHeight: 18 }}>
        {description}
      </Body>
    </Pressable>
  )
}
