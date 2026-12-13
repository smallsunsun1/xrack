import XRackMobileCore

/// One buffer per stream, serialized by the playout task. Array storage
/// preserves Swift value semantics without retaining foreign pointers.
public struct XRackVoiceJitterBuffer: Sendable {
    private let prefill: Int
    private var state: [UInt64]
    private var frames: [XRackVoiceFrame?]
    public var concealedFrames: Int { Int(clamping: state[2]) }
    public var droppedFrames: Int { Int(clamping: state[3]) }

    public init(prefill: Int = 3, capacity: Int = 32) {
        precondition(prefill > 0 && prefill <= capacity && capacity <= 512)
        self.prefill = prefill
        state = Array(repeating: 0, count: 4 + capacity)
        frames = Array(repeating: nil, count: capacity)
    }

    public mutating func reset() {
        self = Self(prefill: prefill, capacity: frames.count)
    }

    private mutating func schedule(_ sequence: UInt64) -> Int {
        let threshold = prefill
        return state.withUnsafeMutableBufferPointer {
            Int(xrack_ios_voice_schedule($0.baseAddress, $0.count, threshold, sequence))
        }
    }

    @discardableResult
    public mutating func offer(_ frame: XRackVoiceFrame) throws -> Bool {
        guard frame.sequence < UInt64.max, frame.samples.count == XRackVoiceCapture.samplesPerFrame,
              frame.samples.allSatisfy(\.isFinite) else {
            throw XRackError(message: "Invalid voice frame")
        }
        let slot = schedule(frame.sequence)
        if slot < 0 { return false }
        frames[slot] = frame
        return true
    }

    public mutating func nextFrame() -> XRackVoiceFrame? {
        let slot = schedule(.max)
        if slot == -1 { return nil }
        if slot == -2 {
            return XRackVoiceFrame(sequence: state[0] - 1,
                samples: Array(repeating: 0, count: XRackVoiceCapture.samplesPerFrame))
        }
        defer { frames[slot] = nil }
        return frames[slot]
    }
}
