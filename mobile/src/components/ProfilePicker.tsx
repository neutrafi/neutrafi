import React from 'react';
import { Modal, Pressable, StyleSheet, Text, View } from 'react-native';

import { useTheme } from '../theme/ThemeProvider';
import type { ProfileSummary } from '../protocol/types';
import { Body, Meta, SectionTitle } from './ui';

export function ProfilePicker({
  visible,
  profiles,
  activeProfileId,
  onSelect,
  onClose,
}: {
  visible: boolean;
  profiles: ProfileSummary[];
  activeProfileId?: string;
  onSelect: (profileId: string) => void;
  onClose: () => void;
}) {
  const { theme } = useTheme();
  return (
    <Modal visible={visible} transparent animationType="fade" onRequestClose={onClose}>
      <Pressable style={[styles.scrim, { backgroundColor: '#00000066' }]} onPress={onClose}>
        <Pressable
          style={[styles.sheet, { backgroundColor: theme.color.raised, borderColor: theme.color.border }]}
          onPress={(event) => event.stopPropagation()}
        >
          <View style={{ width: 38, height: 4, borderRadius: 2, backgroundColor: theme.color.border, alignSelf: 'center', marginBottom: 14 }} />
          <SectionTitle>Profile</SectionTitle>
          <Meta style={{ marginTop: 4, marginBottom: 10 }}>Switches output, correction and target together.</Meta>
          {profiles.map((profile) => {
            const active = profile.id === activeProfileId;
            return (
              <Pressable
                key={profile.id}
                accessibilityRole="button"
                accessibilityLabel={`Use profile ${profile.name}`}
                accessibilityState={{ selected: active }}
                onPress={() => {
                  onSelect(profile.id);
                  onClose();
                }}
                style={{
                  minHeight: 52,
                  borderRadius: theme.radius.control,
                  paddingHorizontal: 12,
                  flexDirection: 'row',
                  alignItems: 'center',
                  gap: 10,
                  backgroundColor: active ? theme.color.accentSubtle : 'transparent',
                }}
              >
                <View style={{ width: 8, height: 8, borderRadius: 4, backgroundColor: active ? theme.color.accent : theme.color.border }} />
                <View style={{ flex: 1 }}>
                  <Body style={{ fontWeight: '500' }}>{profile.name}</Body>
                  <Meta>{profile.kind === 'speaker' ? 'Speaker & room' : profile.kind === 'headphone' ? 'Headphone' : 'No correction'}</Meta>
                </View>
                {active ? <Meta style={{ color: theme.color.accent }}>ACTIVE</Meta> : null}
              </Pressable>
            );
          })}
          <Pressable onPress={onClose} style={{ minHeight: 44, alignItems: 'center', justifyContent: 'center', marginTop: 8 }}>
            <Text style={{ color: theme.color.accent, fontWeight: '600', fontSize: 13 }}>Cancel</Text>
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
    borderTopLeftRadius: 22,
    borderTopRightRadius: 22,
    borderWidth: 1,
    padding: 20,
    paddingBottom: 34,
  },
});
