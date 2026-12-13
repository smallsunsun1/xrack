/// Use one buffer per remote stream, serialized by the host's playout task.
/// Call nextFrame every 10 ms. A missing packet becomes silence after prefill.
public struct XRackVoiceJitterBuffer: Sendable {
    private let prefill: Int
    private let capacity: UInt64
    private var pending: [UInt64: XRackVoiceFrame] = [:]
    private var next: UInt64?
    private var started = false
    private var gaps = 0
    public private(set) var concealedFrames = 0
    public private(set) var droppedFrames = 0

    public init(prefill: Int = 3, capacity: Int = 32) {
        precondition(prefill > 0 && prefill <= capacity && capacity <= 512)
        self.prefill = prefill
        self.capacity = UInt64(capacity)
    }

    public mutating func reset() {
        self = Self(prefill: prefill, capacity: Int(capacity))
    }

    @discardableResult
    public mutating func offer(_ frame: XRackVoiceFrame) throws -> Bool {
        let sequence = frame.sequence
        guard sequence < UInt64.max, frame.samples.count == XRackVoiceCapture.samplesPerFrame,
              frame.samples.allSatisfy(\.isFinite) else {
            throw XRackError(message: "Invalid voice frame")
        }
        let cursor = next ?? pending.keys.min() ?? sequence
        if pending[sequence] != nil ||
            (sequence < cursor && (next != nil || (pending.keys.max() ?? cursor) - sequence >= capacity)) {
            droppedFrames += 1
            return false
        }
        if sequence >= cursor && sequence - cursor >= capacity {
            droppedFrames += pending.count
            pending.removeAll(keepingCapacity: true)
            started = false
            gaps = 0
            next = sequence
        }
        pending[sequence] = frame
        return true
    }

    public mutating func nextFrame() -> XRackVoiceFrame? {
        guard let index = next ?? pending.keys.min(), index < UInt64.max, started || pending.count >= prefill else { return nil }
        next = index + 1
        started = true
        if let frame = pending.removeValue(forKey: index) {
            gaps = 0
            return frame
        }
        concealedFrames += 1
        gaps += 1
        if gaps >= prefill && pending.isEmpty {
            started = false
            gaps = 0
        }
        return XRackVoiceFrame(sequence: index, samples: Array(repeating: 0, count: XRackVoiceCapture.samplesPerFrame))
    }
}
