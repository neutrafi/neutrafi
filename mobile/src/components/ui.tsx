import React from 'react'
import {
  Pressable,
  ScrollView,
  StyleSheet,
  Text,
  View,
  type StyleProp,
  type TextStyle,
  type ViewStyle,
} from 'react-native'

import { useTheme } from '../theme/ThemeProvider'
import { alpha, type GlassLayer, type Theme } from '../theme/tokens'

/** Glass surface: gradient fill, rim bright on top and fading down, layered shadow. */
export function glass(layer: GlassLayer, radius: number): ViewStyle {
  return {
    borderRadius: radius,
    borderWidth: 1,
    borderTopColor: layer.rim[0],
    borderLeftColor: layer.rim[1],
    borderRightColor: layer.rim[1],
    borderBottomColor: layer.rim[2],
    backgroundColor: layer.color,
    backgroundImage: layer.fill,
    boxShadow: layer.shadow,
  }
}

/** One rim colour on every side; per-side colours from glass() would otherwise win. */
export function rimColor(color: string): ViewStyle {
  return {
    borderTopColor: color,
    borderLeftColor: color,
    borderRightColor: color,
    borderBottomColor: color,
  }
}

/** Status-tinted glass (warning strip, live note, muted button). */
export function tinted(theme: Theme, color: string, radius: number): ViewStyle {
  const [top, bottom, rim] = theme.tint
  return {
    borderRadius: radius,
    borderWidth: 1,
    borderColor: alpha(color, rim),
    backgroundImage: `linear-gradient(180deg, ${alpha(color, top)}, ${alpha(color, bottom)})`,
    boxShadow: `inset 0px 1px 0px ${alpha(theme.color.highlight, theme.mode === 'dark' ? 0.12 : 0.5)}`,
  }
}

/** Lit accent pill: primary button, active tab, switch on. */
export function accentPill(theme: Theme, radius: number): ViewStyle {
  return {
    borderRadius: radius,
    backgroundImage: theme.glass.accentFill,
    boxShadow: theme.glass.accentShadow,
  }
}

/** Recessed track or well. */
export function well(theme: Theme, radius: number): ViewStyle {
  return {
    borderRadius: radius,
    backgroundColor: theme.glass.well.color,
    boxShadow: theme.glass.well.shadow,
  }
}

/** App backdrop behind every screen and modal. */
export function backdrop(theme: Theme): ViewStyle {
  return { backgroundColor: theme.color.base, backgroundImage: theme.glass.backdrop }
}

/** Status dot with a soft glow. */
export function Dot({
  color,
  size = 7,
  testID,
}: {
  color: string
  size?: number
  testID?: string
}) {
  const { theme } = useTheme()
  return (
    <View
      testID={testID}
      style={{
        width: size,
        height: size,
        borderRadius: size / 2,
        backgroundColor: color,
        boxShadow: `0px 0px 6px ${alpha(color, 0.9 * theme.glowK)}`,
      }}
    />
  )
}

export function Screen({
  children,
  scroll = true,
  contentStyle,
}: {
  children: React.ReactNode
  scroll?: boolean
  contentStyle?: StyleProp<ViewStyle>
}) {
  if (!scroll) {
    return <View style={[uiStyles.screen, uiStyles.pad, contentStyle]}>{children}</View>
  }
  return (
    <ScrollView
      contentContainerStyle={[uiStyles.screen, uiStyles.pad, contentStyle]}
      keyboardShouldPersistTaps="handled"
      showsVerticalScrollIndicator={false}
    >
      {children}
    </ScrollView>
  )
}

export function Title({
  children,
  style,
}: {
  children: React.ReactNode
  style?: StyleProp<TextStyle>
}) {
  const { theme } = useTheme()
  return (
    <Text
      style={[
        {
          color: theme.color.ink,
          fontFamily: theme.font.sans,
          fontSize: theme.type.display,
          lineHeight: 36,
          fontWeight: '600',
          letterSpacing: -0.6,
        },
        style,
      ]}
    >
      {children}
    </Text>
  )
}

export function SectionTitle({ children }: { children: React.ReactNode }) {
  const { theme } = useTheme()
  return (
    <Text
      style={{
        color: theme.color.ink,
        fontFamily: theme.font.sans,
        fontSize: theme.type.section,
        lineHeight: 22,
        fontWeight: '600',
      }}
    >
      {children}
    </Text>
  )
}

export function Body({
  children,
  muted = false,
  live = false,
  style,
}: {
  children: React.ReactNode
  muted?: boolean
  /** Android reads the text when it appears or changes. */
  live?: boolean
  style?: StyleProp<TextStyle>
}) {
  const { theme } = useTheme()
  return (
    <Text
      accessibilityLiveRegion={live ? 'polite' : undefined}
      style={[
        {
          color: muted ? theme.color.inkSecondary : theme.color.ink,
          fontFamily: theme.font.sans,
          fontSize: theme.type.body,
          lineHeight: 20,
        },
        style,
      ]}
    >
      {children}
    </Text>
  )
}

