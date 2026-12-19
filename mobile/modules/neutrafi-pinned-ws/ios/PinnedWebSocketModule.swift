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

    // Keeps the screen awake during a survey capture (D22). UIKit is main-thread only.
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

private func parsePin(_ fingerprint: String) -> [UInt8]? {
  let normalized = fingerprint.lowercased()
  guard normalized.hasPrefix("sha256:") else { return nil }
  let hex = Array(normalized.dropFirst(7).utf8)
  guard hex.count == 64 else { return nil }
  let isHex = hex.allSatisfy { byte in
    (byte >= 48 && byte <= 57) || (byte >= 97 && byte <= 102)
  }
  guard isHex else { return nil }
  func nibble(_ byte: UInt8) -> UInt8 {
    byte <= 57 ? byte - 48 : byte - 97 + 10
  }
  return stride(from: 0, to: 64, by: 2).map { index in
    (nibble(hex[index]) << 4) | nibble(hex[index + 1])
  }
}

private final class PinnedSocket: NSObject, URLSessionWebSocketDelegate {
  private let id: String
  private let expectedPinBytes: [UInt8]?
  private let emit: (String, [String: Any?]) -> Void
  private let stateLock = NSLock()
  private var session: URLSession?
  private var task: URLSessionWebSocketTask?
  private var connectPromise: Promise?
  private var opened = false
  private var finished = false
  private var pinFailed = false
  private var pingTimer: DispatchSourceTimer?
  private var lastActivity = Date()

  init(id: String, fingerprint: String, emit: @escaping (String, [String: Any?]) -> Void) {
    self.id = id
    self.expectedPinBytes = parsePin(fingerprint)
    self.emit = emit
  }

