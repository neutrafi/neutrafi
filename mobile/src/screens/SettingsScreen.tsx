import React, { useState } from 'react';
import { Alert, Modal, Pressable, ScrollView, Text, View } from 'react-native';

import { Button, Card, Divider, Eyebrow, Meta, Screen, SectionTitle, StatusBadge, Title } from '../components/ui';
import { PROTOCOL_VERSION } from '../protocol/types';
import { useApp } from '../state/AppState';
import { useTheme } from '../theme/ThemeProvider';

const APP_VERSION = '1.0.0';

export function SettingsScreen() {
  const { theme } = useTheme();
  const { desktopName, connection, openPair, forget, snapshot } = useApp();
  const [licencesOpen, setLicencesOpen] = useState(false);
  const [protocolOpen, setProtocolOpen] = useState(false);

  return (
    <Screen>
      <View style={{ gap: 4 }}>
        <Title>Settings</Title>
        <Meta>Companion app · local only</Meta>
      </View>

      <Card style={{ gap: 12 }}>
        <View style={{ flexDirection: 'row', alignItems: 'center', gap: 12 }}>
          <View style={{ width: 44, height: 44, borderRadius: 13, backgroundColor: theme.color.accentSubtle, alignItems: 'center', justifyContent: 'center' }}>
            <View style={{ width: 18, height: 18, borderRadius: 9, borderWidth: 3, borderColor: theme.color.accent }} />
          </View>
          <View style={{ flex: 1 }}>
            <SectionTitle>Neutrafi Remote</SectionTitle>
            <Meta style={{ marginTop: 3 }}>{APP_VERSION} · separate companion client</Meta>
          </View>
          <Meta>iOS · Android</Meta>
        </View>
        <Divider />
        <View style={{ gap: 4 }}>
          <Eyebrow>Paired desktop</Eyebrow>
          <View style={{ flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between' }}>
            <Text style={{ color: theme.color.ink, fontSize: 13, fontWeight: '500' }}>{desktopName}</Text>
            <StatusBadge label={connection === 'connected' ? 'Connected' : 'Offline'} tone={connection === 'connected' ? 'live' : 'neutral'} />
          </View>
          <Meta>{snapshot?.output?.name ?? 'No output'} · local protocol v{PROTOCOL_VERSION}</Meta>
        </View>
        <View style={{ flexDirection: 'row', gap: 8 }}>
          <Button label="Reconnect" variant="secondary" height={44} onPress={openPair} style={{ flex: 1 }} />
          <Button
            label="Forget"
            variant="secondary"
            height={44}
            onPress={() =>
              Alert.alert('Forget this Mac?', 'The pairing token and certificate pin will be deleted from this phone.', [
                { text: 'Cancel', style: 'cancel' },
                { text: 'Forget', style: 'destructive', onPress: () => void forget() },
              ])
            }
            style={{ flex: 1 }}
          />
        </View>
      </Card>

      <Card style={{ gap: 8 }}>
        <Eyebrow>Licence</Eyebrow>
        <SectionTitle>MIT / Apache-2.0</SectionTitle>
        <Text style={{ color: theme.color.inkSecondary, fontSize: 11.5, lineHeight: 17 }}>
          The companion is a separate MIT/Apache-2.0 client. It links no GPL DSP code; the desktop app stays AGPL-3.0-only. Design token values are reused from the
          Neutrafi design system.
        </Text>
        <Pressable onPress={() => setLicencesOpen(true)} style={{ minHeight: 36, justifyContent: 'center' }}>
          <Text style={{ color: theme.color.accent, fontSize: 11, fontWeight: '600' }}>Open source licences →</Text>
        </Pressable>
      </Card>

      <Card style={{ gap: 8 }}>
        <Eyebrow>Protocol</Eyebrow>
        <SectionTitle>Local protocol v{PROTOCOL_VERSION}</SectionTitle>
        <Text style={{ color: theme.color.inkSecondary, fontSize: 11.5, lineHeight: 17 }}>
          Versioned and documented. Local-network only: no cloud relay, no account, no telemetry. Pairing tokens stay on this phone.
        </Text>
        <Pressable onPress={() => setProtocolOpen(true)} style={{ minHeight: 36, justifyContent: 'center' }}>
          <Text style={{ color: theme.color.accent, fontSize: 11, fontWeight: '600' }}>Read the protocol →</Text>
        </Pressable>
      </Card>

      <Card tone="live" style={{ gap: 6 }}>
        <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8 }}>
          <Text style={{ color: theme.color.live, fontSize: 15 }}>◈</Text>
          <Text style={{ color: theme.color.ink, fontSize: 12, fontWeight: '600' }}>No account · no telemetry · no uploads</Text>
        </View>
        <Text style={{ color: theme.color.inkTertiary, fontSize: 10, lineHeight: 15 }}>The phone never processes or uploads desktop audio. App theme follows your phone.</Text>
      </Card>

      <Button label="Open source licences" variant="secondary" height={44} onPress={() => setLicencesOpen(true)} />
      <Meta style={{ textAlign: 'center' }}>Neutrafi Remote {APP_VERSION} · local protocol v{PROTOCOL_VERSION}</Meta>

      <Modal visible={licencesOpen} animationType="slide" onRequestClose={() => setLicencesOpen(false)}>
        <View style={{ flex: 1, backgroundColor: theme.color.base }}>
          <View style={{ padding: 24, paddingBottom: 8 }}>
            <Title style={{ fontSize: 24 }}>Licences</Title>
            <Meta style={{ marginTop: 4 }}>Neutrafi Remote is MIT OR Apache-2.0.</Meta>
          </View>
          <ScrollView contentContainerStyle={{ padding: 24, paddingTop: 8, gap: 12 }}>
            <Card style={{ gap: 6 }}>
              <SectionTitle>Neutrafi Remote</SectionTitle>
              <Meta>MIT OR Apache-2.0</Meta>
              <Text style={{ color: theme.color.inkSecondary, fontSize: 11, lineHeight: 16 }}>
                See LICENSE-MIT, LICENSE-APACHE and NOTICE in the mobile project. The desktop Neutrafi app is licensed AGPL-3.0-only separately; this companion does not link or copy GPL code.
              </Text>
            </Card>
            {[
              ['Expo', 'MIT'],
              ['React Native', 'MIT'],
              ['react-native-svg', 'MIT'],
              ['expo-camera', 'MIT'],
              ['expo-secure-store', 'MIT'],
              ['react-native-safe-area-context', 'MIT'],
            ].map(([name, licence]) => (
              <View key={name} style={{ flexDirection: 'row', justifyContent: 'space-between', minHeight: 32, alignItems: 'center' }}>
                <Text style={{ color: theme.color.ink, fontSize: 12 }}>{name}</Text>
                <Meta>{licence}</Meta>
              </View>
            ))}
            <Meta>Full third-party notices are in mobile/NOTICE.</Meta>
            <Button label="Done" height={44} onPress={() => setLicencesOpen(false)} />
          </ScrollView>
        </View>
      </Modal>

      <Modal visible={protocolOpen} animationType="slide" onRequestClose={() => setProtocolOpen(false)}>
        <View style={{ flex: 1, backgroundColor: theme.color.base }}>
          <ScrollView contentContainerStyle={{ padding: 24, gap: 14 }}>
            <Title style={{ fontSize: 24 }}>Local protocol v{PROTOCOL_VERSION}</Title>
            <Meta>neutrafi.remote · docs/protocol/LOCAL_PROTOCOL.md</Meta>
            <Text style={{ color: theme.color.ink, fontSize: 13, lineHeight: 20 }}>
              Discovery uses mDNS/DNS-SD `_neutrafi._tcp`. Pairing is a QR code or six-digit code, and the WebSocket transport is TLS with a pinned
              certificate fingerprint. Messages are JSON with a version, request ids and server events.
            </Text>
            <Text style={{ color: theme.color.inkSecondary, fontSize: 12, lineHeight: 19 }}>
              Control covers volume, mute, Correction, hold-to-bypass, profiles and state snapshots. Survey capture is 48 kHz mono f32 in chunks with
              sequence numbers and SHA-256. There is no cloud, account or telemetry path.
            </Text>
            <Card style={{ gap: 6 }}>
              <Eyebrow>Privacy</Eyebrow>
              <Text style={{ color: theme.color.inkSecondary, fontSize: 11, lineHeight: 16 }}>
                LAN only. The phone never receives or processes desktop playback audio and never uploads captures. Captures travel phone → desktop for the
                survey only.
              </Text>
            </Card>
            <Button label="Done" height={44} onPress={() => setProtocolOpen(false)} />
          </ScrollView>
        </View>
      </Modal>
    </Screen>
  );
}

