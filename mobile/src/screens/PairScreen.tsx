import { useCallback, useEffect, useState } from 'react'
import {
  Alert,
  KeyboardAvoidingView,
  Platform,
  ScrollView,
  StyleSheet,
  Text,
  TextInput,
  View,
} from 'react-native'
import { SafeAreaView } from 'react-native-safe-area-context'
import Svg, { Path } from 'react-native-svg'

import { BrandMark } from '../components/BrandMark'
import { CheckNumber } from '../components/CheckNumber'
import { CodeInput } from '../components/CodeInput'
import { NearbyDesktops } from '../components/NearbyDesktops'
import { Notice, useAnnouncement } from '../components/Notice'
import { QrScannerCard } from '../components/QrScannerCard'
import {
  backdrop,
  Body,
  Button,
  Card,
  Divider,
  Dot,
  Eyebrow,
  glass,
  Meta,
  SectionTitle,
  StatusBadge,
  Title,
  well,
} from '../components/ui'
import { APP_VERSION, REAL_TRANSPORT_AVAILABLE } from '../config'
import {
  browseForDesktops,
  mergeDesktops,
  type BrowseOutcome,
  type FoundDesktop,
  type ListedDesktop,
} from '../protocol/discovery'
import { parsePairUri } from '../protocol/pairing'
import { useApp } from '../state/AppState'
import { rateText } from '../state/soundText'
import { useTheme } from '../theme/ThemeProvider'

/** How often the phone looks for desktops on the network (a phone-side choice). */
const SEARCH_AGAIN_MS = 5_000

type Nearby =
  | Exclude<BrowseOutcome, { kind: 'found' }>
  | { kind: 'found'; desktops: ListedDesktop[] }
  | 'searching'

