import React from 'react';
import { Modal, Pressable, StyleSheet, Text, View } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';

import { useTheme } from '../theme/ThemeProvider';
import type { ProfileSummary } from '../protocol/types';
import { alpha } from '../theme/tokens';
import { Body, Dot, glass, Meta, rimColor, SectionTitle } from './ui';

export function ProfilePicker({
  visible,
  profiles,
  activeProfileId,
  onSelect,
  onClose,
  disabled = false,
}: {
  visible: boolean;
  profiles: ProfileSummary[];
  activeProfileId?: string;
  onSelect: (profileId: string) => void;
  onClose: () => void;
  disabled?: boolean;
}) {
  const { theme } = useTheme();
  const insets = useSafeAreaInsets();
  return (
    <Modal visible={visible} transparent animationType="fade" onRequestClose={onClose}>
      <Pressable style={[styles.scrim, { backgroundColor: theme.color.scrim }]} onPress={onClose}>
        <Pressable
          style={[glass(theme.glass.bar, theme.radius.sheet), styles.sheet, { marginBottom: Math.max(insets.bottom, 8) }]}
          onPress={(event) => event.stopPropagation()}
        >
          <View style={{ width: 38, height: 5, borderRadius: 2.5, backgroundColor: theme.color.borderStrong, alignSelf: 'center', marginBottom: 14 }} />
          <SectionTitle>Profile</SectionTitle>
          <Meta style={{ marginTop: 4, marginBottom: 10 }}>Switches output, correction and target together.</Meta>
          {profiles.map((profile) => {
            const active = profile.id === activeProfileId;
            return (
              <Pressable
                key={profile.id}
                accessibilityRole="button"
                accessibilityLabel={`Use profile ${profile.name}`}
                accessibilityState={{ selected: active, disabled }}
                disabled={disabled}
                onPress={() => {
                  if (disabled) return;
                  onSelect(profile.id);
                  onClose();
                }}
                style={[
                  {
                    minHeight: 56,
                    paddingHorizontal: 14,
                    flexDirection: 'row',
                    alignItems: 'center',
                    gap: 12,
                    marginTop: 6,
                    opacity: disabled ? 0.45 : 1,
                  },
                  active
                    ? [glass(theme.glass.control, theme.radius.full), rimColor(theme.color.accent), { boxShadow: `${theme.glass.control.shadow}, 0px 4px 18px ${alpha(theme.color.accent, 0.22 * theme.glowK)}` }]
                    : { borderRadius: theme.radius.full },
                ]}
              >
                <Dot color={active ? theme.color.accent : theme.color.border} size={8} />
                <View style={{ flex: 1 }}>
                  <Body style={{ fontWeight: '500' }}>{profile.name}</Body>
                  <Meta>{profile.kind === 'speaker' ? 'Speaker & room' : profile.kind === 'headphone' ? 'Headphone' : 'No correction'}</Meta>
                </View>
                {active ? <Meta style={{ color: theme.color.accentInk, fontWeight: '600' }}>Active</Meta> : null}
              </Pressable>
            );
          })}
          <Pressable
            onPress={onClose}
            style={[glass(theme.glass.control, theme.radius.full), { minHeight: 48, alignItems: 'center', justifyContent: 'center', marginTop: 14 }]}
          >
            <Text style={{ color: theme.color.ink, fontWeight: '600', fontSize: 15 }}>Cancel</Text>
          </Pressable>
        </Pressable>
      </Pressable>
    </Modal>
  );
}

const styles = StyleSheet.create({
  scrim: {
    flex: 1,
    justifyContent: 'flex-end',
  },
  sheet: {
    margin: 8,
    padding: 20,
    paddingBottom: 24,
  },
});