export function Meta({
  children,
  style,
  numberOfLines,
}: {
  children: React.ReactNode
  style?: StyleProp<TextStyle>
  numberOfLines?: number
}) {
  const { theme } = useTheme()
  return (
    <Text
      numberOfLines={numberOfLines}
      style={[
        {
          color: theme.color.inkTertiary,
          fontFamily: theme.font.sans,
          fontSize: theme.type.meta,
          lineHeight: 17,
          fontVariant: ['tabular-nums'],
        },
        style,
      ]}
    >
      {children}
    </Text>
  )
}

export function Eyebrow({ children }: { children: React.ReactNode }) {
  const { theme } = useTheme()
  return (
    <Text
      style={{
        color: theme.color.inkTertiary,
        fontFamily: theme.font.sans,
        fontSize: theme.type.eyebrow,
        fontWeight: '700',
        letterSpacing: 0.8,
        textTransform: 'uppercase',
      }}
    >
      {children}
    </Text>
  )
}

export function Card({
  children,
  style,
  tone = 'glass',
}: {
  children: React.ReactNode
  style?: StyleProp<ViewStyle>
  tone?: 'glass' | 'warning' | 'live'
}) {
  const { theme } = useTheme()
  const surface =
    tone === 'warning'
      ? tinted(theme, theme.signal.warning, theme.radius.card)
      : tone === 'live'
        ? tinted(theme, theme.signal.live, theme.radius.card)
        : glass(theme.glass.card, theme.radius.card)
  return <View style={[surface, { padding: 16 }, style]}>{children}</View>
}

export function Button({
  label,
  onPress,
  variant = 'primary',
  disabled = false,
  height = 48,
  style,
  testID,
}: {
  label: string
  onPress?: () => void
  variant?: 'primary' | 'secondary' | 'ghost' | 'danger'
  disabled?: boolean
  height?: number
  style?: StyleProp<ViewStyle>
  testID?: string
}) {
  const { theme } = useTheme()
  const radius = height / 2
  const surface =
    variant === 'primary'
      ? accentPill(theme, radius)
      : variant === 'danger'
        ? tinted(theme, theme.signal.danger, radius)
        : variant === 'secondary'
          ? glass(theme.glass.control, radius)
          : { borderRadius: radius }
  const foreground =
    variant === 'primary'
      ? theme.color.onAccent
      : variant === 'danger'
        ? theme.color.danger
        : variant === 'ghost'
          ? theme.color.accentInk
          : theme.color.ink
  return (
    <Pressable
      testID={testID}
      accessibilityRole="button"
      accessibilityLabel={label}
      accessibilityState={{ disabled }}
      disabled={disabled}
      onPress={onPress}
      style={({ pressed }) => [
        surface,
        {
          minHeight: height,
          alignItems: 'center',
          justifyContent: 'center',
          paddingHorizontal: 18,
          opacity: disabled ? 0.45 : pressed ? 0.8 : 1,
        },
        style,
      ]}
    >
      <Text
        style={{
          color: foreground,
          fontFamily: theme.font.sans,
          fontSize: theme.type.label,
          fontWeight: '600',
        }}
      >
        {label}
      </Text>
    </Pressable>
  )
}

export function Toggle({
  value,
  onChange,
  label,
  disabled = false,
}: {
  value: boolean
  onChange: (next: boolean) => void
  label: string
  disabled?: boolean
}) {
  const { theme } = useTheme()
  return (
    <Pressable
      accessibilityRole="switch"
      accessibilityLabel={label}
      accessibilityState={{ checked: value, disabled }}
      disabled={disabled}
      onPress={() => onChange(!value)}
      hitSlop={6}
      style={[
        value
          ? {
              backgroundImage: theme.glass.accentFill,
              boxShadow: `0px 2px 12px ${alpha(theme.color.accent, 0.45 * theme.glowK)}, inset 0px 1px 2px ${alpha(theme.color.shadow, 0.2)}`,
            }
          : {
              backgroundColor: alpha(theme.color.ink, theme.mode === 'dark' ? 0.25 : 0.14),
              boxShadow: theme.glass.well.shadow,
            },
        {
          width: 52,
          height: 32,
          borderRadius: 16,
          padding: 2,
          justifyContent: 'center',
          opacity: disabled ? 0.45 : 1,
        },
      ]}
    >
      <View
        style={{
          width: 28,
          height: 28,
          borderRadius: 14,
          backgroundImage: value ? theme.glass.thumbOn : theme.glass.thumb,
          boxShadow: theme.glass.thumbShadow,
          transform: [{ translateX: value ? 20 : 0 }],
        }}
      />
    </Pressable>
  )
}

