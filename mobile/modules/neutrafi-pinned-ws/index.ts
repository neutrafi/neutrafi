/**
 * Local Expo module surface.
 *
 * The app talks to this through `src/protocol/native.ts`; importing the module
 * directly is only useful in a development build.
 */
import { requireNativeModule } from 'expo'

export default requireNativeModule('NeutrafiPinnedWs')
