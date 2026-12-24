import AVFoundation
import CryptoKit
import Dispatch
import ExpoModulesCore
import Foundation
import Security
import UIKit

/**
 * Local Expo module for Neutrafi Remote.
 *
 * - `connect` opens `wss://…` and verifies the DER leaf certificate SHA-256
 *   against the pairing pin before resolving. Self-signed desktop certificates
 *   are accepted only through that pin.
 * - `record` captures 48 kHz mono float32 with AVAudioEngine and returns the
 *   little-endian bytes as base64 for the NFRP `capture_upload` path.
 * - `startMicStream` streams the same audio as binary `OVS1` frames for the
 *   v1.3 mic stream; `onMicStreamEnd` reports `final` or `failed`.
 */
public class PinnedWebSocketModule: Module {
  private var sockets: [String: PinnedSocket] = [:]
  private var recorder: PinnedAudioRecorder?
  private var streamers: [String: MicStreamer] = [:]
  private let lock = NSLock()

  public func definition() -> ModuleDefinition {
    Name("NeutrafiPinnedWs")
    Events("onMessage", "onClose", "onMicStreamEnd")

    AsyncFunction("connect") { (id: String, url: String, fingerprint: String, promise: Promise) in
      let socket = PinnedSocket(id: id, fingerprint: fingerprint) { [weak self] event, body in
        self?.sendEvent(event, body)
      }
      self.lock.lock()
      let previous = self.sockets.updateValue(socket, forKey: id)
      self.lock.unlock()
      previous?.close()
      socket.open(url: url, promise: promise)
    }

    Function("send") { (id: String, text: String) in
      self.socket(id)?.send(text)
    }

    Function("close") { (id: String) in
      self.lock.lock()
      let socket = self.sockets.removeValue(forKey: id)
      let streamer = self.streamers.removeValue(forKey: id)
      self.lock.unlock()
      streamer?.stop()
      socket?.close()
    }

    AsyncFunction("record") { (id: String, durationMs: Int, promise: Promise) in
      let recorder = PinnedAudioRecorder(id: id)
      self.lock.lock()
      self.recorder = recorder
      self.lock.unlock()
      recorder.record(durationMs: durationMs, promise: promise) { [weak self] in
        self?.lock.lock()
        if self?.recorder === recorder {
          self?.recorder = nil
        }
        self?.lock.unlock()
      }
    }

    Function("stopRecording") { (_: String) in
      self.lock.lock()
      let recorder = self.recorder
      self.recorder = nil
      self.lock.unlock()
      recorder?.cancel()
    }

    AsyncFunction("startMicStream") {
      (id: String, streamNo: Int, frameSamples: Int, maxSeconds: Int, promise: Promise) in
      guard (1...65_535).contains(streamNo), (480...4_800).contains(frameSamples),
            (1...900).contains(maxSeconds) else {
        promise.reject("invalid_argument", "The mic stream request is out of range.")
        return
      }
      guard let socket = self.socket(id) else {
        promise.reject("not_connected", "The desktop connection is not open.")
        return
      }
      let streamer = MicStreamer(
        streamNo: streamNo,
        frameSamples: frameSamples,
        maxSeconds: maxSeconds,
        socket: socket
      )
      streamer.onEnd = { [weak self, weak streamer] reason in
        guard let self else { return }
        self.lock.lock()
        if let streamer, self.streamers[id] === streamer {
          self.streamers.removeValue(forKey: id)
        }
        self.lock.unlock()
        self.sendEvent("onMicStreamEnd", ["id": id, "streamNo": streamNo, "reason": reason])
      }
      self.lock.lock()
      let previous = self.streamers.updateValue(streamer, forKey: id)
      self.lock.unlock()
      previous?.stop()
      streamer.start(promise: promise)
    }

    Function("stopMicStream") { (id: String) in
      self.lock.lock()
      let streamer = self.streamers.removeValue(forKey: id)
      self.lock.unlock()
      streamer?.stop()
    }

    AsyncFunction("browse") { (timeoutMs: Int, promise: Promise) in
      DesktopBrowser().browse(timeoutMs: min(max(timeoutMs, 500), 10_000), promise: promise)
    }

    // 32 random bytes as hex for the check number of a pairing (protocol §6.1). The app
    // refuses any other length, so a random source that fails ends the pairing.
    Function("randomNonce") { () -> String in
      var bytes = [UInt8](repeating: 0, count: 32)
      guard SecRandomCopyBytes(kSecRandomDefault, bytes.count, &bytes) == errSecSuccess else {
        return ""
      }
      return bytes.map { String(format: "%02x", $0) }.joined()
    }

    // Keeps the screen awake while a survey locates or measures (D22). UIKit is main-thread only.
    Function("keepAwake") { (on: Bool) in
      DispatchQueue.main.async {
        UIApplication.shared.isIdleTimerDisabled = on
      }
    }
  }

  private func socket(_ id: String) -> PinnedSocket? {
    lock.lock()
    defer { lock.unlock() }
    return sockets[id]
  }
}