export function StatusBadge({
  label,
  tone = 'live',
}: {
  label: string
  tone?: 'live' | 'warning' | 'neutral'
}) {
  const { theme } = useTheme()
  const color =
    tone === 'warning'
      ? theme.signal.warning
      : tone === 'neutral'
        ? theme.color.inkTertiary
        : theme.signal.live
  const dark = theme.mode === 'dark'
  return (
    <View
      style={{
        flexDirection: 'row',
        alignItems: 'center',
        gap: 7,
        backgroundColor: alpha(color, dark ? 0.18 : 0.12),
        borderWidth: 1,
        borderColor: alpha(color, dark ? 0.3 : 0.22),
        borderRadius: theme.radius.full,
        paddingLeft: 9,
        paddingRight: 11,
        minHeight: 28,
      }}
    >
      <Dot color={color} />
      <Text
        style={{
          color: theme.color.ink,
          fontFamily: theme.font.sans,
          fontSize: 12,
          fontWeight: '600',
        }}
      >
        {label}
      </Text>
    </View>
  )
}

/** Level bar: green to yellow (to red when hot), or the accent gradient for progress. */
export function Meter({
  value,
  accent = false,
  height = 6,
}: {
  value: number
  accent?: boolean
  height?: number
}) {
  const { theme } = useTheme()
  const frac = Math.min(1, Math.max(0, value))
  const { live, warning, danger } = theme.signal
  const hot = !accent && frac > 0.9
  const end = accent ? theme.color.accent : hot ? danger : warning
  const fill = accent
    ? `linear-gradient(90deg, ${theme.color.accent2}, ${theme.color.accent})`
    : hot
      ? `linear-gradient(90deg, ${live}, ${warning}, ${danger})`
      : `linear-gradient(90deg, ${live}, ${live}, ${warning})`
  return (
    <View style={[well(theme, height / 2), { height, backgroundColor: theme.color.track }]}>
      <View
        style={{
          width: `${frac * 100}%`,
          minWidth: frac > 0 ? height : 0,
          height,
          borderRadius: height / 2,
          backgroundImage: fill,
          boxShadow: `0px 0px 10px ${alpha(end, 0.55 * theme.glowK)}, inset 0px 1px 0px ${alpha(theme.color.highlight, 0.35)}`,
        }}
      />
    </View>
  )
}

export function MetricCard({
  label,
  value,
  note,
  tone,
  level,
  style,
  onPress,
  disabled = false,
  accessibilityLabel,
}: {
  label: string
  value: string
  note?: string
  tone?: string
  /** 0..1: draws a level meter under the value. */
  level?: number
  style?: StyleProp<ViewStyle>
  onPress?: () => void
  disabled?: boolean
  accessibilityLabel?: string
}) {
  const { theme } = useTheme()
  const surface = [
    glass(theme.glass.card, theme.radius.tile),
    { flex: 1, padding: 12, minHeight: 72, gap: 4 },
    style,
  ]
  const content = (
    <>
      <Eyebrow>{label}</Eyebrow>
      <Text
        numberOfLines={1}
        ellipsizeMode="tail"
        style={{
          color: tone ?? theme.color.ink,
          fontFamily: theme.font.sans,
          fontSize: theme.type.data,
          fontWeight: '600',
          fontVariant: ['tabular-nums'],
        }}
      >
        {value}
      </Text>
      {level !== undefined ? <Meter value={level} height={5} /> : null}
      {note ? <Meta style={{ fontSize: 11, lineHeight: 14 }}>{note}</Meta> : null}
    </>
  )
  if (onPress) {
    return (
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={accessibilityLabel ?? `${label} ${value}`}
        accessibilityState={{ disabled }}
        disabled={disabled}
        onPress={disabled ? undefined : onPress}
        style={({ pressed }) => [surface, { opacity: disabled ? 0.45 : pressed ? 0.85 : 1 }]}
      >
        {content}
      </Pressable>
    )
  }
  return <View style={surface}>{content}</View>
}

export function WarningCard({
  title,
  children,
  style,
}: {
  title: string
  children: React.ReactNode
  style?: StyleProp<ViewStyle>
}) {
  const { theme } = useTheme()
  return (
    <View
      style={[
        tinted(theme, theme.signal.warning, theme.radius.card),
        { padding: 14, gap: 6 },
        style,
      ]}
    >
      <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8 }}>
        <Dot color={theme.signal.warning} />
        <Text
          style={{
            color: theme.color.ink,
            fontFamily: theme.font.sans,
            fontSize: 14,
            fontWeight: '600',
            flex: 1,
          }}
        >
          {title}
        </Text>
      </View>
      <Body muted style={{ fontSize: 13, lineHeight: 19 }}>
        {children}
      </Body>
    </View>
  )
}

export function Divider() {
  const { theme } = useTheme()
  return <View style={{ height: 1, backgroundColor: theme.color.hairline }} />
}

const uiStyles = StyleSheet.create({
  screen: {
    flexGrow: 1,
    gap: 16,
  },
  // Bottom padding clears the floating tab bar.
  pad: {
    paddingHorizontal: 20,
    paddingTop: 12,
    paddingBottom: 120,
  },
  row: {
    flexDirection: 'row',
    alignItems: 'center',
  },
})
