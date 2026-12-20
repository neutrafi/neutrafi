import CryptoKit
import Dispatch
import ExpoModulesCore
import Foundation
import Security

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

final class PinnedSocket: NSObject, URLSessionWebSocketDelegate {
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
