import AVFoundation
import Dispatch
import ExpoModulesCore
import Foundation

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

/**
 * Calls `onLoss` on the main queue when the microphone stops by itself: a call
 * takes it, or the input changes. iOS stops the engine then without an error,
 * so nothing else says that no more samples come. Watches until it is released.
 */
private final class MicWatch {
  private var observers: [NSObjectProtocol] = []

  init(engine: AVAudioEngine, onLoss: @escaping () -> Void) {
    let center = NotificationCenter.default
    observers.append(
      center.addObserver(
        forName: AVAudioSession.interruptionNotification,
        object: nil,
        queue: .main
      ) { note in
        let type = note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt
        if type == AVAudioSession.InterruptionType.began.rawValue {
          onLoss()
        }
      }
    )
    observers.append(
      center.addObserver(
        forName: .AVAudioEngineConfigurationChange,
        object: engine,
        queue: .main
      ) { [weak engine] _ in
        if engine?.isRunning == false {
          onLoss()
        }
      }
    )
  }

  deinit {
    for observer in observers {
      NotificationCenter.default.removeObserver(observer)
    }
  }
}

private let micStopped =
  "The microphone stopped, for example for a call. Join the survey again to continue."

/// How much longer than its length a recording may take: a microphone starts late.
private let lateStartMs = 3_000

final class PinnedAudioRecorder {
  private let id: String
  private let targetFormat: AVAudioFormat?
  private let lock = NSLock()
  private var engine: AVAudioEngine?
  private var watch: MicWatch?
  private var holdsSession = false
  private var converter: AVAudioConverter?
  private var recording = CaptureBuffer(durationMs: 0)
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
    recording = CaptureBuffer(durationMs: durationMs)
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
      // Cancelled while iOS asked for the microphone.
      if self.isFinished { return }
      do {
        try MicSession.begin()
        self.lock.lock()
        self.holdsSession = true
        self.lock.unlock()
        let engine = AVAudioEngine()
        let input = engine.inputNode
        let inputFormat = input.outputFormat(forBus: 0)
        // Without a microphone the rate is 0, and a tap on such an input ends the app.
        guard inputFormat.sampleRate > 0,
              let target = self.targetFormat,
              let converter = AVAudioConverter(from: inputFormat, to: target) else {
          self.stopEngine()
          self.reject(
            code: "capture_failed",
            message: "Cannot convert the microphone to 48 kHz mono float32."
          )
          onFinish()
          return
        }
        let watch = MicWatch(engine: engine) { [weak self] in
          self?.stopEngine()
          self?.reject(code: "capture_failed", message: micStopped)
          onFinish()
        }
        self.lock.lock()
        self.engine = engine
        self.watch = watch
        self.converter = converter
        self.lock.unlock()
        input.installTap(onBus: 0, bufferSize: 4_096, format: inputFormat) { [weak self] buffer, _ in
          self?.append(buffer, onFinish: onFinish)
        }
        engine.prepare()
        try engine.start()
        if self.isFinished {
          self.stopEngine()
          return
        }
        // The samples end the recording. This only ends one whose samples stay away.
        let limit = durationMs + lateStartMs
        DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(limit)) { [weak self] in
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
    lock.lock()
    let pending = promise
    promise = nil
    finished = true
    lock.unlock()
    stopEngine()
    pending?.resolve("")
  }

  private var isFinished: Bool {
    lock.lock()
    defer { lock.unlock() }
    return finished
  }

  private func append(_ buffer: AVAudioPCMBuffer, onFinish: @escaping () -> Void) {
    lock.lock()
    let converter = self.converter
    lock.unlock()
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
    let full = !finished && recording.append(values)
    lock.unlock()
    if full {
      DispatchQueue.main.async { [weak self] in
        self?.finish(onFinish: onFinish)
      }
    }
  }

  private func finish(onFinish: @escaping () -> Void) {
    stopEngine()
    lock.lock()
    if finished {
      lock.unlock()
      return
    }
    finished = true
    let captured = recording
    recording = CaptureBuffer(durationMs: 0)
    let pending = promise
    promise = nil
    lock.unlock()

    if captured.samples.isEmpty {
      pending?.reject("capture_empty", "No microphone samples were captured.")
    } else if !captured.isFull {
      pending?.reject("capture_failed", micStopped)
    } else {
      let data = captured.samples.withUnsafeBufferPointer { buffer -> Data in
        guard let base = buffer.baseAddress else { return Data() }
        return Data(bytes: base, count: buffer.count * MemoryLayout<Float>.stride)
      }
      pending?.resolve(data.base64EncodedString())
    }
    onFinish()
  }

  private func stopEngine() {
    lock.lock()
    let engine = self.engine
    self.engine = nil
    self.watch = nil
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
final class MicStreamer {
  private let streamNo: Int
  private let frameSamples: Int
  private let maxSamples: Int
  private let socket: PinnedSocket
  private let targetFormat: AVAudioFormat?
  private let lock = NSLock()
  private var engine: AVAudioEngine?
  private var watch: MicWatch?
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
        // Without a microphone the rate is 0, and a tap on such an input ends the app.
        guard inputFormat.sampleRate > 0,
              let target = self.targetFormat,
              let converter = AVAudioConverter(from: inputFormat, to: target) else {
          self.stopEngine()
          promise.reject("capture_failed", "Cannot convert the microphone to 48 kHz mono float32.")
          return
        }
        let watch = MicWatch(engine: engine) { [weak self] in
          self?.fail()
        }
        self.lock.lock()
        self.engine = engine
        self.watch = watch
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
    lock.unlock()
    if !ok {
      fail()
    }
  }

  /// End the stream because no more audio can come or go.
  private func fail() {
    lock.lock()
    let ended = stopped
    stopped = true
    lock.unlock()
    if ended { return }
    DispatchQueue.main.async { [self] in
      stopEngine()
    }
    onEnd?("failed")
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
    self.watch = nil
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
