import { useEffect, useRef, useState } from 'react'
import { Pressable, Text, View } from 'react-native'
import Svg, { Path } from 'react-native-svg'

import { Notice, useAnnouncement } from '../components/Notice'
import { ProfilePicker } from '../components/ProfilePicker'
import { VolumeKnob } from '../components/VolumeKnob'
import {
  Body,
  Button,
  Card,
  Dot,
  glass,
  Meta,
  MetricCard,
  Screen,
  SectionTitle,
  StatusBadge,
  tinted,
  Title,
  Toggle,
} from '../components/ui'
import { retryText } from '../state/reconnectText'
import { useApp } from '../state/AppState'
import {
  bypassActivate,
  bypassPressIn,
  bypassPressOut,
  initialBypassGesture,
  type BypassGesture,
} from '../state/bypassLatch'
import { effectNote, rateText, switchText } from '../state/soundText'
import { useTheme } from '../theme/ThemeProvider'

// Filled icon paths from the Neutrafi icon set (settings, volume-2, mute, chevron-down).
// Re-copy a path when its icon changes.
const SETTINGS =
  'M11.916 2.962C12.458 2.013 13.365 1.62 14.428 1.867C15.494 2.129 16.122 2.891 16.174 3.978L16.184 4.279C16.205 4.736 16.384 5.069 16.76 5.339L16.877 5.429C17.232 5.688 17.604 5.754 18.051 5.628L18.357 5.551C19.392 5.266 20.313 5.626 20.884 6.55C21.456 7.485 21.362 8.471 20.627 9.279L20.413 9.503C20.111 9.834 20.002 10.2 20.074 10.665L20.091 10.753C20.166 11.237 20.382 11.548 20.789 11.777L21.037 11.916C21.986 12.458 22.38 13.365 22.132 14.428C21.871 15.494 21.108 16.122 20.021 16.174L19.72 16.184C19.263 16.205 18.93 16.384 18.66 16.76L18.57 16.877C18.312 17.232 18.245 17.604 18.372 18.051L18.448 18.357C18.733 19.392 18.373 20.313 17.45 20.884C16.514 21.456 15.528 21.362 14.721 20.627L14.496 20.413C14.165 20.111 13.799 20.002 13.334 20.074L13.246 20.091C12.763 20.166 12.451 20.382 12.222 20.789L12.083 21.037C11.541 21.986 10.634 22.38 9.571 22.132C8.505 21.871 7.877 21.108 7.826 20.021L7.815 19.72C7.794 19.263 7.615 18.93 7.239 18.66L7.122 18.57C6.767 18.312 6.396 18.245 5.948 18.372L5.642 18.448C4.607 18.733 3.686 18.373 3.115 17.45C2.544 16.514 2.637 15.528 3.373 14.721L3.586 14.496C3.888 14.165 3.997 13.799 3.925 13.334L3.909 13.246C3.833 12.763 3.617 12.451 3.211 12.222L2.962 12.083C2.013 11.541 1.62 10.634 1.867 9.571C2.129 8.505 2.891 7.877 3.978 7.826L4.279 7.815C4.736 7.794 5.069 7.615 5.339 7.239L5.429 7.122C5.688 6.767 5.754 6.396 5.628 5.948L5.551 5.642C5.266 4.607 5.626 3.686 6.55 3.115C7.485 2.544 8.471 2.637 9.279 3.373L9.503 3.586C9.834 3.888 10.2 3.997 10.665 3.925L10.753 3.909L10.775 3.905C11.237 3.833 11.548 3.617 11.777 3.211L11.916 2.962ZM12 8.125C9.86 8.125 8.125 9.86 8.125 12C8.125 14.14 9.86 15.875 12 15.875C14.14 15.875 15.875 14.14 15.875 12C15.875 9.86 14.14 8.125 12 8.125Z'
