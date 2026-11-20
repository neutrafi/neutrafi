import React from 'react';
import { Pressable, Text, View } from 'react-native';

import { ResponseChart } from '../components/ResponseChart';
import { TopDownMap } from '../components/TopDownMap';
import {
  Body,
  Button,
  Card,
  Divider,
  Eyebrow,
  Meta,
  MetricCard,
  Screen,
  SectionTitle,
  StatusBadge,
  Title,
  WarningCard,
} from '../components/ui';
import { useApp } from '../state/AppState';
import { useTheme } from '../theme/ThemeProvider';

function ProgressSegments({ index, count }: { index: number; count: number }) {
  const { theme } = useTheme();
  return (
    <View style={{ flexDirection: 'row', gap: 4 }}>
      {Array.from({ length: count }, (_, item) => {
        const done = item + 1 < index;
        const current = item + 1 === index;
        return (
          <View
            key={`segment-${item}`}
            style={{
              flex: 1,
              height: 4,
              borderRadius: 2,
              backgroundColor: done || current ? theme.color.accent : theme.color.border,
              opacity: current ? 1 : done ? 0.55 : 1,
            }}
          />
        );
      })}
    </View>
  );
}

function PermissionRow({ label, value, tone }: { label: string; value: string; tone?: string }) {
  const { theme } = useTheme();
  return (
    <View style={{ flexDirection: 'row', justifyContent: 'space-between', minHeight: 28, alignItems: 'center' }}>
      <Text style={{ color: theme.color.ink, fontSize: 12 }}>{label}</Text>
      <Text style={{ color: tone ?? theme.color.inkTertiary, fontFamily: theme.font.mono, fontSize: 10 }}>{value}</Text>
    </View>
  );
}

