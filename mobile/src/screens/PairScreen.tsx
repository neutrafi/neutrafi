import React, { useState } from 'react';
import { Alert, KeyboardAvoidingView, Platform, ScrollView, StyleSheet, Text, TextInput, View } from 'react-native';
import { SafeAreaView } from 'react-native-safe-area-context';
import Svg, { Circle, Path, Rect } from 'react-native-svg';

import { CodeInput } from '../components/CodeInput';
import { QrScannerCard } from '../components/QrScannerCard';
import { accentPill, backdrop, Body, Button, Card, Divider, Dot, Eyebrow, glass, Meta, SectionTitle, StatusBadge, Title, well } from '../components/ui';
import { TRANSPORT_MODE } from '../config';
import { parsePairUri } from '../protocol/pairing';
import { MOCK_DESKTOP_NAME } from '../protocol/mockServer';
import { useApp } from '../state/AppState';
import { useTheme } from '../theme/ThemeProvider';

export function PairScreen() {
  const { theme } = useTheme();
  const { phase, showPair, pairingError, pair, forget, closePair, desktopName, connection } = useApp();
  const [code, setCode] = useState('');
  const [host, setHost] = useState('192.168.1.24');
  const [port, setPort] = useState('47931');
  const [fingerprint, setFingerprint] = useState('');
  const [manualOpen, setManualOpen] = useState(false);
  const [scanError, setScanError] = useState<string | null>(null);
  const paired = phase === 'ready';

  const connectWithCode = () => {
    const parsedPort = Number(port);
    void pair({
      code,
      host: host.trim(),
      port: Number.isFinite(parsedPort) && parsedPort > 0 ? parsedPort : undefined,
      fingerprint: fingerprint.trim() || undefined,
    });
  };

  const onScanned = (value: string) => {
    setScanError(null);
    try {
      const intent = parsePairUri(value);
      setHost(intent.host);
      setPort(String(intent.port));
      setFingerprint(intent.fingerprint);
      void pair({
        host: intent.host,
        port: intent.port,
        fingerprint: intent.fingerprint,
        token: intent.token,
      });
    } catch (error) {
      setScanError(error instanceof Error ? error.message : 'That QR code is not valid.');
    }
  };

  const confirmForget = () => {
    Alert.alert('Forget this Mac?', 'The pairing token and certificate pin will be deleted from this phone.', [
      { text: 'Cancel', style: 'cancel' },
      { text: 'Forget', style: 'destructive', onPress: () => void forget() },
    ]);
  };

  const confirmPairAnother = () => {
    Alert.alert('Pair another desktop?', 'This removes the saved pairing on this phone first.', [
      { text: 'Cancel', style: 'cancel' },
      { text: 'Continue', style: 'destructive', onPress: () => void forget() },
    ]);
  };

  const field = [well(theme, theme.radius.field), styles.field, { color: theme.color.ink, fontFamily: theme.font.mono }];

  return (
    <SafeAreaView style={[backdrop(theme), { flex: 1 }]} edges={['top', 'left', 'right']}>
      <KeyboardAvoidingView style={{ flex: 1 }} behavior={Platform.OS === 'ios' ? 'padding' : undefined}>
        <ScrollView contentContainerStyle={styles.content} keyboardShouldPersistTaps="handled" showsVerticalScrollIndicator={false}>
          <View style={{ flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between', minHeight: 44 }}>
            <View style={{ flexDirection: 'row', alignItems: 'center', gap: 10 }}>
              <View style={[accentPill(theme, 9), { width: 30, height: 30, alignItems: 'center', justifyContent: 'center' }]}>
                <AppMark color={theme.color.onAccent} />
              </View>
              <Text style={{ color: theme.color.ink, fontSize: 15, fontWeight: '600' }}>Neutrafi Remote</Text>
            </View>
            {showPair ? (
              <Text
                accessibilityRole="button"
                onPress={closePair}
                style={{ color: theme.color.accentInk, fontSize: 15, fontWeight: '600', paddingVertical: 12, paddingLeft: 12 }}
              >
                Done
              </Text>
            ) : (
              <StatusBadge label="Local only" tone="neutral" />
            )}
          </View>

          {paired ? (
            <>
              <Title style={{ marginTop: 18 }}>You&apos;re paired</Title>
              <Body muted>This phone can now control {desktopName || MOCK_DESKTOP_NAME}.</Body>

              <Card style={{ gap: 12 }}>
                <View style={{ flexDirection: 'row', alignItems: 'center', gap: 12 }}>
                  <View style={[glass(theme.glass.control, 22), { width: 44, height: 44, alignItems: 'center', justifyContent: 'center' }]}>
                    <MacIcon color={theme.color.ink} />
                  </View>
                  <View style={{ flex: 1 }}>
                    <SectionTitle>{desktopName || MOCK_DESKTOP_NAME}</SectionTitle>
                    <Meta style={{ marginTop: 2 }}>Main Output · 48 kHz · local</Meta>
                  </View>
                  <StatusBadge
                    label={connection === 'connected' ? 'Connected' : connection === 'connecting' ? 'Connecting' : 'Offline'}
                    tone={connection === 'connected' ? 'live' : 'neutral'}
                  />
                </View>
                <Divider />
                <Meta>Pairing token stored on this phone. The token never leaves it.</Meta>
              </Card>

              <Button label="Forget this Mac" variant="secondary" height={48} onPress={confirmForget} />
              <Button label="Pair another desktop" variant="secondary" height={48} onPress={confirmPairAnother} />

              <Card tone="live" style={{ gap: 6 }}>
                <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8 }}>
                  <Dot color={theme.signal.live} />
                  <Text style={{ color: theme.color.ink, fontSize: 14, fontWeight: '600' }}>Local network only</Text>
                </View>
                <Body muted style={{ fontSize: 13, lineHeight: 19 }}>
                  No account, no cloud relay, no telemetry. The phone never processes or uploads desktop audio.
                </Body>
              </Card>

              <Button label="Done" height={52} onPress={closePair} />
              <Meta style={{ textAlign: 'center' }}>Manage paired desktops in Settings.</Meta>
            </>
          ) : (
            <>
              <Title style={{ marginTop: 18 }}>Pair with your Mac</Title>
              <Body muted>Open Neutrafi on your Mac and choose Pair phone.</Body>

              <QrScannerCard onScanned={onScanned} />
              {scanError ? <Meta style={{ color: theme.color.warning }}>{scanError}</Meta> : null}

              <View style={{ gap: 12 }}>
                <View style={{ flexDirection: 'row', alignItems: 'center', gap: 10 }}>
                  <View style={{ flex: 1, height: 1, backgroundColor: theme.color.hairline }} />
                  <Meta>or enter the 6-digit code</Meta>
                  <View style={{ flex: 1, height: 1, backgroundColor: theme.color.hairline }} />
                </View>
                <CodeInput value={code} onChange={setCode} />
                <Button
                  label={phase === 'connecting' ? 'Connecting…' : 'Connect'}
                  height={52}
                  onPress={connectWithCode}
                  disabled={code.length !== 6 || phase === 'connecting'}
                  testID="pair-connect"
                />
                {pairingError ? <Text style={{ color: theme.color.danger, fontSize: 13, textAlign: 'center' }}>{pairingError}</Text> : null}
              </View>

              <Card style={{ gap: 8 }}>
                <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8 }}>
                  <Dot color={theme.signal.live} />
                  <Text style={{ color: theme.color.ink, fontSize: 14, fontWeight: '600' }}>Same Wi-Fi only</Text>
                </View>
                <Body muted style={{ fontSize: 13, lineHeight: 19 }}>
                  No cloud relay, no account. Pairing is explicit and stays on this phone.
                </Body>
                <Button label="Try the demo desktop" variant="secondary" height={44} onPress={() => void pair({ demo: true })} style={{ marginTop: 4 }} />
              </Card>

              <View style={{ gap: 8 }}>
                <Text
                  accessibilityRole="button"
                  onPress={() => setManualOpen((open) => !open)}
                  style={{ color: theme.color.accentInk, fontSize: 14, fontWeight: '600', paddingVertical: 12, textAlign: 'center' }}
                >
                  {manualOpen ? 'Hide manual address' : 'Desktop not found? Enter it manually'}
                </Text>
                {manualOpen ? (
                  <Card style={{ gap: 10 }}>
                    <Eyebrow>Desktop address</Eyebrow>
                    <View style={{ flexDirection: 'row', gap: 8 }}>
                      <TextInput
                        value={host}
                        onChangeText={setHost}
                        autoCapitalize="none"
                        autoCorrect={false}
                        keyboardType="numbers-and-punctuation"
                        placeholder="192.168.1.24"
                        placeholderTextColor={theme.color.inkTertiary}
                        style={[field, { flex: 2 }]}
                      />
                      <TextInput
                        value={port}
                        onChangeText={setPort}
                        keyboardType="number-pad"
                        placeholder="47931"
                        placeholderTextColor={theme.color.inkTertiary}
                        style={[field, { flex: 1 }]}
                      />
                    </View>
                    <Eyebrow>Certificate pin</Eyebrow>
                    <TextInput
                      value={fingerprint}
                      onChangeText={setFingerprint}
                      autoCapitalize="none"
                      autoCorrect={false}
                      placeholder="sha256:…"
                      placeholderTextColor={theme.color.inkTertiary}
                      style={[field, { fontSize: 12 }]}
                    />
                    <Meta>
                      {TRANSPORT_MODE === 'pinned'
                        ? 'Required for the real transport: the leaf SHA-256 shown in Settings → Remote devices on the desktop. A scanned QR fills it in.'
                        : 'Required when you run a development build with the pinned transport; the demo desktop does not use it.'}
                    </Meta>
                  </Card>
                ) : null}
              </View>

              <Meta style={{ textAlign: 'center' }}>Desktop offline? Open Neutrafi → Settings → Pair phone.</Meta>
              <Meta style={{ textAlign: 'center' }}>Local protocol v1 · 1.0.0 · MIT / Apache-2.0</Meta>
            </>
          )}
        </ScrollView>
      </KeyboardAvoidingView>
    </SafeAreaView>
  );
}