export function PairScreen() {
  const { theme } = useTheme()
  const {
    phase,
    pairing,
    showPair,
    pairingError,
    notice,
    clearNotice,
    pair,
    pairAgain,
    checkQuestion,
    answerCheck,
    forget,
    closePair,
    desktopName,
    snapshot,
    connection,
  } = useApp()
  useAnnouncement(pairingError)
  const [code, setCode] = useState('')
  const [host, setHost] = useState('')
  const [port, setPort] = useState('47931')
  const [fingerprint, setFingerprint] = useState('')
  const [manualOpen, setManualOpen] = useState(false)
  const [scanError, setScanError] = useState<string | null>(null)
  const [nearby, setNearby] = useState<Nearby>('searching')
  const [chosenPin, setChosenPin] = useState<string | null>(null)
  const paired = phase === 'ready' && !pairAgain
  const runSearch = useCallback(() => {
    void browseForDesktops().then((next) =>
      setNearby((shown) => {
        const desktops = mergeDesktops(
          shown !== 'searching' && shown.kind === 'found' ? shown.desktops : [],
          next.kind === 'found' ? next.desktops : [],
        )
        return next.kind === 'found' || desktops.length > 0 ? { kind: 'found', desktops } : next
      }),
    )
  }, [])
  const searchNearby = useCallback(() => {
    setNearby('searching')
    runSearch()
  }, [runSearch])
  useEffect(() => {
    if (!paired && REAL_TRANSPORT_AVAILABLE) runSearch()
  }, [paired, runSearch])
  // Desktops open and close pairing while this screen waits, so keep looking.
  useEffect(() => {
    if (paired || pairing || !REAL_TRANSPORT_AVAILABLE) return
    const timer = setInterval(runSearch, SEARCH_AGAIN_MS)
    return () => clearInterval(timer)
  }, [paired, pairing, runSearch])
  const open =
    nearby !== 'searching' && nearby.kind === 'found'
      ? nearby.desktops.filter((desktop) => desktop.pairingOpen)
      : []
  const chooseDesktop = (desktop: FoundDesktop) => {
    setHost(desktop.host)
    setPort(String(desktop.port))
    setFingerprint(desktop.fingerprint)
    setChosenPin(desktop.fingerprint)
  }
  /** The code can only be from the one desktop that has opened pairing. */
  const only = host.trim() === '' && open.length === 1 ? open[0] : null
  const connected = connection === 'connected'
  const desktopLabel = desktopName || 'Desktop'
  const output = snapshot?.output
  const outputLine = output ? `${output.name} · ${rateText(output.sampleRateHz)}` : null

  const connectWithCode = () => {
    const parsedPort = Number(port)
    void pair({
      code,
      host: only?.host ?? host.trim(),
      port: only?.port ?? (Number.isFinite(parsedPort) && parsedPort > 0 ? parsedPort : undefined),
      fingerprint: only?.fingerprint ?? (fingerprint.trim() || undefined),
    }).then((result) => {
      // Only a refused code is stale; other failures keep it for another try.
      if (result === 'refused') setCode('')
    })
  }

  const onScanned = (value: string) => {
    setScanError(null)
    try {
      const intent = parsePairUri(value)
      setHost(intent.host)
      setPort(String(intent.port))
      setFingerprint(intent.fingerprint)
      void pair({
        host: intent.host,
        port: intent.port,
        fingerprint: intent.fingerprint,
        token: intent.token,
      })
    } catch (error) {
      setScanError(error instanceof Error ? error.message : 'That QR code is not valid.')
    }
  }

  const confirmForget = () => {
    Alert.alert(
      'Forget this desktop?',
      connected
        ? 'This phone and the desktop forget each other. Pair again to reconnect.'
        : 'This phone forgets the desktop. The desktop is offline, so it still lists this phone until you remove it there.',
      [
        { text: 'Cancel', style: 'cancel' },
        { text: 'Forget', style: 'destructive', onPress: () => void forget() },
      ],
    )
  }

  const confirmPairAnother = () => {
    Alert.alert(
      'Pair another desktop?',
      connected
        ? 'This phone and the current desktop forget each other first.'
        : 'This phone forgets the current desktop first. That desktop is offline, so it still lists this phone until you remove it there.',
      [
        { text: 'Cancel', style: 'cancel' },
        { text: 'Continue', style: 'destructive', onPress: () => void forget() },
      ],
    )
  }

  const field = [
    well(theme, theme.radius.field),
    styles.field,
    { color: theme.color.ink, fontFamily: theme.font.mono },
  ]

  return (
    <SafeAreaView style={[backdrop(theme), { flex: 1 }]} edges={['top', 'left', 'right']}>
      <KeyboardAvoidingView
        style={{ flex: 1 }}
        behavior={Platform.OS === 'ios' ? 'padding' : undefined}
      >
        <ScrollView
          contentContainerStyle={styles.content}
          keyboardShouldPersistTaps="handled"
          showsVerticalScrollIndicator={false}
        >
          <View
            style={{
              flexDirection: 'row',
              alignItems: 'center',
              justifyContent: 'space-between',
              minHeight: 44,
            }}
          >
            <View style={{ flexDirection: 'row', alignItems: 'center', gap: 10 }}>
              <BrandMark size={30} />
              <Text style={{ color: theme.color.ink, fontSize: 15, fontWeight: '600' }}>
                Neutrafi Remote
              </Text>
            </View>
            {showPair && !checkQuestion ? (
              <Text
                accessibilityRole="button"
                onPress={closePair}
                style={{
                  color: theme.color.accentInk,
                  fontSize: 15,
                  fontWeight: '600',
                  paddingVertical: 12,
                  paddingLeft: 12,
                }}
              >
                Done
              </Text>
            ) : (
              <StatusBadge label="No cloud" tone="neutral" />
            )}
          </View>

          {checkQuestion ? (
            <>
              <Title style={{ marginTop: 18 }}>Pair with your desktop</Title>
              <CheckNumber question={checkQuestion} onAnswer={answerCheck} />
            </>
          ) : paired ? (
            <>
              <Title style={{ marginTop: 18 }}>You&apos;re paired</Title>
              <Body muted>This phone can now control {desktopLabel}.</Body>

              <Card style={{ gap: 12 }}>
                <View style={{ flexDirection: 'row', alignItems: 'center', gap: 12 }}>
                  <View
                    style={[
                      glass(theme.glass.control, 22),
                      { width: 44, height: 44, alignItems: 'center', justifyContent: 'center' },
                    ]}
                  >
                    <DesktopIcon color={theme.color.ink} />
                  </View>
                  <View style={{ flex: 1 }}>
                    <SectionTitle>{desktopLabel}</SectionTitle>
                    {outputLine ? <Meta style={{ marginTop: 2 }}>{outputLine}</Meta> : null}
                  </View>
                  <StatusBadge
                    label={
                      connection === 'connected'
                        ? 'Connected'
                        : connection === 'connecting'
                          ? 'Connecting'
                          : 'Offline'
                    }
                    tone={connection === 'connected' ? 'live' : 'neutral'}
                  />
                </View>
                <Divider />
                <Meta>Stored on this phone and sent only to your desktop.</Meta>
              </Card>

              <Button
                label="Forget this desktop"
                variant="secondary"
                height={48}
                onPress={confirmForget}
              />
              <Button
                label="Pair another desktop"
                variant="secondary"
                height={48}
                onPress={confirmPairAnother}
              />

              <Card tone="live" style={{ gap: 6 }}>
                <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8 }}>
                  <Dot color={theme.signal.live} />
                  <Text style={{ color: theme.color.ink, fontSize: 14, fontWeight: '600' }}>
                    Direct connection
                  </Text>
                </View>
                <Body muted style={{ fontSize: 13, lineHeight: 19 }}>
                  No account, no cloud relay, no telemetry. The phone never processes or uploads
                  desktop audio.
                </Body>
              </Card>

              <Button label="Done" height={52} onPress={closePair} />
              <Meta style={{ textAlign: 'center' }}>Manage paired desktops in Settings.</Meta>
            </>
          ) : (
            <>
              <Title style={{ marginTop: 18 }}>Pair with your desktop</Title>
              {notice ? <Notice text={notice} onDismiss={clearNotice} /> : null}
              {REAL_TRANSPORT_AVAILABLE ? (
                <>
                  <Body muted>
                    Open Neutrafi on your desktop: Settings &gt; Remote devices &gt; Pair a phone.
                  </Body>

                  <QrScannerCard onScanned={onScanned} />
                  {scanError ? (
                    <Meta style={{ color: theme.color.warning }}>{scanError}</Meta>
                  ) : null}

                  <NearbyDesktops
                    outcome={nearby}
                    chosenPin={only?.fingerprint ?? chosenPin}
                    onChoose={chooseDesktop}
                    onSearch={searchNearby}
                  />

                  <View style={{ gap: 12 }}>
                    <View style={{ flexDirection: 'row', alignItems: 'center', gap: 10 }}>
                      <View style={{ flex: 1, height: 1, backgroundColor: theme.color.hairline }} />
                      <Meta>or enter the 6-digit code</Meta>
                      <View style={{ flex: 1, height: 1, backgroundColor: theme.color.hairline }} />
                    </View>
                    <CodeInput value={code} onChange={setCode} />
                    {pairingError ? (
                      <Text
                        accessibilityLiveRegion="polite"
                        style={{ color: theme.color.danger, fontSize: 13, textAlign: 'center' }}
                      >
                        {pairingError}
                      </Text>
                    ) : null}
                    <Button
                      label={phase === 'connecting' ? 'Connecting…' : 'Connect'}
                      height={52}
                      onPress={connectWithCode}
                      disabled={code.length !== 6 || phase === 'connecting'}
                      testID="pair-connect"
                    />
                  </View>
                </>
              ) : (
                <Card style={{ gap: 6 }}>
                  <Body>This build can only show the demo desktop.</Body>
                  <Body muted style={{ fontSize: 13, lineHeight: 19 }}>
                    Use a development build of Neutrafi Remote to pair with Neutrafi on your
                    desktop.
                  </Body>
                </Card>
              )}

              <Card style={{ gap: 8 }}>
                <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8 }}>
                  <Dot color={theme.signal.live} />
                  <Text style={{ color: theme.color.ink, fontSize: 14, fontWeight: '600' }}>
                    Direct connection
                  </Text>
                </View>
                <Body muted style={{ fontSize: 13, lineHeight: 19 }}>
                  No cloud relay, no account. Pairing is explicit and stays on this phone.
                </Body>
                <Button
                  label="Try the demo desktop"
                  variant="secondary"
                  height={44}
                  onPress={() => void pair({ demo: true })}
                  style={{ marginTop: 4 }}
                />
              </Card>

              {REAL_TRANSPORT_AVAILABLE ? (
                <View style={{ gap: 8 }}>
                  <Text
                    accessibilityRole="button"
                    onPress={() => setManualOpen((open) => !open)}
                    style={{
                      color: theme.color.accentInk,
                      fontSize: 14,
                      fontWeight: '600',
                      paddingVertical: 12,
                      minHeight: 44,
                      textAlign: 'center',
                    }}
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
                        The long code under Settings &gt; Remote devices &gt; Details on the
                        desktop. Scanning the QR code fills it in.
                      </Meta>
                    </Card>
                  ) : null}
                </View>
              ) : null}

              {REAL_TRANSPORT_AVAILABLE ? (
                <Meta style={{ textAlign: 'center' }}>
                  Desktop offline? Open Neutrafi, then Settings &gt; Remote devices &gt; Pair a
                  phone.
                </Meta>
              ) : null}
              <Meta style={{ textAlign: 'center' }}>
                Local protocol v1 · {APP_VERSION} · MIT / Apache-2.0
              </Meta>
            </>
          )}
        </ScrollView>
      </KeyboardAvoidingView>
    </SafeAreaView>
  )
}