export function CalibrateScreen() {
  const { theme } = useTheme();
  const {
    phase,
    snapshot,
    surveyView,
    guidance,
    captureRequest,
    captureResult,
    captureProgress,
    resumeText,
    joinSurvey,
    beginCapture,
    cancelCapture,
    nextPoint,
    redoPoint,
    leaveSurvey,
    dismissSurvey,
    setTab,
    openPair,
    notice,
    clearNotice,
  } = useApp();

  if (phase !== 'ready' || !snapshot) {
    return (
      <Screen>
        <Title>Calibrate</Title>
        <Card style={{ gap: 10 }}>
          <SectionTitle>Pair a desktop first</SectionTitle>
          <Body muted>A room survey runs on your Mac. Pair this phone to join it as a microphone.</Body>
          <Button label="Pair a desktop" height={44} onPress={openPair} />
        </Card>
      </Screen>
    );
  }

  if (surveyView === 'ended') {
    return (
      <Screen>
        <View style={{ flexDirection: 'row', justifyContent: 'space-between', alignItems: 'center' }}>
          <Title>Calibrate</Title>
          <StatusBadge label="Survey ended" tone="neutral" />
        </View>
        <Card style={{ alignItems: 'center', gap: 10, paddingVertical: 28 }}>
          <View style={{ width: 54, height: 54, borderRadius: 27, backgroundColor: theme.color.liveSurface, alignItems: 'center', justifyContent: 'center' }}>
            <Text style={{ color: theme.color.live, fontSize: 26 }}>✓</Text>
          </View>
          <SectionTitle>The survey finished on your Mac.</SectionTitle>
          <Body muted style={{ textAlign: 'center' }}>
            Your captured points are safe. You can close this and return to Home.
          </Body>
          <Button label="Done" height={44} onPress={dismissSurvey} style={{ alignSelf: 'stretch', marginTop: 6 }} />
        </Card>
      </Screen>
    );
  }

  if (surveyView === 'result' && captureResult) {
    const result = captureResult;
    const accepted = result.accepted;
    return (
      <Screen>
        <View style={{ flexDirection: 'row', justifyContent: 'space-between', alignItems: 'center' }}>
          <Title>Calibrate</Title>
          <Meta>{guidance ? `Point ${guidance.pointIndex} of ${guidance.pointCount}` : ''}</Meta>
        </View>
        {guidance ? <ProgressSegments index={guidance.pointIndex} count={guidance.pointCount} /> : null}

        <View style={{ alignItems: 'center', gap: 6, marginTop: 4 }}>
          <View style={{ width: 54, height: 54, borderRadius: 27, backgroundColor: accepted ? theme.color.liveSurface : theme.color.warningSurface, alignItems: 'center', justifyContent: 'center' }}>
            <Text style={{ color: accepted ? theme.color.live : theme.color.warning, fontSize: 26 }}>{accepted ? '✓' : '!'}</Text>
          </View>
          <Title style={{ fontSize: 24, marginTop: 4 }}>{accepted ? `Point ${guidance?.pointIndex ?? ''} captured` : 'Point rejected'}</Title>
          <Meta>
            {accepted
              ? `SNR ${result.metrics.snrDb.toFixed(0)} dB · drift ${result.metrics.driftMs.toFixed(1)} ms`
              : result.reason ?? 'The capture was not usable.'}
          </Meta>
          {accepted ? (
            <View style={{ backgroundColor: theme.color.liveSurface, borderRadius: 13, minHeight: 26, paddingHorizontal: 12, flexDirection: 'row', alignItems: 'center', gap: 6, marginTop: 2 }}>
              <Text style={{ color: theme.color.live, fontSize: 9 }}>✓</Text>
              <Text style={{ color: theme.color.live, fontFamily: theme.font.mono, fontSize: 8, fontWeight: '600' }}>
                Uncertainty improved {Math.round(result.uncertainty.improvedPct)} %
              </Text>
            </View>
          ) : null}
        </View>

        {accepted && result.warning ? (
          <WarningCard title="Capture warning">{result.warning}</WarningCard>
        ) : null}

        <Card style={{ gap: 10 }}>
          <Eyebrow>Captured response</Eyebrow>
          <ResponseChart points={result.responsePreview} height={150} />
        </Card>

        <View style={{ flexDirection: 'row', gap: 8 }}>
          <MetricCard label="SNR" value={`${result.metrics.snrDb.toFixed(0)} dB`} />
          <MetricCard label="Drift" value={`${result.metrics.driftMs.toFixed(1)} ms`} />
          <MetricCard label="Position" value={`± ${Math.round(result.metrics.positionUncertaintyM * 100)} cm`} />
        </View>

        <Button
          label={guidance && guidance.pointIndex >= guidance.pointCount ? 'Finish survey' : 'Next point'}
          height={48}
          onPress={nextPoint}
        />
        <Button label={accepted ? 'Re-do this point' : 'Re-do'} variant="secondary" height={44} onPress={redoPoint} />
        <Pressable onPress={leaveSurvey} style={{ minHeight: 44, alignItems: 'center', justifyContent: 'center' }}>
          <Text style={{ color: theme.color.inkTertiary, fontSize: 11 }}>Disconnect</Text>
        </Pressable>
        <View style={{ flexDirection: 'row', alignItems: 'center', justifyContent: 'center', gap: 6 }}>
          <View style={{ width: 5, height: 5, borderRadius: 2.5, backgroundColor: theme.color.live }} />
          <Meta>Captures stay on this phone and your Mac.</Meta>
        </View>
      </Screen>
    );
  }

  if (surveyView === 'position' || surveyView === 'capturing') {
    const current = guidance?.nextPoint ?? null;
    const total = guidance?.pointCount ?? 9;
    const index = guidance?.pointIndex ?? 1;
    const capturing = surveyView === 'capturing';
    const waiting = !captureRequest && !capturing;
    const secondsLeft = Math.max(0, Math.ceil((100 - captureProgress) / 5) * 0.4);
    return (
      <Screen contentStyle={{ gap: 14 }}>
        <View style={{ flexDirection: 'row', justifyContent: 'space-between', alignItems: 'center' }}>
          <Title>Calibrate</Title>
          <Meta>{`Point ${index} of ${total}`}</Meta>
        </View>
        {resumeText ? <Meta>{resumeText}</Meta> : null}
        <ProgressSegments index={index} count={total} />

        {guidance && current ? (
          <TopDownMap
            map={guidance.map}
            current={current}
            uncertaintyRadiusM={guidance.uncertainty.radiusM}
            directionDeg={capturing ? undefined : guidance.guidance.directionDeg}
            height={260}
          />
        ) : (
          <Card style={{ height: 260, alignItems: 'center', justifyContent: 'center' }}>
            <Body muted>Waiting for the desktop map…</Body>
          </Card>
        )}

        {notice ? (
          <Pressable onPress={clearNotice} style={{ backgroundColor: theme.color.warningSurface, borderRadius: theme.radius.control, padding: 10 }}>
            <Text style={{ color: theme.color.ink, fontSize: 11 }}>{notice}</Text>
          </Pressable>
        ) : null}

        <Card style={{ gap: 8 }}>
          <View style={{ flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between', gap: 12 }}>
            <View style={{ flex: 1 }}>
              <SectionTitle>{capturing ? 'Hold the phone still' : guidance?.guidance.text ?? 'Move to the next point'}</SectionTitle>
              <Body muted style={{ marginTop: 3, fontSize: 11 }}>
                {capturing ? 'Keep it at ear height until the sweep ends.' : 'Keep the mic at ear height and point it at the room.'}
              </Body>
            </View>
            <View style={{ width: 32, height: 32, borderRadius: 16, backgroundColor: theme.color.accentSubtle, alignItems: 'center', justifyContent: 'center' }}>
              <Text style={{ color: theme.color.accent, fontSize: 16 }}>{capturing ? '◌' : '↰'}</Text>
            </View>
          </View>
        </Card>

        <View style={{ flexDirection: 'row', gap: 8 }}>
          <MetricCard label="Level" value={`${guidance?.level?.dbfs ?? -18} dBFS`} note={guidance?.level?.clipping ? 'clipping' : 'in range'} tone={guidance?.level?.clipping ? theme.color.danger : theme.color.live} />
          <MetricCard label="SNR" value={`${guidance?.level?.snrDb ?? 42} dB`} note="quiet enough" />
        </View>

        <WarningCard title="Phone mics are not reference-grade">
          Use a calibrated mic for correction you keep. This capture is for position and quick checks.
        </WarningCard>

        {capturing ? (
          <>
            <Card style={{ gap: 10 }}>
              <View style={{ flexDirection: 'row', justifyContent: 'space-between' }}>
                <Text style={{ color: theme.color.ink, fontSize: 13, fontWeight: '600' }}>Capturing point {index}</Text>
                <Meta>{Math.max(0, Math.round(secondsLeft))} s left</Meta>
              </View>
              <View style={{ height: 6, borderRadius: 3, backgroundColor: theme.color.track, overflow: 'hidden' }}>
                <View style={{ width: `${captureProgress}%`, height: 6, backgroundColor: theme.color.accent }} />
              </View>
              <Meta>{Math.round(captureProgress)} % · nothing leaves this network</Meta>
            </Card>
            <Button label="Cancel capture" variant="secondary" height={44} onPress={cancelCapture} />
            <Meta style={{ textAlign: 'center' }}>Stopping now discards this point.</Meta>
          </>
        ) : (
          <>
            <Button label={waiting ? 'Preparing capture…' : 'Capture here'} height={48} onPress={beginCapture} disabled={waiting} />
            <Meta style={{ textAlign: 'center' }}>Hold still for 8 seconds. Nothing leaves this network.</Meta>
          </>
        )}
      </Screen>
    );
  }

  // Consent (idle): the desktop has not asked this phone to join yet.
  return (
    <Screen>
      <View style={{ flexDirection: 'row', justifyContent: 'space-between', alignItems: 'center' }}>
        <Title>Calibrate</Title>
        <Meta>Point 1 of 9</Meta>
      </View>
      <Text style={{ color: theme.color.ink, fontSize: 22, lineHeight: 28, fontWeight: '600' }}>Use this phone as the mic</Text>
      <Body muted>
        A desktop survey is ready. You can join it as a remote microphone. The desktop chooses the points; this phone guides you and sends short captures.
      </Body>

      <WarningCard title="Phone mics are not reference-grade">
        Use a calibrated mic for correction you keep. Phone capture is best for position and quick checks. You can stop at any point.
      </WarningCard>

      <Card style={{ gap: 8 }}>
        <Eyebrow>Permissions</Eyebrow>
        <PermissionRow label="Microphone" value="Demo capture" tone={theme.color.live} />
        <Divider />
        <PermissionRow label="Local network" value="Allowed" tone={theme.color.live} />
        <Divider />
        <PermissionRow label="Motion" value="Not required" />
      </Card>

      <Card style={{ gap: 8 }}>
        <Eyebrow>Desktop survey</Eyebrow>
        <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8 }}>
          <View style={{ width: 6, height: 6, borderRadius: 3, backgroundColor: theme.color.live }} />
          <Text style={{ color: theme.color.ink, fontSize: 12, fontWeight: '500' }}>Studio room · point 1 of 9</Text>
        </View>
        <Meta>Connected to {snapshot.output?.name ?? 'Main Output'} · 2.1 ms</Meta>
        <View style={{ height: 4, borderRadius: 2, backgroundColor: theme.color.track, overflow: 'hidden', marginTop: 2 }}>
          <View style={{ width: '11%', height: 4, backgroundColor: theme.color.live }} />
        </View>
      </Card>

      <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8 }}>
        <View style={{ width: 5, height: 5, borderRadius: 2.5, backgroundColor: theme.color.live }} />
        <Meta>Captures stay on this phone and your Mac. Nothing is uploaded.</Meta>
      </View>

      <Button label="Use anyway" height={48} onPress={joinSurvey} />
      <Button label="Cancel" variant="secondary" height={44} onPress={() => setTab('home')} />
      <Meta style={{ textAlign: 'center' }}>A calibrated USB mic is always the better source.</Meta>
    </Screen>
  );
}
