import React from 'react'
import { ActivityIndicator, StyleSheet, View } from 'react-native'
import { StatusBar } from 'expo-status-bar'
import { SafeAreaProvider, SafeAreaView } from 'react-native-safe-area-context'

import { TabBar } from './src/components/TabBar'
import { backdrop } from './src/components/ui'
import { CalibrateScreen } from './src/screens/CalibrateScreen'
import { HomeScreen } from './src/screens/HomeScreen'
import { PairScreen } from './src/screens/PairScreen'
import { SettingsScreen } from './src/screens/SettingsScreen'
import { AppStateProvider, useApp } from './src/state/AppState'
import { ThemeProvider, useTheme } from './src/theme/ThemeProvider'

function Root() {
  const { theme, mode } = useTheme()
  const { phase, showPair, pairing, tab, setTab } = useApp()

  if (phase === 'boot') {
    return (
      <View
        style={[
          backdrop(theme),
          { flex: 1, alignItems: 'center', justifyContent: 'center', gap: 12 },
        ]}
      >
        <ActivityIndicator color={theme.color.accent} />
        <StatusBar style={mode === 'dark' ? 'light' : 'dark'} />
      </View>
    )
  }

  if (phase === 'pair' || showPair || pairing) {
    return (
      <>
        <PairScreen />
        <StatusBar style={mode === 'dark' ? 'light' : 'dark'} />
      </>
    )
  }

  return (
    <SafeAreaView style={[backdrop(theme), { flex: 1 }]} edges={['top', 'left', 'right']}>
      <View style={styles.content}>
        {tab === 'home' ? (
          <HomeScreen />
        ) : tab === 'calibrate' ? (
          <CalibrateScreen />
        ) : (
          <SettingsScreen />
        )}
      </View>
      <TabBar tab={tab} onChange={setTab} />
      <StatusBar style={mode === 'dark' ? 'light' : 'dark'} />
    </SafeAreaView>
  )
}

export default function App() {
  return (
    <SafeAreaProvider>
      <ThemeProvider>
        <AppStateProvider>
          <Root />
        </AppStateProvider>
      </ThemeProvider>
    </SafeAreaProvider>
  )
}

const styles = StyleSheet.create({
  content: {
    flex: 1,
  },
})
