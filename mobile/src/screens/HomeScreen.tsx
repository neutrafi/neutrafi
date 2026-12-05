import React, { useState } from 'react';
import { Pressable, Text, View } from 'react-native';
import Svg, { Circle, Line, Path } from 'react-native-svg';

import { ProfilePicker } from '../components/ProfilePicker';
import { VolumeKnob } from '../components/VolumeKnob';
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
} from '../components/ui';
import { useApp } from '../state/AppState';
import { useTheme } from '../theme/ThemeProvider';

// Icon paths from design/icons/svg (settings, volume-3, mute, chevron-down).
function GearIcon({ color }: { color: string }) {
  return (
    <Svg width={22} height={22} viewBox="0 0 24 24" fill="none">
      <Path
        d="M18.66 9.84 L21.36 10.35 L21.36 13.65 L18.66 14.16 L18.24 15.18 L19.78 17.45 L17.45 19.78 L15.18 18.24 L14.16 18.66 L13.65 21.36 L10.35 21.36 L9.84 18.66 L8.82 18.24 L6.55 19.78 L4.22 17.45 L5.76 15.18 L5.34 14.16 L2.64 13.65 L2.64 10.35 L5.34 9.84 L5.76 8.82 L4.22 6.55 L6.55 4.22 L8.82 5.76 L9.84 5.34 L10.35 2.64 L13.65 2.64 L14.16 5.34 L15.18 5.76 L17.45 4.22 L19.78 6.55 L18.24 8.82 Z"
        stroke={color}
        strokeWidth={1.5}
        strokeLinejoin="round"
      />
      <Circle cx={12} cy={12} r={3.2} stroke={color} strokeWidth={1.5} />
    </Svg>
  );
}

function SpeakerIcon({ color, muted }: { color: string; muted: boolean }) {
  return (
    <Svg width={22} height={22} viewBox="0 0 24 24" fill="none">
      <Path d="M3 9.5 H6.5 L11 5.5 V18.5 L6.5 14.5 H3 Z" stroke={color} strokeWidth={1.6} strokeLinejoin="round" />
      {muted ? (
        <>
          <Line x1={14} y1={9.5} x2={19} y2={14.5} stroke={color} strokeWidth={1.6} strokeLinecap="round" />
          <Line x1={19} y1={9.5} x2={14} y2={14.5} stroke={color} strokeWidth={1.6} strokeLinecap="round" />
        </>
      ) : (
        <>
          <Path d="M13.5 9.5 C15 10.7 15 13.3 13.5 14.5" stroke={color} strokeWidth={1.6} strokeLinecap="round" />
          <Path d="M16 7.5 C18.5 9.3 18.5 14.7 16 16.5" stroke={color} strokeWidth={1.6} strokeLinecap="round" />
        </>
      )}
    </Svg>
  );
}

function ChevronDown({ color }: { color: string }) {
  return (
    <Svg width={16} height={16} viewBox="0 0 24 24" fill="none">
      <Path d="M5.5 9.5 L12 16 L18.5 9.5" stroke={color} strokeWidth={2} strokeLinecap="round" strokeLinejoin="round" />
    </Svg>
  );
}

