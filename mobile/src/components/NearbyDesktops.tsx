import { Pressable, Text, View } from 'react-native'

import type { BrowseOutcome, FoundDesktop } from '../protocol/discovery'
import { useTheme } from '../theme/ThemeProvider'
import { openAppSettings } from './Notice'
import { Button, Eyebrow, Meta } from './ui'

interface Props {
  outcome: BrowseOutcome | 'searching'
  /** Pin of the desktop chosen for pairing, if any. */
  chosenPin: string | null
  onChoose: (desktop: FoundDesktop) => void
  onSearch: () => void
}

/** Desktops found by mDNS on the Pair screen; choosing one fills the address and pin. */
export function NearbyDesktops({ outcome, chosenPin, onChoose, onSearch }: Props) {
  const { theme } = useTheme()
  return (
    <View style={{ gap: 10 }}>
      <Eyebrow>Desktops on this network</Eyebrow>
      {outcome === 'searching' ? <Meta>Looking for desktops…</Meta> : null}
      {outcome !== 'searching' && outcome.kind === 'none' ? (
        <Meta>No desktops found on this network. Enter the address manually below.</Meta>
      ) : null}
      {outcome !== 'searching' && outcome.kind === 'refused' ? (
        <>
          <Meta>
            Local Network access is off for Neutrafi Remote. Turn it on in Settings, then search
            again. You can enter the address manually below.
          </Meta>
          <Button label="Open Settings" variant="secondary" height={44} onPress={openAppSettings} />
        </>
      ) : null}
      {outcome !== 'searching' && outcome.kind === 'found'
        ? outcome.desktops.map((desktop) => {
            const chosen = chosenPin === desktop.fingerprint
            return (
              <Pressable
                key={`${desktop.host}:${desktop.port}`}
                accessibilityRole="button"
                accessibilityState={{ selected: chosen }}
                accessibilityLabel={`${desktop.name}, ${desktop.pairingOpen ? 'pairing open' : 'pairing closed'}`}
                onPress={() => onChoose(desktop)}
                style={{
                  minHeight: 48,
                  flexDirection: 'row',
                  alignItems: 'center',
                  justifyContent: 'space-between',
                  gap: 12,
                }}
              >
                <View style={{ flex: 1 }}>
                  <Text style={{ color: theme.color.ink, fontSize: 15, fontWeight: '600' }}>
                    {desktop.name}
                  </Text>
                  <Meta>
                    {desktop.pairingOpen
                      ? chosen
                        ? 'Pairing open. Enter its six-digit code below.'
                        : 'Pairing open'
                      : 'Pairing closed. Press Pair a phone on the desktop.'}
                  </Meta>
                </View>
                {chosen ? (
                  <Text style={{ color: theme.color.ink, fontSize: 17, fontWeight: '600' }}>✓</Text>
                ) : null}
              </Pressable>
            )
          })
        : null}
      {outcome !== 'searching' ? (
        <Button label="Search again" variant="secondary" height={44} onPress={onSearch} />
      ) : null}
    </View>
  )
}
