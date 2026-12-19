import { useState } from 'react'
import { Platform, Pressable, StyleSheet, Text, View } from 'react-native'
import { CameraView, useCameraPermissions } from 'expo-camera'

import { useTheme } from '../theme/ThemeProvider'
import { CAMERA, QR_CODE } from '../theme/tokens'
import { openAppSettings } from './Notice'
import { Body, Button, Card, Meta, well } from './ui'

function Corners({ color }: { color: string }) {
  const corner = { position: 'absolute' as const, width: 24, height: 24, borderColor: color }
  return (
    <>
      <View
        style={[
          corner,
          { top: 0, left: 0, borderTopWidth: 2, borderLeftWidth: 2, borderTopLeftRadius: 6 },
        ]}
      />
      <View
        style={[
          corner,
          { top: 0, right: 0, borderTopWidth: 2, borderRightWidth: 2, borderTopRightRadius: 6 },
        ]}
      />
      <View
        style={[
          corner,
          {
            bottom: 0,
            left: 0,
            borderBottomWidth: 2,
            borderLeftWidth: 2,
            borderBottomLeftRadius: 6,
          },
        ]}
      />
      <View
        style={[
          corner,
          {
            bottom: 0,
            right: 0,
            borderBottomWidth: 2,
            borderRightWidth: 2,
            borderBottomRightRadius: 6,
          },
        ]}
      />
    </>
  )
}

function DecorativeQr({ color }: { color: string }) {
  const cells = Array.from({ length: 15 * 15 }, (_, index) => {
    const row = Math.floor(index / 15)
    const col = index % 15
    const finder = (row < 4 && col < 4) || (row < 4 && col > 10) || (row > 10 && col < 4)
    const on = finder
      ? row === 0 || col === 0 || row === 3 || col === 3
      : (row * 7 + col * 13 + row * col) % 5 < 2
    return on ? (
      <View key={index} style={{ width: 8, height: 8, backgroundColor: color, margin: 1 }} />
    ) : (
      <View key={index} style={{ width: 8, height: 8, margin: 1 }} />
    )
  })
  return (
    <View style={{ flexDirection: 'row', flexWrap: 'wrap', width: 150, height: 150, opacity: 0.9 }}>
      {cells}
    </View>
  )
}

export function QrScannerCard({ onScanned }: { onScanned: (uri: string) => void }) {
  const { theme } = useTheme()
  const [permission, requestPermission] = useCameraPermissions()
  const [scanning, setScanning] = useState(false)
  const [cameraError, setCameraError] = useState<string | null>(null)
  const [cameraDenied, setCameraDenied] = useState(false)

  const start = async () => {
    setCameraError(null)
    setCameraDenied(false)
    if (Platform.OS === 'web') {
      setCameraError('Camera scanning is available in the iOS and Android app.')
      return
    }
    if (!permission?.granted) {
      const next = await requestPermission()
      if (!next.granted) {
        setCameraDenied(true)
        setCameraError('Camera permission was denied. Enter the code below instead.')
        return
      }
    }
    setScanning(true)
  }

  if (scanning) {
    return (
      <Card style={{ padding: 0, overflow: 'hidden' }}>
        <View style={styles.cameraFrame}>
          <CameraView
            style={StyleSheet.absoluteFill}
            facing="back"
            barcodeScannerSettings={{ barcodeTypes: ['qr'] }}
            onBarcodeScanned={({ data }) => {
              setScanning(false)
              onScanned(data)
            }}
          />
          <View style={styles.cameraOverlay} pointerEvents="none">
            <Corners color={CAMERA.corner} />
          </View>
          <Pressable
            onPress={() => setScanning(false)}
            style={{
              position: 'absolute',
              bottom: 14,
              alignSelf: 'center',
              minHeight: 44,
              justifyContent: 'center',
              backgroundImage: CAMERA.cancelFill,
              borderWidth: 1,
              borderTopColor: CAMERA.cancelBorderTop,
              borderLeftColor: CAMERA.cancelBorderSide,
              borderRightColor: CAMERA.cancelBorderSide,
              borderBottomColor: CAMERA.cancelBorderBottom,
              borderRadius: 22,
              paddingHorizontal: 18,
              boxShadow: CAMERA.cancelShadow,
            }}
          >
            <Text style={{ color: CAMERA.cancelLabel, fontSize: 14, fontWeight: '600' }}>
              Cancel scan
            </Text>
          </Pressable>
        </View>
      </Card>
    )
  }

  return (
    <Card>
      <View style={[well(theme, theme.radius.tile), styles.qrFrame]}>
        <View style={styles.qrPaper}>
          <DecorativeQr color={QR_CODE.ink} />
        </View>
        <View style={styles.qrCorners} pointerEvents="none">
          <Corners color={theme.color.accentInk} />
        </View>
      </View>
      <View style={{ alignItems: 'center', gap: 8, marginTop: 14 }}>
        <Body style={{ textAlign: 'center', fontWeight: '600', fontSize: 15 }}>
          Scan the code on your desktop
        </Body>
        <Meta style={{ textAlign: 'center' }}>Settings &gt; Remote devices &gt; Pair a phone</Meta>
        <Button
          label="Scan QR code"
          variant="secondary"
          height={48}
          onPress={() => {
            void start()
          }}
          style={{ alignSelf: 'stretch', marginTop: 4 }}
        />
        {cameraError ? (
          <Meta style={{ color: theme.color.warning, textAlign: 'center' }}>{cameraError}</Meta>
        ) : null}
        {permission && !permission.granted && permission.canAskAgain === false && !cameraError ? (
          <Meta style={{ textAlign: 'center' }}>Camera is off. Use the six-digit code below.</Meta>
        ) : null}
        {cameraDenied || (permission && !permission.granted && permission.canAskAgain === false) ? (
          <Button
            label="Open Settings"
            variant="secondary"
            height={44}
            onPress={openAppSettings}
            style={{ alignSelf: 'stretch' }}
          />
        ) : null}
      </View>
    </Card>
  )
}

const styles = StyleSheet.create({
  qrFrame: {
    height: 200,
    alignItems: 'center',
    justifyContent: 'center',
  },
  qrPaper: {
    width: 166,
    height: 166,
    borderRadius: 14,
    backgroundColor: QR_CODE.paper,
    alignItems: 'center',
    justifyContent: 'center',
  },
  qrCorners: {
    position: 'absolute',
    width: 196,
    height: 186,
    alignSelf: 'center',
  },
  cameraFrame: {
    height: 260,
    backgroundColor: CAMERA.backdrop,
  },
  cameraOverlay: {
    position: 'absolute',
    top: 26,
    left: 26,
    right: 26,
    bottom: 26,
  },
})