// Icon paths from design/icons/svg (app-mark, window-mac).
function AppMark({ color }: { color: string }) {
  return (
    <Svg width={20} height={20} viewBox="0 0 24 24" fill="none">
      <Path d="M12 2.5 C6.75 2.5 2.5 6.75 2.5 12 C2.5 17.25 6.75 21.5 12 21.5 C17.25 21.5 21.5 17.25 21.5 12" stroke={color} strokeWidth={1.8} strokeLinecap="round" />
      <Path d="M8 9 H10.3 L13.8 6 V18 L10.3 15 H8 Z" stroke={color} strokeWidth={1.8} strokeLinejoin="round" />
      <Path d="M16 9.7 C17.4 10.7 17.4 13.3 16 14.3" stroke={color} strokeWidth={1.8} strokeLinecap="round" />
    </Svg>
  );
}

function MacIcon({ color }: { color: string }) {
  return (
    <Svg width={22} height={22} viewBox="0 0 24 24" fill="none">
      <Rect x={3} y={4} width={18} height={16} rx={2.5} stroke={color} strokeWidth={1.5} />
      <Path d="M3 8.5 H21" stroke={color} strokeWidth={1.5} />
      <Circle cx={6.3} cy={6.3} r={0.8} fill={color} />
      <Circle cx={9.3} cy={6.3} r={0.8} fill={color} />
      <Circle cx={12.3} cy={6.3} r={0.8} fill={color} />
    </Svg>
  );
}

const styles = StyleSheet.create({
  content: {
    paddingHorizontal: 20,
    paddingTop: 8,
    paddingBottom: 40,
    gap: 16,
  },
  field: {
    minHeight: 44,
    paddingHorizontal: 12,
    fontSize: 13,
  },
});
