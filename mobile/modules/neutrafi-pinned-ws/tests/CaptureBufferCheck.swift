/// Run on a Mac by `src/protocol/__tests__/captureBuffer.test.ts`.
@main
enum CaptureBufferCheck {
  static func main() {
    // 9 520 ms, the desktop's usual request, in the uneven buffers of a phone.
    var recording = CaptureBuffer(durationMs: 9_520)
    var next: Float = 0
    var filled = 0
    var buffers = 0
    while buffers < 200 {
      let size = [4_096, 4_459, 4_800][buffers % 3]
      let values = (0..<size).map { next + Float($0) }
      next += Float(size)
      buffers += 1
      if values.withUnsafeBufferPointer({ recording.append($0) }) { filled += 1 }
    }
    precondition(filled == 1, "full \(filled) times")
    precondition(recording.isFull)
    precondition(recording.samples.count == 456_960, "\(recording.samples.count) samples")
    precondition(recording.samples.last == 456_959, "samples lost or repeated")

    // A microphone that stops early leaves it short.
    var short = CaptureBuffer(durationMs: 1_000)
    let some = [Float](repeating: 0.1, count: 47_999)
    precondition(!some.withUnsafeBufferPointer { short.append($0) })
    precondition(!short.isFull)
    print("ok")
  }
}
