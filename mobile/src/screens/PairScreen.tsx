import React, { useState } from 'react';
import { Alert, KeyboardAvoidingView, Platform, ScrollView, StyleSheet, Text, TextInput, View } from 'react-native';
import { SafeAreaView } from 'react-native-safe-area-context';

import { CodeInput } from '../components/CodeInput';
import { QrScannerCard } from '../components/QrScannerCard';
import { Button, Card, Meta, SectionTitle, StatusBadge, Title } from '../components/ui';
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

  return (
    <SafeAreaView style={{ flex: 1, backgroundColor: theme.color.base }} edges={['top', 'left', 'right']}>
      <KeyboardAvoidingView style={{ flex: 1 }} behavior={Platform.OS === 'ios' ? 'padding' : undefined}>
        <ScrollView contentContainerStyle={styles.content} keyboardShouldPersistTaps="handled" showsVerticalScrollIndicator={false}>
          <View style={{ flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between' }}>
            <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8 }}>
              <View style={{ width: 24, height: 24, borderRadius: 7, backgroundColor: theme.color.accent, alignItems: 'center', justifyContent: 'center' }}>
                <View style={{ width: 10, height: 10, borderRadius: 5, borderWidth: 2, borderColor: theme.color.onAction }} />
              </View>
              <Text style={{ color: theme.color.ink, fontSize: 12, fontWeight: '600' }}>Neutrafi Remote</Text>
            </View>
            {showPair ? (
              <Text accessibilityRole="button" onPress={closePair} style={{ color: theme.color.accent, fontSize: 12, fontWeight: '600' }}>
                Done
              </Text>
            ) : (
              <Text style={{ color: theme.color.inkTertiary, fontSize: 11 }}>Local only</Text>
            )}
          </View>

          {paired ? (
            <>
              <Title style={{ marginTop: 22 }}>You&apos;re paired</Title>
              <Text style={{ color: theme.color.inkSecondary, fontSize: 13, lineHeight: 19 }}>
                This phone can now control {desktopName || MOCK_DESKTOP_NAME}.
              </Text>

              <Card style={{ gap: 12 }}>
                <View style={{ flexDirection: 'row', alignItems: 'center', gap: 12 }}>
                  <View style={{ width: 42, height: 42, borderRadius: 12, backgroundColor: theme.color.accentSubtle, alignItems: 'center', justifyContent: 'center' }}>
                    <Text style={{ fontSize: 20 }}>▣</Text>
                  </View>
                  <View style={{ flex: 1 }}>
                    <SectionTitle>{desktopName || MOCK_DESKTOP_NAME}</SectionTitle>
                    <Meta style={{ marginTop: 3 }}>Main Output · 48 kHz · local</Meta>
                  </View>
                  <StatusBadge label={connection === 'connected' ? 'Connected' : connection === 'connecting' ? 'Connecting' : 'Offline'} tone={connection === 'connected' ? 'live' : 'neutral'} />
                </View>
                <View style={{ height: 1, backgroundColor: theme.color.borderSubtle }} />
                <Meta>Pairing token stored on this phone. The token never leaves it.</Meta>
              </Card>

              <Button label="Forget this Mac" variant="secondary" height={44} onPress={confirmForget} />
              <Button label="Pair another desktop" variant="secondary" height={44} onPress={confirmPairAnother} />

              <Card tone="live" style={{ gap: 6 }}>
                <Text style={{ color: theme.color.ink, fontSize: 13, fontWeight: '600' }}>Local network only</Text>
                <Text style={{ color: theme.color.inkSecondary, fontSize: 11, lineHeight: 16 }}>
                  No account, no cloud relay, no telemetry. The phone never processes or uploads desktop audio.
                </Text>
              </Card>

              <Button label="Done" height={48} onPress={closePair} />
              <Meta style={{ textAlign: 'center' }}>Manage paired desktops in Settings.</Meta>
            </>
          ) : (
            <>
              <Title style={{ marginTop: 22 }}>Pair with your Mac</Title>
              <Text style={{ color: theme.color.inkSecondary, fontSize: 13, lineHeight: 19 }}>
                Open Neutrafi on your Mac and choose Pair phone.
              </Text>

              <QrScannerCard onScanned={onScanned} />
              {scanError ? <Meta style={{ color: theme.color.warning }}>{scanError}</Meta> : null}

              <View style={{ gap: 10 }}>
                <Meta style={{ textAlign: 'center' }}>or enter the 6-digit code</Meta>
                <CodeInput value={code} onChange={setCode} />
                <Button
                  label={phase === 'connecting' ? 'Connecting…' : 'Connect'}
                  onPress={connectWithCode}
                  disabled={code.length !== 6 || phase === 'connecting'}
                  testID="pair-connect"
                />
                {pairingError ? <Text style={{ color: theme.color.danger, fontSize: 12, textAlign: 'center' }}>{pairingError}</Text> : null}
              </View>

              <Card style={{ gap: 10 }}>
                <Text style={{ color: theme.color.ink, fontSize: 12, fontWeight: '600' }}>Same Wi-Fi only</Text>
                <Text style={{ color: theme.color.inkSecondary, fontSize: 11, lineHeight: 16 }}>
                  No cloud relay, no account. Pairing is explicit and stays on this phone.
                </Text>
                <Button label="Try the demo desktop" variant="secondary" height={44} onPress={() => void pair({ demo: true })} />
              </Card>

              <View style={{ gap: 8 }}>
                <Text
                  onPress={() => setManualOpen((open) => !open)}
                  style={{ color: theme.color.accent, fontFamily: theme.font.mono, fontSize: 10, fontWeight: '600' }}
                >
                  {manualOpen ? 'Hide manual address' : 'Desktop not found? Enter it manually'}
                </Text>
                {manualOpen ? (
                  <Card style={{ gap: 10 }}>
                    <Meta>Desktop address</Meta>
                    <View style={{ flexDirection: 'row', gap: 8 }}>
                      <TextInput
                        value={host}
                        onChangeText={setHost}
                        autoCapitalize="none"
                        autoCorrect={false}
                        keyboardType="numbers-and-punctuation"
                        placeholder="192.168.1.24"
                        placeholderTextColor={theme.color.inkTertiary}
                        style={{
                          flex: 2,
                          minHeight: 44,
                          borderRadius: theme.radius.control,
                          borderWidth: 1,
                          borderColor: theme.color.border,
                          backgroundColor: theme.color.base,
                          color: theme.color.ink,
                          paddingHorizontal: 12,
                          fontFamily: theme.font.mono,
                          fontSize: 12,
                        }}
                      />
                      <TextInput
                        value={port}
                        onChangeText={setPort}
                        keyboardType="number-pad"
                        placeholder="47931"
                        placeholderTextColor={theme.color.inkTertiary}
                        style={{
                          flex: 1,
                          minHeight: 44,
                          borderRadius: theme.radius.control,
                          borderWidth: 1,
                          borderColor: theme.color.border,
                          backgroundColor: theme.color.base,
                          color: theme.color.ink,
                          paddingHorizontal: 12,
                          fontFamily: theme.font.mono,
                          fontSize: 12,
                        }}
                      />
                    </View>
                    <Meta>Certificate pin</Meta>
                    <TextInput
                      value={fingerprint}
                      onChangeText={setFingerprint}
                      autoCapitalize="none"
                      autoCorrect={false}
                      placeholder="sha256:…"
                      placeholderTextColor={theme.color.inkTertiary}
                      style={{
                        minHeight: 44,
                        borderRadius: theme.radius.control,
                        borderWidth: 1,
                        borderColor: theme.color.border,
                        backgroundColor: theme.color.base,
                        color: theme.color.ink,
                        paddingHorizontal: 12,
                        fontFamily: theme.font.mono,
                        fontSize: 11,
                      }}
                    />
                    <Meta>
                      {TRANSPORT_MODE === 'pinned'
                        ? 'Required for the real transport: the leaf SHA-256 shown in Settings → Remote devices on the desktop. A scanned QR fills it in.'
                        : 'Required when you run a development build with the pinned transport; the demo desktop does not use it.'}
                    </Meta>
                  </Card>
                ) : null}
              </View>

              <Text style={{ color: theme.color.inkTertiary, fontSize: 10, textAlign: 'center', lineHeight: 15 }}>
                Desktop offline? Open Neutrafi → Settings → Pair phone.
              </Text>
              <Meta style={{ textAlign: 'center' }}>Local protocol v1 · 1.0.0 · MIT / Apache-2.0</Meta>
            </>
          )}
        </ScrollView>
      </KeyboardAvoidingView>
    </SafeAreaView>
  );
}

const styles = StyleSheet.create({
  content: {
    padding: 24,
    paddingBottom: 40,
    gap: 16,
  },
});