export function HomeScreen() {
  const { theme } = useTheme();
  const {
    snapshot,
    connection,
    desktopName,
    activeProfile,
    profiles,
    notice,
    clearNotice,
    setVolume,
    setMute,
    setCorrection,
    bypassHold,
    bypassRelease,
    switchProfile,
    openPair,
    setTab,
  } = useApp();
  const [pickerOpen, setPickerOpen] = useState(false);

  if (!snapshot) {
    return (
      <Screen>
        <View style={{ flexDirection: 'row', justifyContent: 'space-between', alignItems: 'center' }}>
          <Title>Home</Title>
          <StatusBadge label={connection === 'connecting' ? 'Connecting' : 'Offline'} tone="neutral" />
        </View>
        <Card style={{ gap: 8 }}>
          <SectionTitle>{connection === 'connecting' ? 'Connecting to your Mac…' : 'No desktop connected'}</SectionTitle>
          <Body muted>Open Neutrafi on the same Wi-Fi network, then pair this phone.</Body>
          <Button label="Pair a desktop" height={48} onPress={openPair} style={{ marginTop: 4 }} />
        </Card>
      </Screen>
    );
  }

  const volume = snapshot.volume;
  const correctionOn = snapshot.correctionEnabled;
  const bypassed = snapshot.bypassed;
  const profileName = activeProfile?.name ?? 'No profile';

  return (
    <Screen>
      <View style={{ flexDirection: 'row', alignItems: 'flex-start', justifyContent: 'space-between', gap: 8 }}>
        <View style={{ gap: 2, flex: 1 }}>
          <Title>Home</Title>
          <Meta numberOfLines={1}>
            {desktopName || 'Studio Mac'} · {snapshot.output?.name ?? 'No output'} · {snapshot.output ? `${Math.round(snapshot.output.sampleRateHz / 1000)} kHz` : '—'}
          </Meta>
        </View>
        <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8 }}>
          <StatusBadge label={connection === 'connected' ? 'Connected' : 'Offline'} tone={connection === 'connected' ? 'live' : 'neutral'} />
          <Pressable
            accessibilityRole="button"
            accessibilityLabel="Paired desktop settings"
            onPress={openPair}
            style={[glass(theme.glass.control, 22), { width: 44, height: 44, alignItems: 'center', justifyContent: 'center' }]}
          >
            <GearIcon color={theme.color.inkSecondary} />
          </Pressable>
        </View>
      </View>

      {notice ? (
        <Pressable
          onPress={clearNotice}
          style={[tinted(theme, theme.signal.warning, theme.radius.tile), { padding: 12, minHeight: 44, flexDirection: 'row', alignItems: 'center', gap: 10 }]}
        >
          <Dot color={theme.signal.warning} />
          <Text style={{ color: theme.color.ink, fontSize: 13, lineHeight: 18, flex: 1 }}>{notice}</Text>
        </Pressable>
      ) : null}

      <View style={{ flexDirection: 'row', gap: 10, alignItems: 'center' }}>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={`Active profile ${profileName}. Change profile.`}
          onPress={() => setPickerOpen(true)}
          style={[
            glass(theme.glass.control, theme.radius.full),
            { flex: 1, minHeight: 56, paddingLeft: 18, paddingRight: 16, flexDirection: 'row', alignItems: 'center', gap: 10 },
          ]}
        >
          <Dot color={theme.color.accent} size={8} />
          <View style={{ flex: 1 }}>
            <Text numberOfLines={1} style={{ color: theme.color.ink, fontSize: 15, fontWeight: '600' }}>
              {profileName}
            </Text>
            <Meta>{activeProfile?.kind === 'headphone' ? 'Headphone correction' : activeProfile?.kind === 'speaker' ? 'Speaker & room' : 'No correction'}</Meta>
          </View>
          <ChevronDown color={theme.color.inkTertiary} />
        </Pressable>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={snapshot.mute ? 'Unmute' : 'Mute'}
          accessibilityState={{ selected: snapshot.mute }}
          onPress={() => setMute(!snapshot.mute)}
          style={[
            snapshot.mute ? tinted(theme, theme.signal.danger, 28) : glass(theme.glass.control, 28),
            { width: 64, height: 56, alignItems: 'center', justifyContent: 'center' },
          ]}
        >
          <SpeakerIcon color={snapshot.mute ? theme.color.danger : theme.color.ink} muted={snapshot.mute} />
          <Text style={{ color: snapshot.mute ? theme.color.danger : theme.color.inkSecondary, fontSize: 11, fontWeight: '600' }}>
            {snapshot.mute ? 'Muted' : 'Mute'}
          </Text>
        </Pressable>
      </View>

      <VolumeKnob value={volume} onChange={setVolume} />

      <Card style={{ gap: 12 }}>
        <View style={{ flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between' }}>
          <View style={{ flex: 1 }}>
            <Text style={{ color: theme.color.ink, fontSize: 16, fontWeight: '600' }}>Correction</Text>
            <Text style={{ color: theme.color.inkSecondary, fontSize: 13, marginTop: 2 }}>
              {correctionOn ? `On · ${activeProfile?.kind === 'headphone' ? 'headphone' : 'speaker & room'}` : 'Off · normal playback'}
            </Text>
          </View>
          <Toggle label="Correction" value={correctionOn} onChange={setCorrection} />
        </View>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel="Hold to bypass correction"
          accessibilityState={{ disabled: !correctionOn, selected: bypassed }}
          disabled={!correctionOn}
          onPressIn={bypassHold}
          onPressOut={bypassRelease}
          style={({ pressed }) => [
            bypassed || pressed ? tinted(theme, theme.signal.warning, 24) : glass(theme.glass.control, 24),
            { minHeight: 48, flexDirection: 'row', gap: 8, alignItems: 'center', justifyContent: 'center', opacity: correctionOn ? 1 : 0.5 },
          ]}
        >
          {bypassed ? <Dot color={theme.signal.warning} /> : null}
          <Text style={{ color: theme.color.ink, fontSize: 15, fontWeight: '600' }}>{bypassed ? 'Bypassing · release to restore' : 'Hold to bypass'}</Text>
        </Pressable>
        <Meta>{correctionOn ? 'Momentary A/B. Correction stays on; release restores it.' : 'Turn Correction on to A/B.'}</Meta>
      </Card>

      <View style={{ flexDirection: 'row', gap: 12 }}>
        <MetricCard label="Safety" value={`${snapshot.headroomDb >= 0 ? '' : '−'}${Math.abs(snapshot.headroomDb).toFixed(1)} dB`} note="headroom" />
        <MetricCard label="Latency" value="2.1 ms" note="local" />
      </View>

      <Card style={{ flexDirection: 'row', alignItems: 'center', gap: 12 }}>
        <View style={{ flex: 1, gap: 2 }}>
          <Text style={{ color: theme.color.ink, fontSize: 15, fontWeight: '600' }}>Re-verify this room</Text>
          <Text style={{ color: theme.color.inkSecondary, fontSize: 13 }}>41 days since the last sweep.</Text>
        </View>
        <Button label="Verify" height={44} onPress={() => setTab('calibrate')} style={{ paddingHorizontal: 20 }} />
      </Card>

      <View style={{ flexDirection: 'row', alignItems: 'center', justifyContent: 'center', gap: 8 }}>
        <Dot color={theme.signal.live} size={6} />
        <Text style={{ color: theme.color.inkTertiary, fontSize: 12 }}>Local network only · no cloud · no account</Text>
      </View>

      <ProfilePicker
        visible={pickerOpen}
        profiles={profiles}
        activeProfileId={snapshot.activeProfileId}
        onSelect={switchProfile}
        onClose={() => setPickerOpen(false)}
      />
    </Screen>
  );
}