const VOLUME =
  'M10.613 4.773C11.143 4.417 11.824 4.374 12.395 4.659C12.966 4.945 13.34 5.516 13.374 6.153L13.375 17.8C13.34 18.483 12.966 19.054 12.395 19.34C11.824 19.625 11.143 19.582 10.613 19.226C10.585 19.207 10.558 19.187 10.532 19.165L6.677 15.875L4.5 15.875C3.464 15.875 2.625 15.035 2.625 14L2.625 10C2.625 8.964 3.464 8.125 4.5 8.125L6.677 8.125L10.532 4.834C10.558 4.812 10.585 4.792 10.613 4.773ZM17.541 6.045C17.93 5.653 18.563 5.651 18.955 6.04L18.955 6.04C20.542 7.617 21.435 9.762 21.435 12C21.435 14.237 20.542 16.382 18.955 17.959C18.563 18.348 17.93 18.346 17.541 17.954C17.151 17.562 17.153 16.929 17.545 16.54C18.755 15.339 19.435 13.704 19.435 12C19.435 10.295 18.755 8.66 17.545 7.459C17.153 7.07 17.151 6.437 17.541 6.045ZM15.045 8.54C15.436 8.151 16.07 8.153 16.459 8.544C18.36 10.456 18.36 13.543 16.459 15.455C16.07 15.846 15.436 15.848 15.045 15.459C14.653 15.069 14.651 14.436 15.041 14.044C16.166 12.913 16.166 11.086 15.041 9.955C14.651 9.563 14.653 8.93 15.045 8.54Z'
const MUTE =
  'M10.613 4.773C11.143 4.417 11.824 4.374 12.395 4.659C12.966 4.945 13.34 5.516 13.374 6.153L13.375 17.8C13.34 18.483 12.966 19.054 12.395 19.34C11.824 19.625 11.143 19.582 10.613 19.226C10.585 19.207 10.558 19.187 10.532 19.165L6.677 15.875L4.5 15.875C3.464 15.875 2.625 15.035 2.625 14L2.625 10C2.625 8.964 3.464 8.125 4.5 8.125L6.677 8.125L10.532 4.834C10.558 4.812 10.585 4.792 10.613 4.773ZM15.293 9.042C15.683 8.652 16.317 8.652 16.707 9.042L18.25 10.585L19.793 9.042C20.183 8.652 20.817 8.652 21.207 9.042C21.598 9.433 21.598 10.066 21.207 10.457L19.664 12L21.207 13.542C21.598 13.933 21.598 14.566 21.207 14.957C20.817 15.347 20.183 15.347 19.793 14.957L18.25 13.414L16.707 14.957C16.317 15.347 15.683 15.347 15.293 14.957C14.902 14.566 14.902 13.933 15.293 13.542L16.836 12L15.293 10.457C14.902 10.066 14.902 9.433 15.293 9.042Z'
const CHEVRON_DOWN =
  'M16.793 8.793C17.183 8.402 17.817 8.402 18.207 8.793C18.598 9.183 18.598 9.817 18.207 10.207L12.707 15.707C12.317 16.098 11.683 16.098 11.293 15.707L5.793 10.207C5.402 9.817 5.402 9.183 5.793 8.793C6.183 8.402 6.817 8.402 7.207 8.793L7.207 8.793L12 13.586L16.793 8.793Z'

function GearIcon({ color }: { color: string }) {
  return (
    <Svg width={22} height={22} viewBox="0 0 24 24">
      <Path fillRule="evenodd" fill={color} d={SETTINGS} />
    </Svg>
  )
}

function SpeakerIcon({ color, muted }: { color: string; muted: boolean }) {
  return (
    <Svg width={22} height={22} viewBox="0 0 24 24">
      <Path fillRule="evenodd" fill={color} d={muted ? MUTE : VOLUME} />
    </Svg>
  )
}

function ChevronDown({ color }: { color: string }) {
  return (
    <Svg width={16} height={16} viewBox="0 0 24 24">
      <Path fillRule="evenodd" fill={color} d={CHEVRON_DOWN} />
    </Svg>
  )
}

