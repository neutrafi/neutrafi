import React from 'react';
import {
  Pressable,
  ScrollView,
  StyleSheet,
  Text,
  View,
  type StyleProp,
  type TextStyle,
  type ViewStyle,
} from 'react-native';

import { useTheme } from '../theme/ThemeProvider';

export function Screen({
  children,
  scroll = true,
  contentStyle,
}: {
  children: React.ReactNode;
  scroll?: boolean;
  contentStyle?: StyleProp<ViewStyle>;
}) {
  const { theme } = useTheme();
  if (!scroll) {
    return <View style={[uiStyles.screen, { backgroundColor: theme.color.base, padding: 24 }, contentStyle]}>{children}</View>;
  }
  return (
    <ScrollView
      style={{ backgroundColor: theme.color.base }}
      contentContainerStyle={[uiStyles.screen, { padding: 24 }, contentStyle]}
      keyboardShouldPersistTaps="handled"
      showsVerticalScrollIndicator={false}
    >
      {children}
    </ScrollView>
  );
}

export function Title({
  children,
  style,
}: {
  children: React.ReactNode;
  style?: StyleProp<TextStyle>;
}) {
  const { theme } = useTheme();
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
  );
}

export function SectionTitle({ children }: { children: React.ReactNode }) {
  const { theme } = useTheme();
  return (
    <Text style={{ color: theme.color.ink, fontFamily: theme.font.sans, fontSize: theme.type.section, fontWeight: '600' }}>
      {children}
    </Text>
  );
}

export function Body({
  children,
  muted = false,
  style,
}: {
  children: React.ReactNode;
  muted?: boolean;
  style?: StyleProp<TextStyle>;
}) {
  const { theme } = useTheme();
  return (
    <Text
      style={[
        {
          color: muted ? theme.color.inkSecondary : theme.color.ink,
          fontFamily: theme.font.sans,
          fontSize: theme.type.body,
          lineHeight: 19,
        },
        style,
      ]}
    >
      {children}
    </Text>
  );
}

export function Meta({ children, style }: { children: React.ReactNode; style?: StyleProp<TextStyle> }) {
  const { theme } = useTheme();
  return (
    <Text
      style={[
        {
          color: theme.color.inkTertiary,
          fontFamily: theme.font.mono,
          fontSize: theme.type.meta,
          lineHeight: 15,
          letterSpacing: 0.2,
        },
        style,
      ]}
    >
      {children}
    </Text>
  );
}

export function Eyebrow({ children }: { children: React.ReactNode }) {
  const { theme } = useTheme();
  return (
    <Text
      style={{
        color: theme.color.inkTertiary,
        fontFamily: theme.font.mono,
        fontSize: theme.type.overline,
        fontWeight: '600',
        letterSpacing: 0.8,
        textTransform: 'uppercase',
      }}
    >
      {children}
    </Text>
  );
}

