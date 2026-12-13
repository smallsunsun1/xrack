import UIKit
import XRackMobileCore

/// Ten milliseconds of 48 kHz mono PCM. A gap in sequence numbers indicates lost frames.
public struct XRackVoiceFrame: Sendable {
    public let sequence: UInt64
    public let samples: [Float]

    public init(sequence: UInt64, samples: [Float]) {
        self.sequence = sequence
        self.samples = samples
    }
}

/// Foreground microphone capture. Keep the capture alive while consuming its frames.
@MainActor public final class XRackVoiceCapture {
    public nonisolated static let sampleRate = 48_000
    public nonisolated static let samplesPerFrame = 480

    private let native: VoiceCaptureHandle
    private let lifecycle: XRackApplicationLifecycle

    private init(native: VoiceCaptureHandle, lifecycle: XRackApplicationLifecycle) {
        self.native = native
        self.lifecycle = lifecycle
        lifecycle.onBackground = { [weak self] in self?.stop() }
    }

    /// The host obtains microphone authorization before starting a capture from an active scene.
    public static func start(in scene: UIWindowScene) throws -> XRackVoiceCapture {
        guard scene.activationState == .foregroundActive else {
            throw XRackError(message: "Microphone capture requires an active window scene.")
        }
        guard try XRackMediaPermissions.status(.microphone) == .granted else {
            throw XRackError(message: "Microphone access is unavailable.")
        }
        let native = try VoiceCaptureHandle()
        return XRackVoiceCapture(native: native, lifecycle: XRackApplicationLifecycle(scene: scene))
    }

    /// Reads from a worker. Returns nil when capture stops.
    public func nextFrame() async throws -> XRackVoiceFrame? {
        let native = native
        while true {
            try Task.checkCancellation()
            let read = try await Task.detached(priority: .userInitiated) { try native.read() }.value
            try Task.checkCancellation()
            switch read {
            case .pending: continue
            case .frame(let frame): return frame
            case .finished: return nil
            }
        }
    }

    public func stop() {
        native.stop()
        lifecycle.cancel()
    }
}

private enum VoiceRead: Sendable {
    case frame(XRackVoiceFrame)
    case pending
    case finished
}

// The handle is immutable. Rust synchronizes reads and stops. A worker retains
// this object until its call returns, so deinit cannot free an in-use handle.
private final class VoiceCaptureHandle: @unchecked Sendable {
    private let pointer: OpaquePointer

    init() throws {
        guard let pointer = xrack_ios_voice_open() else { throw Self.error() }
        self.pointer = pointer
    }

    func read() throws -> VoiceRead {
        var samples = [Float](repeating: 0, count: XRackVoiceCapture.samplesPerFrame)
        var sequence: UInt64 = 0
        let result = samples.withUnsafeMutableBufferPointer {
            xrack_ios_voice_read(pointer, $0.baseAddress, $0.count, &sequence)
        }
        switch result {
        case 0: return .finished
        case 1: return .frame(XRackVoiceFrame(sequence: sequence, samples: samples))
        case 2: return .pending
        default: throw Self.error()
        }
    }

    func stop() { xrack_ios_voice_stop(pointer) }
    deinit { xrack_ios_voice_drop(pointer) }

    private static func error() -> XRackError {
        XRackError(message: xrack_last_error().map { String(cString: $0) } ?? "XRack microphone operation failed.")
    }
}

/// Records microphone input to a new WAV file and stops when its scene enters the background.
@MainActor public final class XRackVoiceRecorder {
    public struct Status: Sendable {
        public let samples: UInt64
        public let finished: Bool
    }

    private let destination: URL
    private let native: VoiceRecorderHandle
    private let lifecycle: XRackApplicationLifecycle

    private init(destination: URL, native: VoiceRecorderHandle, scene: UIWindowScene) {
        self.destination = destination
        self.native = native
        self.lifecycle = XRackApplicationLifecycle(scene: scene)
        lifecycle.onBackground = { [weak self] in self?.stop() }
    }

    /// Obtain microphone permission and start from an active window scene.
    public static func start(
        in scene: UIWindowScene, to destination: URL, maxSeconds: UInt32 = 300
    ) throws -> XRackVoiceRecorder {
        guard destination.isFileURL, maxSeconds > 0 else {
            throw XRackError(message: "Provide a local recording file and a positive duration.")
        }
        guard scene.activationState == .foregroundActive else {
            throw XRackError(message: "Voice recording requires an active window scene.")
        }
        guard try XRackMediaPermissions.status(.microphone) == .granted else {
            throw XRackError(message: "Microphone access is unavailable.")
        }
        let native = try VoiceRecorderHandle(path: destination.path, maxSeconds: maxSeconds)
        return XRackVoiceRecorder(destination: destination, native: native, scene: scene)
    }

    public func status() throws -> Status { try native.status() }

    /// Ask the worker to publish the finished file.
    public func stop() {
        native.stop()
        lifecycle.cancel()
    }

    public func awaitRecording() async throws -> URL {
        while true {
            try Task.checkCancellation()
            if try status().finished { return destination }
            try await Task.sleep(for: .milliseconds(50))
        }
    }
}

private final class VoiceRecorderHandle: @unchecked Sendable {
    private let pointer: OpaquePointer

    init(path: String, maxSeconds: UInt32) throws {
        let bytes = Array(path.utf8)
        let result = bytes.withUnsafeBufferPointer {
            xrack_ios_voice_recording_open($0.baseAddress, $0.count, maxSeconds)
        }
        guard let result else { throw Self.error() }
        self.pointer = result
    }

    func status() throws -> XRackVoiceRecorder.Status {
        var samples: UInt64 = 0
        let result = xrack_ios_voice_recording_status(pointer, &samples)
        guard result >= 0 else { throw Self.error() }
        return XRackVoiceRecorder.Status(samples: samples, finished: result == 1)
    }

    func stop() { xrack_ios_voice_recording_stop(pointer) }
    deinit { xrack_ios_voice_recording_drop(pointer) }

    private static func error() -> XRackError {
        XRackError(message: xrack_last_error().map { String(cString: $0) } ?? "XRack voice recording failed.")
    }
}
