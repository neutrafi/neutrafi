import AVFoundation
import CryptoKit
import ExpoModulesCore
import Foundation
import Security

/**
 * Local Expo module for Neutrafi Remote.
 *
 * - `connect` opens `wss://…` and verifies the DER leaf certificate SHA-256
 *   against the pairing pin before resolving. Self-signed desktop certificates
 *   are accepted only through that pin.
 * - `record` captures 48 kHz mono float32 with AVAudioEngine and returns the
 *   little-endian bytes as base64 for the NFRP `capture_upload` path.
 */
public class PinnedWebSocketModule: Module {
  private var sockets: [String: PinnedSocket] = [:]
  private var recorder: PinnedAudioRecorder?
  private let lock = NSLock()

  public func definition() -> ModuleDefinition {
    Name("NeutrafiPinnedWs")
    Events("onMessage", "onClose")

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
      self.lock.unlock()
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
  }

  private func socket(_ id: String) -> PinnedSocket? {
    lock.lock()
    defer { lock.unlock() }
    return sockets[id]
  }
}

private final class PinnedSocket: NSObject, URLSessionWebSocketDelegate {
  private let id: String
  private let expectedPin: String
  private let emit: (String, [String: Any?]) -> Void
  private let stateLock = NSLock()
  private var session: URLSession?
  private var task: URLSessionWebSocketTask?
  private var connectPromise: Promise?
  private var opened = false
  private var finished = false
  private var pinFailed = false

  init(id: String, fingerprint: String, emit: @escaping (String, [String: Any?]) -> Void) {
    self.id = id
    self.expectedPin = fingerprint.lowercased()
    self.emit = emit
  }

  func open(url: String, promise: Promise) {
    guard expectedPin.range(of: #"^sha256:[0-9a-f]{64}$"#, options: .regularExpression) != nil else {
      promise.reject("invalid_argument", "The certificate pin must be sha256:<64 lowercase hex>.")
      return
    }
    guard let parsed = URL(string: url), parsed.scheme == "wss" else {
      promise.reject("invalid_argument", "The desktop URL must be a wss:// URL.")
      return
    }
    stateLock.lock()
    connectPromise = promise
    stateLock.unlock()

    let configuration = URLSessionConfiguration.default
    configuration.timeoutIntervalForRequest = 10
    configuration.timeoutIntervalForResource = 30
    configuration.waitsForConnectivity = false
    let session = URLSession(configuration: configuration, delegate: self, delegateQueue: nil)
    let task = session.webSocketTask(with: parsed)
    self.session = session
    self.task = task
    task.resume()
    receive()
  }

  func send(_ text: String) {
    task?.send(.string(text)) { [weak self] error in
      if error != nil {
        self?.finish(reason: "send failed")
      }
    }
  }

  func close() {
    finish(reason: "closed")
  }

  private func receive() {
    task?.receive { [weak self] result in
      guard let self else { return }
      switch result {
      case .success(let message):
        switch message {
        case .string(let text):
          self.emit("onMessage", ["id": self.id, "data": text])
        case .data(let data):
          // v1 carries control JSON in text frames; binary is reserved.
          self.emit("onMessage", ["id": self.id, "data": data.base64EncodedString()])
        @unknown default:
          break
        }
        self.receive()
      case .failure(let error):
        self.finish(reason: error.localizedDescription)
      }
    }
  }

  private func finish(reason: String) {
    stateLock.lock()
    if finished {
      stateLock.unlock()
      return
    }
    finished = true
    let promise = connectPromise
    connectPromise = nil
    let wasOpened = opened
    stateLock.unlock()

    if !wasOpened, !pinFailed {
      promise?.reject("connection_failed", reason)
    }
    task?.cancel(with: .normalClosure, reason: nil)
    session?.invalidateAndCancel()
    task = nil
    session = nil
    emit("onClose", ["id": id, "reason": reason])
  }

  private func settleOpen() {
    stateLock.lock()
    if opened || finished {
      stateLock.unlock()
      return
    }
    opened = true
    let promise = connectPromise
    connectPromise = nil
    stateLock.unlock()
    promise?.resolve(nil)
  }

  private func rejectOnce(code: String, message: String) {
    stateLock.lock()
    let promise = connectPromise
    connectPromise = nil
    pinFailed = true
    finished = true
    stateLock.unlock()
    promise?.reject(code, message)
    task?.cancel(with: .policyViolation, reason: nil)
    session?.invalidateAndCancel()
  }

  func urlSession(
    _ session: URLSession,
    webSocketTask: URLSessionWebSocketTask,
    didOpenWithProtocol protocol: String?
  ) {
    settleOpen()
  }

  func urlSession(
    _ session: URLSession,
    webSocketTask: URLSessionWebSocketTask,
    didCloseWith closeCode: URLSessionWebSocketTask.CloseCode,
    reason: Data?
  ) {
    finish(reason: reason.flatMap { String(data: $0, encoding: .utf8) } ?? "closed")
  }

