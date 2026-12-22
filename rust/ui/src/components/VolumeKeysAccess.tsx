import { VOLUME_KEYS_PERMISSION, type VolumeKeysPermission } from '@/lib/volumeApi'

/**
 * What allowing the volume keys means and how to do it on this macOS version.
 * Shown beside every Allow button that calls `requestVolumeKeys`, so nobody is
 * sent to System Settings, or asked by macOS, without an explanation.
 */
export function VolumeKeysAccess({ permission }: { permission: VolumeKeysPermission }) {
  const name = VOLUME_KEYS_PERMISSION[permission]
  const listens = permission === 'inputMonitoring'
  const steps = listens
    ? [
        `Press Allow. System Settings opens ${name}.`,
        'Switch Neutrafi on in the list. macOS may ask for Touch ID or your password.',
        'Press Quit & Reopen when macOS offers it. Neutrafi hears the keys after it starts again.',
      ]
    : permission === 'override'
      ? [
          `Press Allow. System Settings opens ${name}.`,
          'Press +, then choose Neutrafi under Recently Requested.',
          'Press Override System Protections, then press OK on each of the five warnings.',
          'Press Allow System & App Protection Override, then use Touch ID or your password.',
        ]
      : [
          `Press Allow. macOS asks, and System Settings opens ${name}.`,
          'Switch Neutrafi on in the list. macOS may ask for Touch ID or your password.',
        ]
  return (
    <>
      <ol className="my-1.5 list-decimal space-y-0.5 pl-5">
        {steps.map((step) => (
          <li key={step}>{step}</li>
        ))}
      </ol>
      <p>
        {listens
          ? 'Neutrafi listens to the volume and other media keys, never to what you type.'
          : 'Apple warns that this lets an app control your whole Mac. Neutrafi uses it only for the volume keys.'}{' '}
        Without it, the volume keys still work on outputs with their own volume.
      </p>
    </>
  )
}
