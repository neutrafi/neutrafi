import { closePinnedSocket, connectPinnedSocket } from '../native'
import { PinnedWebSocketTransport } from '../pinnedTransport'

const mockListeners = new Map<string, (event: { id: string; reason?: string }) => void>()

jest.mock('../native', () => ({
  addPinnedListener: jest.fn((event: string, handler: (payload: { id: string }) => void) => {
    mockListeners.set(event, handler)
    return () => mockListeners.delete(event)
  }),
  closePinnedSocket: jest.fn(),
  connectPinnedSocket: jest.fn(async () => undefined),
  isMicStreamAvailable: () => true,
  isNativeTransportAvailable: () => true,
  stopPinnedMicStream: jest.fn(),
}))

test('a socket that ended by itself is given back to the native side', async () => {
  const pin = `sha256:${'9f'.repeat(32)}`
  const transport = new PinnedWebSocketTransport('wss://192.168.1.24:47931/v1', pin)
  await transport.open()
  const [id] = (connectPinnedSocket as jest.Mock).mock.calls[0]
  mockListeners.get('onClose')!({ id, reason: 'network lost' })
  transport.close()
  expect(closePinnedSocket).toHaveBeenCalledWith(id)
})