  func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
    finish(reason: error?.localizedDescription ?? "closed")
  }

  func urlSession(
    _ session: URLSession,
    didReceive challenge: URLAuthenticationChallenge,
    completionHandler: @escaping (URLSession.AuthChallengeDisposition, URLCredential?) -> Void
  ) {
    guard challenge.protectionSpace.authenticationMethod == NSURLAuthenticationMethodServerTrust else {
      completionHandler(.performDefaultHandling, nil)
      return
    }
    guard let trust = challenge.protectionSpace.serverTrust,
          let certificate = SecTrustGetCertificateAtIndex(trust, 0) else {
      completionHandler(.cancelAuthenticationChallenge, nil)
      rejectOnce(code: "pin_mismatch", message: "The desktop did not present a certificate.")
      return
    }
    let data = SecCertificateCopyData(certificate) as Data
    let digest = SHA256.hash(data: data)
    let pin = "sha256:" + digest.map { String(format: "%02x", $0) }.joined()
    if pin == expectedPin {
      completionHandler(.useCredential, URLCredential(trust: trust))
    } else {
      completionHandler(.cancelAuthenticationChallenge, nil)
      rejectOnce(
        code: "pin_mismatch",
        message: "The desktop certificate does not match the pairing pin. Re-pair on the desktop."
      )
    }
  }
}

private final class PinnedAudioRecorder {
  private let id: String
  private let targetFormat: AVAudioFormat?
  private let lock = NSLock()
  private var engine: AVAudioEngine?
  private var converter: AVAudioConverter?
  private var samples: [Float] = []
  private var promise: Promise?
  private var finished = false

  init(id: String) {
    self.id = id
    self.targetFormat = AVAudioFormat(
      commonFormat: .pcmFormatFloat32,
      sampleRate: 48_000,
      channels: 1,
      interleaved: false
    )
  }

  func record(durationMs: Int, promise: Promise, onFinish: @escaping () -> Void) {
    self.promise = promise
    guard targetFormat != nil else {
      reject(code: "capture_failed", message: "Cannot create a 48 kHz mono float32 format.")
      onFinish()
      return
    }
    AVAudioSession.sharedInstance().requestRecordPermission { [weak self] granted in
      guard let self else { return }
      guard granted else {
        self.reject(code: "permission_denied", message: "Microphone permission was denied.")
        onFinish()
        return
      }
      do {
        let session = AVAudioSession.sharedInstance()
        try session.setCategory(.record, mode: .measurement, options: [])
        try session.setPreferredSampleRate(48_000)
        try session.setActive(true)
        let engine = AVAudioEngine()
        self.engine = engine
        let input = engine.inputNode
        let inputFormat = input.outputFormat(forBus: 0)
        if let target = self.targetFormat {
          self.converter = AVAudioConverter(from: inputFormat, to: target)
        }
        input.installTap(onBus: 0, bufferSize: 4_096, format: inputFormat) { [weak self] buffer, _ in
          self?.append(buffer)
        }
        engine.prepare()
        try engine.start()
        let delay = max(10, durationMs)
        DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(delay)) { [weak self] in
          self?.finish(onFinish: onFinish)
        }
      } catch {
        self.reject(code: "capture_failed", message: "Microphone capture failed: \(error)")
        onFinish()
      }
    }
  }

  func cancel() {
    stopEngine()
    lock.lock()
    let pending = promise
    promise = nil
    finished = true
    lock.unlock()
    pending?.resolve("")
  }

  private func append(_ buffer: AVAudioPCMBuffer) {
    guard let target = targetFormat, let converter else { return }
    let ratio = target.sampleRate / buffer.format.sampleRate
    let capacity = AVAudioFrameCount(Double(buffer.frameLength) * ratio + 1_024)
    guard let converted = AVAudioPCMBuffer(pcmFormat: target, frameCapacity: capacity) else {
      return
    }
    var supplied = false
    var conversionError: NSError?
    let inputBlock: AVAudioConverterInputBlock = { _, status in
      if supplied {
        status.pointee = .noDataNow
        return nil
      }
      supplied = true
      status.pointee = .haveData
      return buffer
    }
    converter.convert(to: converted, error: &conversionError, withInputFrom: inputBlock)
    guard conversionError == nil, let channel = converted.floatChannelData?[0] else { return }
    let count = Int(converted.frameLength)
    let values = UnsafeBufferPointer(start: channel, count: count)
    lock.lock()
    if !finished {
      samples.append(contentsOf: values)
    }
    lock.unlock()
  }

  private func finish(onFinish: @escaping () -> Void) {
    stopEngine()
    lock.lock()
    if finished {
      lock.unlock()
      return
    }
    finished = true
    let captured = samples
    samples.removeAll()
    let pending = promise
    promise = nil
    lock.unlock()

    if captured.isEmpty {
      pending?.reject("capture_empty", "No microphone samples were captured.")
    } else {
      let data = captured.withUnsafeBufferPointer { buffer -> Data in
        guard let base = buffer.baseAddress else { return Data() }
        return Data(bytes: base, count: buffer.count * MemoryLayout<Float>.stride)
      }
      pending?.resolve(data.base64EncodedString())
    }
    onFinish()
  }

  private func stopEngine() {
    if let engine {
      engine.inputNode.removeTap(onBus: 0)
      engine.stop()
    }
    engine = nil
    converter = nil
    try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
  }

  private func reject(code: String, message: String) {
    lock.lock()
    let pending = promise
    promise = nil
    finished = true
    lock.unlock()
    pending?.reject(code, message)
  }
}