// Filled desktop window icon path (window-mac) from the Neutrafi icon set. Re-copy it when the icon changes.
const DESKTOP_WINDOW =
  'M2.125 7.5C2.125 5.084 4.084 3.125 6.5 3.125L17.5 3.125C19.916 3.125 21.875 5.084 21.875 7.5L21.875 16.5C21.875 18.916 19.916 20.875 17.5 20.875L6.5 20.875C4.084 20.875 2.125 18.916 2.125 16.5L2.125 7.5ZM6.75 5.325C6.046 5.325 5.475 5.896 5.475 6.6C5.475 7.304 6.046 7.875 6.75 7.875C7.454 7.875 8.025 7.304 8.025 6.6C8.025 5.896 7.454 5.325 6.75 5.325ZM9.5 5.325C8.796 5.325 8.225 5.896 8.225 6.6C8.225 7.304 8.796 7.875 9.5 7.875C10.204 7.875 10.775 7.304 10.775 6.6C10.775 5.896 10.204 5.325 9.5 5.325ZM12.25 5.325C11.546 5.325 10.975 5.896 10.975 6.6C10.975 7.304 11.546 7.875 12.25 7.875C12.954 7.875 13.525 7.304 13.525 6.6C13.525 5.896 12.954 5.325 12.25 5.325ZM6.75 8.375C5.438 8.375 4.375 9.438 4.375 10.75L4.375 16.25C4.375 17.562 5.438 18.625 6.75 18.625L17.25 18.625C18.562 18.625 19.625 17.562 19.625 16.25L19.625 10.75C19.625 9.438 18.562 8.375 17.25 8.375L6.75 8.375Z'

function DesktopIcon({ color }: { color: string }) {
  return (
    <Svg width={22} height={22} viewBox="0 0 24 24">
      <Path fillRule="evenodd" fill={color} d={DESKTOP_WINDOW} />
    </Svg>
  )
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
})
