import { useEffect } from 'react'
import { AccessibilityInfo, Linking, Platform, Pressable, Text } from 'react-native'

import { useTheme } from '../theme/ThemeProvider'
import { Dot, tinted } from './ui'

/** Announce a new message to screen readers on iOS; Android uses the live region. */
export function useAnnouncement(text: string | null): void {
  useEffect(() => {
    if (text && Platform.OS === 'ios') AccessibilityInfo.announceForAccessibility(text)
  }, [text])
}

/** The spoken text of a message that a tap dismisses; not every message ends in a full stop. */
export function dismissLabel(text: string): string {
  return `${text.replace(/\.$/, '')}. Tap to dismiss.`
}

/** Opens this app's page in the system Settings, where access can be turned on (D23). */
export function openAppSettings(): void {
  void Linking.openSettings().catch(() => undefined)
}

/** A dismissable warning line; a status change is announced to screen readers. */
export function Notice({ text, onDismiss }: { text: string; onDismiss: () => void }) {
  const { theme } = useTheme()
  useAnnouncement(text)
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={dismissLabel(text)}
      accessibilityLiveRegion="polite"
      onPress={onDismiss}
      style={[
        tinted(theme, theme.signal.warning, theme.radius.tile),
        { padding: 12, minHeight: 44, flexDirection: 'row', alignItems: 'center', gap: 10 },
      ]}
    >
      <Dot color={theme.signal.warning} />
      <Text style={{ color: theme.color.ink, fontSize: 13, lineHeight: 18, flex: 1 }}>{text}</Text>
    </Pressable>
  )
}