export function Card({
  children,
  style,
  tone = 'raised',
}: {
  children: React.ReactNode;
  style?: StyleProp<ViewStyle>;
  tone?: 'raised' | 'warning' | 'live' | 'measuring' | 'sunken';
}) {
  const { theme } = useTheme();
  const background =
    tone === 'warning'
      ? theme.color.warningSurface
      : tone === 'live'
        ? theme.color.liveSurface
        : tone === 'measuring'
          ? theme.color.measuringSurface
          : tone === 'sunken'
            ? theme.color.sunken
            : theme.color.raised;
  return (
    <View
      style={[
        {
          backgroundColor: background,
          borderColor: theme.color.border,
          borderWidth: 1,
          borderRadius: theme.radius.card,
          padding: 16,
        },
        style,
      ]}
    >
      {children}
    </View>
  );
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
  label: string;
  onPress?: () => void;
  variant?: 'primary' | 'secondary' | 'ghost' | 'danger';
  disabled?: boolean;
  height?: number;
  style?: StyleProp<ViewStyle>;
  testID?: string;
}) {
  const { theme } = useTheme();
  const background =
    variant === 'primary'
      ? theme.color.accent
      : variant === 'danger'
        ? theme.color.danger
        : variant === 'secondary'
          ? theme.color.sunken
          : 'transparent';
  const foreground =
    variant === 'primary'
      ? theme.color.onAction
      : variant === 'danger'
        ? '#FFF7F6'
        : theme.color.ink;
  return (
    <Pressable
      testID={testID}
      accessibilityRole="button"
      accessibilityLabel={label}
      accessibilityState={{ disabled }}
      disabled={disabled}
      onPress={onPress}
      style={({ pressed }) => [
        {
          minHeight: height,
          borderRadius: theme.radius.control,
          alignItems: 'center',
          justifyContent: 'center',
          paddingHorizontal: 16,
          backgroundColor: pressed && variant === 'primary' ? theme.color.accentPressed : background,
          opacity: disabled ? 0.45 : 1,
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
  );
}

export function Toggle({
  value,
  onChange,
  label,
}: {
  value: boolean;
  onChange: (next: boolean) => void;
  label: string;
}) {
  const { theme } = useTheme();
  return (
    <Pressable
      accessibilityRole="switch"
      accessibilityLabel={label}
      accessibilityState={{ checked: value }}
      onPress={() => onChange(!value)}
      style={{
        width: 52,
        height: 32,
        borderRadius: 16,
        padding: 2,
        backgroundColor: value ? theme.color.accent : theme.color.track,
        justifyContent: 'center',
      }}
    >
      <View
        style={{
          width: 28,
          height: 28,
          borderRadius: 14,
          backgroundColor: value ? theme.color.onAction : theme.color.raised,
          borderWidth: value ? 0 : 1,
          borderColor: theme.color.border,
          transform: [{ translateX: value ? 20 : 0 }],
          shadowColor: '#000000',
          shadowOpacity: 0.16,
          shadowRadius: 2,
          shadowOffset: { width: 0, height: 1 },
          elevation: 2,
        }}
      />
    </Pressable>
  );
}

export function StatusBadge({
  label,
  tone = 'live',
}: {
  label: string;
  tone?: 'live' | 'warning' | 'neutral' | 'measuring';
}) {
  const { theme } = useTheme();
  const color =
    tone === 'warning'
      ? theme.color.warning
      : tone === 'measuring'
        ? theme.color.measuring
        : tone === 'neutral'
          ? theme.color.inkTertiary
          : theme.color.live;
  const surface =
    tone === 'warning'
      ? theme.color.warningSurface
      : tone === 'measuring'
        ? theme.color.measuringSurface
        : tone === 'neutral'
          ? theme.color.sunken
          : theme.color.liveSurface;
  return (
    <View
      style={{
        flexDirection: 'row',
        alignItems: 'center',
        gap: 6,
        backgroundColor: surface,
        borderRadius: theme.radius.full,
        paddingHorizontal: 10,
        minHeight: 26,
      }}
    >
      <View style={{ width: 6, height: 6, borderRadius: 3, backgroundColor: color }} />
      <Text style={{ color, fontFamily: theme.font.sans, fontSize: 11, fontWeight: '600' }}>{label}</Text>
    </View>
  );
}

export function MetricCard({
  label,
  value,
  note,
  tone,
  style,
}: {
  label: string;
  value: string;
  note?: string;
  tone?: string;
  style?: StyleProp<ViewStyle>;
}) {
  const { theme } = useTheme();
  return (
    <View
      style={[
        {
          flex: 1,
          borderWidth: 1,
          borderColor: theme.color.border,
          borderRadius: theme.radius.card,
          backgroundColor: theme.color.raised,
          padding: 12,
          minHeight: 64,
        },
        style,
      ]}
    >
      <Eyebrow>{label}</Eyebrow>
      <Text
        numberOfLines={1}
        style={{
          color: tone ?? theme.color.ink,
          fontFamily: theme.font.mono,
          fontSize: 15,
          marginTop: 6,
        }}
      >
        {value}
      </Text>
      {note ? (
        <Text style={{ color: theme.color.inkTertiary, fontFamily: theme.font.mono, fontSize: 8, marginTop: 2 }}>
          {note}
        </Text>
      ) : null}
    </View>
  );
}

export function WarningCard({
  title,
  children,
  style,
}: {
  title: string;
  children: React.ReactNode;
  style?: StyleProp<ViewStyle>;
}) {
  const { theme } = useTheme();
  return (
    <View
      style={[
        {
          backgroundColor: theme.color.warningSurface,
          borderWidth: 1,
          borderColor: theme.color.border,
          borderRadius: theme.radius.card,
          padding: 14,
          gap: 8,
        },
        style,
      ]}
    >
      <Text style={{ color: theme.color.ink, fontFamily: theme.font.sans, fontSize: 13, fontWeight: '600' }}>
        {title}
      </Text>
      <Body muted>{children}</Body>
    </View>
  );
}

export function Divider() {
  const { theme } = useTheme();
  return <View style={{ height: 1, backgroundColor: theme.color.borderSubtle }} />;
}

export const uiStyles = StyleSheet.create({
  screen: {
    flexGrow: 1,
    gap: 16,
    paddingBottom: 32,
  },
  row: {
    flexDirection: 'row',
    alignItems: 'center',
  },
});