export function HomeScreen() {
  const { theme } = useTheme()
  const {
    phase,
    mode,
    snapshot,
    capabilities,
    connection,
    desktopName,
    activeProfile,
    profiles,
    notice,
    clearNotice,
    pairAgain,
    setVolume,
    setMute,
    setNeutrafi,
    bypassHold,
    bypassRelease,
    switchProfile,
    switchOutput,
    openPair,
    reconnect,
    retryAt,
    setTab,
  } = useApp()
  const [picker, setPicker] = useState<'profile' | 'output' | null>(null)
  const controlsEnabled = connection === 'connected'
  // Hold-to-bypass gesture state; a latched bypass is released by the next press.
  const gesture = useRef<BypassGesture>(initialBypassGesture)
  const desktopLabel = mode === 'mock' ? 'Demo desktop' : desktopName || 'Desktop'
  const retryLine = connection === 'offline' ? retryText(retryAt) : null
  const offlineLine =
    connection === 'connecting'
      ? 'Reconnecting to your desktop.'
      : retryLine
        ? `Desktop offline. ${retryLine}`
        : 'Desktop offline.'
  useAnnouncement(connection === 'connected' ? null : offlineLine)

  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect -- close the picker when the desktop disconnects, once per transition
    if (!controlsEnabled) setPicker(null)
  }, [controlsEnabled])

  useEffect(() => {
    // A latch belongs to one connection; the desktop's state is shown after a reconnect.
    if (!controlsEnabled) gesture.current = initialBypassGesture
  }, [controlsEnabled])

  const bypassed = snapshot?.bypassed ?? false
  useEffect(() => {
    // The desktop ended a latched bypass, so the next press starts a new one.
    if (!bypassed && gesture.current.latched) gesture.current = initialBypassGesture
  }, [bypassed])

  const pairAgainButton = pairAgain ? (
    <Button label="Pair again" height={48} onPress={openPair} />
  ) : null

  if (!snapshot) {
    const paired = phase === 'ready'
    const title =
      connection === 'connecting'
        ? 'Connecting to your desktop…'
        : connection === 'connected'
          ? 'Connected. Waiting for the desktop state…'
          : paired
            ? 'Desktop offline'
            : 'No desktop connected'
    return (
      <Screen>
        <View
          style={{ flexDirection: 'row', justifyContent: 'space-between', alignItems: 'center' }}
        >
          <Title>Home</Title>
          <StatusBadge
            label={
              connection === 'connecting'
                ? 'Connecting'
                : connection === 'connected'
                  ? 'Connected'
                  : 'Offline'
            }
            tone={connection === 'connected' ? 'live' : 'neutral'}
          />
        </View>
        {notice ? <Notice text={notice} onDismiss={clearNotice} /> : null}
        <Card style={{ gap: 8 }}>
          <SectionTitle>{title}</SectionTitle>
          {paired ? (
            <>
              <Body muted>
                This phone is paired with {desktopLabel}, but it cannot reach it right now.
              </Body>
              {retryText(retryAt) ? <Meta>{retryText(retryAt)}</Meta> : null}
              {pairAgainButton}
              <Button
                label="Reconnect"
                variant={pairAgain ? 'secondary' : 'primary'}
                height={48}
                onPress={() => void reconnect()}
                style={{ marginTop: 4 }}
              />
            </>
          ) : (
            <>
              <Body muted>Open Neutrafi on the same Wi-Fi network, then pair this phone.</Body>
              <Button
                label="Pair a desktop"
                height={48}
                onPress={openPair}
                style={{ marginTop: 4 }}
              />
            </>
          )}
        </Card>
      </Screen>
    )
  }

  const onBypassIn = () => {
    if (!controlsEnabled) return
    const next = bypassPressIn(gesture.current, Date.now())
    gesture.current = next.state
    if (next.send === 'hold') bypassHold()
    else if (next.send === 'release') bypassRelease()
  }
  const onBypassOut = () => {
    if (!controlsEnabled) return
    const next = bypassPressOut(gesture.current, Date.now())
    gesture.current = next.state
    if (next.send === 'release') bypassRelease()
  }
  const onBypassActivate = () => {
    if (!controlsEnabled) return
    // A bypass started on the desktop ends here too, as the label says.
    const next = bypassActivate({
      ...gesture.current,
      latched: gesture.current.latched || bypassed,
    })
    gesture.current = next.state
    if (next.send === 'hold') bypassHold()
    else if (next.send === 'release') bypassRelease()
  }

  const volume = snapshot.volume
  const switchOn = snapshot.neutrafiEnabled
  const soundNow = switchText(snapshot)
  const note = effectNote(snapshot)
  const profileName = activeProfile?.name ?? 'No profile'
  const outputs = snapshot.outputs ?? []
  const output = snapshot.output
  const outputSwitching =
    controlsEnabled && capabilities.includes('switch_output') && outputs.length > 1
  const profileRows = profiles.map((profile) => ({
    id: profile.id,
    name: profile.name,
    detail:
      profile.kind === 'speaker'
        ? 'Speaker & room'
        : profile.kind === 'headphone'
          ? 'Headphone'
          : 'No correction',
    active: profile.id === snapshot.activeProfileId,
  }))
  const outputRows = outputs.map((item) => ({
    id: item.deviceId,
    name: item.name,
    detail: rateText(item.sampleRateHz),
    active: item.deviceId === output?.deviceId,
  }))

  return (
    <Screen>
      <View
        style={{
          flexDirection: 'row',
          alignItems: 'flex-start',
          justifyContent: 'space-between',
          gap: 8,
        }}
      >
        <View style={{ gap: 2, flex: 1 }}>
          <Title>Home</Title>
          <Meta numberOfLines={1}>
            {desktopLabel} · {snapshot.output?.name ?? 'No output'} ·{' '}
            {snapshot.output ? rateText(snapshot.output.sampleRateHz) : '—'}
          </Meta>
          {retryLine ? <Meta numberOfLines={1}>{retryLine}</Meta> : null}
        </View>
        <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8 }}>
          <StatusBadge
            label={connection === 'connected' ? 'Connected' : 'Offline'}
            tone={connection === 'connected' ? 'live' : 'neutral'}
          />
          <Pressable
            accessibilityRole="button"
            accessibilityLabel="Pair or manage desktop"
            onPress={openPair}
            style={[
              glass(theme.glass.control, 22),
              { width: 44, height: 44, alignItems: 'center', justifyContent: 'center' },
            ]}
          >
            <GearIcon color={theme.color.inkSecondary} />
          </Pressable>
        </View>
      </View>

      {notice ? <Notice text={notice} onDismiss={clearNotice} /> : null}

      {!controlsEnabled ? (
        <View accessibilityLiveRegion="polite">
          <Card style={{ gap: 10 }}>
            <View style={{ gap: 3 }}>
              <SectionTitle>
                {connection === 'connecting' ? 'Reconnecting to your desktop…' : 'Desktop offline'}
              </SectionTitle>
              <Body muted style={{ fontSize: 13, lineHeight: 18 }}>
                Showing the last state from {desktopLabel}. Controls are off until it reconnects.
              </Body>
            </View>
            {retryLine ? <Meta>{retryLine}</Meta> : null}
            {pairAgainButton}
            <Button
              label="Reconnect"
              variant={pairAgain ? 'secondary' : 'primary'}
              height={44}
              onPress={() => void reconnect()}
            />
          </Card>
        </View>
      ) : null}

      <View style={{ flexDirection: 'row', gap: 10, alignItems: 'center' }}>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={`Active profile ${profileName}. Change profile.`}
          accessibilityState={{ disabled: !controlsEnabled }}
          disabled={!controlsEnabled}
          onPress={() => controlsEnabled && setPicker('profile')}
          style={[
            glass(theme.glass.control, theme.radius.full),
            {
              flex: 1,
              minHeight: 56,
              paddingLeft: 18,
              paddingRight: 16,
              flexDirection: 'row',
              alignItems: 'center',
              gap: 10,
              opacity: controlsEnabled ? 1 : 0.45,
            },
          ]}
        >
          <Dot color={theme.color.accent} size={8} />
          <View style={{ flex: 1 }}>
            <Text
              numberOfLines={1}
              style={{ color: theme.color.ink, fontSize: 15, fontWeight: '600' }}
            >
              {profileName}
            </Text>
            <Meta>
              {activeProfile?.kind === 'headphone'
                ? 'Headphone correction'
                : activeProfile?.kind === 'speaker'
                  ? 'Speaker & room'
                  : 'No correction'}
            </Meta>
          </View>
          <ChevronDown color={theme.color.inkTertiary} />
        </Pressable>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={snapshot.mute ? 'Unmute' : 'Mute'}
          accessibilityState={{ selected: snapshot.mute, disabled: !controlsEnabled }}
          disabled={!controlsEnabled}
          onPress={() => setMute(!snapshot.mute)}
          style={[
            snapshot.mute ? tinted(theme, theme.signal.danger, 28) : glass(theme.glass.control, 28),
            {
              width: 64,
              height: 56,
              alignItems: 'center',
              justifyContent: 'center',
              opacity: controlsEnabled ? 1 : 0.45,
            },
          ]}
        >
          <SpeakerIcon
            color={snapshot.mute ? theme.color.danger : theme.color.ink}
            muted={snapshot.mute}
          />
          <Text
            style={{
              color: snapshot.mute ? theme.color.danger : theme.color.inkSecondary,
              fontSize: 11,
              fontWeight: '600',
            }}
          >
            {snapshot.mute ? 'Muted' : 'Mute'}
          </Text>
        </Pressable>
      </View>

      <VolumeKnob value={volume} onChange={setVolume} disabled={!controlsEnabled} />

      <Card style={{ gap: 12 }}>
        <View
          style={{ flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between' }}
        >
          <View style={{ flex: 1 }}>
            <Text style={{ color: theme.color.ink, fontSize: 16, fontWeight: '600' }}>
              Neutrafi
            </Text>
            <Text style={{ color: theme.color.inkSecondary, fontSize: 13, marginTop: 2 }}>
              {soundNow}
            </Text>
            {note && note !== soundNow ? (
              <Text
                testID="effect-message"
                style={{ color: theme.color.inkSecondary, fontSize: 12, marginTop: 2 }}
              >
                {note}
              </Text>
            ) : null}
          </View>
          <Toggle
            label="Neutrafi"
            value={switchOn}
            onChange={setNeutrafi}
            disabled={!controlsEnabled}
          />
        </View>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel="Hold to bypass Neutrafi"
          accessibilityHint="Hold to hear the original sound. Hold longer to keep it on until you tap again."
          accessibilityActions={[
            { name: 'activate', label: bypassed ? 'Release bypass' : 'Bypass Neutrafi' },
          ]}
          onAccessibilityAction={onBypassActivate}
          accessibilityState={{ disabled: !controlsEnabled || !switchOn, selected: bypassed }}
          disabled={!controlsEnabled || !switchOn}
          onPressIn={onBypassIn}
          onPressOut={onBypassOut}
          style={({ pressed }) => [
            bypassed || pressed
              ? tinted(theme, theme.signal.warning, 24)
              : glass(theme.glass.control, 24),
            {
              minHeight: 48,
              flexDirection: 'row',
              gap: 8,
              alignItems: 'center',
              justifyContent: 'center',
              opacity: controlsEnabled && switchOn ? 1 : 0.5,
            },
          ]}
        >
          {({ pressed }) => (
            <>
              {bypassed ? <Dot color={theme.signal.warning} /> : null}
              <Text style={{ color: theme.color.ink, fontSize: 15, fontWeight: '600' }}>
                {!bypassed ? 'Hold to bypass' : pressed ? 'Bypassed' : 'Bypassed · tap to restore'}
              </Text>
            </>
          )}
        </Pressable>
        <Meta>
          {switchOn
            ? 'Hold to hear the original sound. Hold longer to keep it until you tap.'
            : 'Turn Neutrafi on to use the bypass.'}
        </Meta>
      </Card>

      <View style={{ flexDirection: 'row', gap: 12 }}>
        <MetricCard
          label="Safety"
          value={`${snapshot.headroomDb >= 0 ? '' : '−'}${Math.abs(snapshot.headroomDb).toFixed(1)} dB`}
          note="headroom"
        />
        <MetricCard
          label="Output"
          value={output?.name ?? 'No output'}
          note={output ? rateText(output.sampleRateHz) : '—'}
          onPress={() => setPicker('output')}
          disabled={!outputSwitching}
          accessibilityLabel={`Output ${output?.name ?? 'No output'}. Change output.`}
        />
      </View>

      <Card style={{ flexDirection: 'row', alignItems: 'center', gap: 12 }}>
        <View style={{ flex: 1, gap: 2 }}>
          <Text style={{ color: theme.color.ink, fontSize: 15, fontWeight: '600' }}>
            {activeProfile?.kind === 'speaker' ? 'Re-verify this room' : 'Measure your room'}
          </Text>
          <Text style={{ color: theme.color.inkSecondary, fontSize: 13 }}>
            Start a measurement on the desktop, then join from here.
          </Text>
        </View>
        <Button
          label="Open"
          height={44}
          onPress={() => setTab('calibrate')}
          style={{ paddingHorizontal: 20 }}
        />
      </Card>

      <View
        style={{ flexDirection: 'row', alignItems: 'center', justifyContent: 'center', gap: 8 }}
      >
        <Dot color={theme.signal.live} size={6} />
        <Text style={{ color: theme.color.inkTertiary, fontSize: 12 }}>
          Direct connection · no cloud · no account
        </Text>
      </View>

      <ProfilePicker
        visible={picker === 'profile'}
        title="Profile"
        subtitle="Switches the active profile. Neutrafi stays on or off as it is."
        rows={profileRows}
        onSelect={switchProfile}
        onClose={() => setPicker(null)}
        disabled={!controlsEnabled}
      />
      <ProfilePicker
        visible={picker === 'output'}
        title="Output"
        subtitle="Switches the desktop's playback output."
        rows={outputRows}
        onSelect={switchOutput}
        onClose={() => setPicker(null)}
        disabled={!controlsEnabled}
      />
    </Screen>
  )
}