  func open(url: String, promise: Promise) {
    guard expectedPinBytes != nil else {
      promise.reject("invalid_argument", "The certificate pin must be sha256:<64 lowercase hex>.")
      return
    }
    guard let parsed = URL(string: url), parsed.scheme == "wss" else {
      promise.reject("invalid_argument", "The desktop URL must be a wss:// URL.")
      return
    }
    stateLock.lock()
    connectPromise = promise
    lastActivity = Date()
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

  /// Send one binary frame; `completion` reports whether it was handed to the socket.
  func sendData(_ data: Data, completion: @escaping (Bool) -> Void) {
    guard let task else {
      completion(false)
      return
    }
    task.send(.data(data)) { error in
      completion(error == nil)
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
        self.touch()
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
    pingTimer?.cancel()
    pingTimer = nil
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
    lastActivity = Date()
    stateLock.unlock()
    promise?.resolve(nil)
    startPingTimer()
  }

  private func touch() {
    stateLock.lock()
    if !finished {
      lastActivity = Date()
    }
    stateLock.unlock()
  }

  private func startPingTimer() {
    let timer = DispatchSource.makeTimerSource(queue: DispatchQueue.global(qos: .utility))
    timer.schedule(deadline: .now() + 10, repeating: 10)
    timer.setEventHandler { [weak self] in
      self?.pingTick()
    }
    stateLock.lock()
    if finished || pingTimer != nil {
      stateLock.unlock()
      timer.cancel()
      return
    }
    pingTimer = timer
    stateLock.unlock()
    timer.resume()
  }

  private func pingTick() {
    stateLock.lock()
    if finished {
      stateLock.unlock()
      return
    }
    let elapsed = Date().timeIntervalSince(lastActivity)
    let current = task
    stateLock.unlock()
    if elapsed >= 30 {
      finish(reason: "ping timeout")
      return
    }
    current?.sendPing { [weak self] error in
      guard let self else { return }
      if error != nil {
        self.finish(reason: "ping failed")
      } else {
        self.touch()
      }
    }
  }

  private func rejectOnce(code: String, message: String) {
    stateLock.lock()
    let promise = connectPromise
    connectPromise = nil
    pinFailed = true
    finished = true
    pingTimer?.cancel()
    pingTimer = nil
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
    let digest = [UInt8](SHA256.hash(data: data))
    guard let expected = expectedPinBytes else {
      completionHandler(.cancelAuthenticationChallenge, nil)
      rejectOnce(code: "invalid_argument", message: "The certificate pin must be sha256:<64 lowercase hex>.")
      return
    }
    var difference: UInt8 = 0
    for index in 0..<digest.count {
      difference |= digest[index] ^ expected[index]
    }
    if digest.count == expected.count && difference == 0 {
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

/**
 * The app's one audio session, shared by the recorder and the mic stream.
 * Deactivating it stops every engine that still runs, so it only goes inactive
 * when the last user ends: recording a spot must not end live locating.
 */
private enum MicSession {
  private static let lock = NSLock()
  private static var users = 0

  static func begin() throws {
    lock.lock()
    defer { lock.unlock() }
    let session = AVAudioSession.sharedInstance()
    if users == 0 {
      try session.setCategory(.record, mode: .measurement, options: [])
      try session.setPreferredSampleRate(48_000)
    }
    try session.setActive(true)
    users += 1
  }

  static func end() {
    lock.lock()
    defer { lock.unlock() }
    users -= 1
    if users == 0 {
      try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
    }
  }
}

private final class PinnedAudioRecorder {
  private let id: String
  private let targetFormat: AVAudioFormat?
  private let lock = NSLock()
  private var engine: AVAudioEngine?
  private var holdsSession = false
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
        try MicSession.begin()
        self.lock.lock()
        self.holdsSession = true
        self.lock.unlock()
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
        self.stopEngine()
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
    lock.lock()
    let held = holdsSession
    holdsSession = false
    lock.unlock()
    if held {
      MicSession.end()
    }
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

/// Drop whole frames while more than about 2 s of audio waits to be sent (§8.6).
private let maxQueuedBytes = 48_000 * 4 * 2

/**
 * Continuous 48 kHz mono float32 capture sent as binary `OVS1` frames
 * (protocol v1.3 §8.6). `onEnd` reports `final` after maxSeconds or `failed`;
 * it is not called after `stop()`.
 */
private final class MicStreamer {
  private let streamNo: Int
  private let frameSamples: Int
  private let maxSamples: Int
  private let socket: PinnedSocket
  private let targetFormat: AVAudioFormat?
  private let lock = NSLock()
  private var engine: AVAudioEngine?
  private var holdsSession = false
  private var converter: AVAudioConverter?
  private var pending: [Float] = []
  private var firstSample = 0
  private var queuedBytes = 0
  private var stopped = false
  var onEnd: ((String) -> Void)?

  init(streamNo: Int, frameSamples: Int, maxSeconds: Int, socket: PinnedSocket) {
    self.streamNo = streamNo
    self.frameSamples = frameSamples
    self.maxSamples = 48_000 * maxSeconds
    self.socket = socket
    self.targetFormat = AVAudioFormat(
      commonFormat: .pcmFormatFloat32,
      sampleRate: 48_000,
      channels: 1,
      interleaved: false
    )
  }

  func start(promise: Promise) {
    AVAudioSession.sharedInstance().requestRecordPermission { [weak self] granted in
      guard let self else { return }
      guard granted else {
        promise.reject("permission_denied", "Microphone permission was denied.")
        return
      }
      self.lock.lock()
      let cancelled = self.stopped
      self.lock.unlock()
      if cancelled {
        promise.reject("capture_failed", "The mic stream was stopped before it started.")
        return
      }
      do {
        try MicSession.begin()
        self.lock.lock()
        self.holdsSession = true
        self.lock.unlock()
        let engine = AVAudioEngine()
        let input = engine.inputNode
        let inputFormat = input.outputFormat(forBus: 0)
        guard let target = self.targetFormat,
              let converter = AVAudioConverter(from: inputFormat, to: target) else {
          self.stopEngine()
          promise.reject("capture_failed", "Cannot convert the microphone to 48 kHz mono float32.")
          return
        }
        self.lock.lock()
        self.engine = engine
        self.converter = converter
        self.lock.unlock()
        input.installTap(onBus: 0, bufferSize: 4_096, format: inputFormat) { [weak self] buffer, _ in
          self?.append(buffer)
        }
        engine.prepare()
        try engine.start()
        self.lock.lock()
        let stoppedWhileStarting = self.stopped
        self.lock.unlock()
        if stoppedWhileStarting {
          self.stopEngine()
        }
        promise.resolve(nil)
      } catch {
        self.stopEngine()
        promise.reject("capture_failed", "Microphone capture failed: \(error)")
      }
    }
  }

  func stop() {
    lock.lock()
    stopped = true
    lock.unlock()
    DispatchQueue.main.async { [self] in
      stopEngine()
    }
  }

  private func append(_ buffer: AVAudioPCMBuffer) {
    guard let values = convert(buffer) else { return }
    var frames: [Data] = []
    var ended: String?
    lock.lock()
    if stopped {
      lock.unlock()
      return
    }
    pending.append(contentsOf: values)
    while !stopped {
      let count = min(frameSamples, maxSamples - firstSample)
      if pending.count < count { break }
      let final = count == maxSamples - firstSample
      let frame = micFrame(
        streamNo: streamNo,
        firstSample: firstSample,
        samples: pending[0..<count],
        final: final
      )
      pending.removeFirst(count)
      firstSample += count
      // The final frame is never dropped, so the desktop sees the end.
      if final || queuedBytes <= maxQueuedBytes {
        queuedBytes += frame.count
        frames.append(frame)
      }
      if final {
        stopped = true
        ended = "final"
      }
    }
    lock.unlock()
    for frame in frames {
      socket.sendData(frame) { [weak self] sent in
        self?.sent(bytes: frame.count, ok: sent)
      }
    }
    if let ended {
      DispatchQueue.main.async { [self] in
        stopEngine()
      }
      onEnd?(ended)
    }
  }

  private func sent(bytes: Int, ok: Bool) {
    lock.lock()
    queuedBytes -= bytes
    let failed = !ok && !stopped
    if failed {
      stopped = true
    }
    lock.unlock()
    if failed {
      DispatchQueue.main.async { [self] in
        stopEngine()
      }
      onEnd?("failed")
    }
  }

  private func convert(_ buffer: AVAudioPCMBuffer) -> [Float]? {
    lock.lock()
    let converter = self.converter
    lock.unlock()
    guard let target = targetFormat, let converter else { return nil }
    let ratio = target.sampleRate / buffer.format.sampleRate
    let capacity = AVAudioFrameCount(Double(buffer.frameLength) * ratio + 1_024)
    guard let converted = AVAudioPCMBuffer(pcmFormat: target, frameCapacity: capacity) else {
      return nil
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
    guard conversionError == nil, let channel = converted.floatChannelData?[0] else { return nil }
    return Array(UnsafeBufferPointer(start: channel, count: Int(converted.frameLength)))
  }

  private func stopEngine() {
    lock.lock()
    let engine = self.engine
    self.engine = nil
    self.converter = nil
    let held = holdsSession
    holdsSession = false
    lock.unlock()
    if let engine {
      engine.inputNode.removeTap(onBus: 0)
      engine.stop()
    }
    if held {
      MicSession.end()
    }
  }
}

/// One `OVS1` frame: 32-byte little-endian header, then f32le samples.
private func micFrame(
  streamNo: Int,
  firstSample: Int,
  samples: ArraySlice<Float>,
  final: Bool
) -> Data {
  var data = Data(capacity: 32 + samples.count * 4)
  data.append(contentsOf: Array("OVS1".utf8))
  appendLittleEndian(&data, UInt32(32))
  appendLittleEndian(&data, UInt32(streamNo))
  appendLittleEndian(&data, UInt32(final ? 1 : 0))
  appendLittleEndian(&data, UInt64(firstSample))
  appendLittleEndian(&data, Int64(Date().timeIntervalSince1970 * 1_000))
  for sample in samples {
    appendLittleEndian(&data, sample.bitPattern)
  }
  return data
}

private func appendLittleEndian<T: FixedWidthInteger>(_ data: inout Data, _ value: T) {
  withUnsafeBytes(of: value.littleEndian) { data.append(contentsOf: $0) }
}
