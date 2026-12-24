/**
 * The samples of one recording, cut to the exact length the desktop asked for.
 * Needs nothing of the phone, so `tests/CaptureBufferCheck.swift` checks it on a Mac.
 */
struct CaptureBuffer {
  private let wanted: Int
  private(set) var samples: [Float] = []

  /// Room for `durationMs` of 48 kHz audio.
  init(durationMs: Int) {
    wanted = max(0, durationMs) * 48
    samples.reserveCapacity(wanted)
  }

  var isFull: Bool { samples.count == wanted }

  /// Take what still fits. True once: for the values that make it full.
  mutating func append(_ values: UnsafeBufferPointer<Float>) -> Bool {
    if isFull { return false }
    samples.append(contentsOf: values.prefix(wanted - samples.count))
    return isFull
  }
}
