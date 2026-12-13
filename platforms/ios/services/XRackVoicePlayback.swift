import UIKit
import XRackMobileCore

public enum XRackVoicePlaybackWrite: Sendable {
    case accepted
    case opening
    case stopped
}

/// Foreground PCM output. A worker owns the system audio device.
@MainActor public final class XRackVoicePlayback {
    private let native: VoicePlaybackHandle
    private let lifecycle: XRackApplicationLifecycle

    private init(native: VoicePlaybackHandle, lifecycle: XRackApplicationLifecycle) {
        self.native = native
        self.lifecycle = lifecycle
        lifecycle.onBackground = { [weak self] in self?.stop() }
    }

    public static func start(in scene: UIWindowScene) throws -> XRackVoicePlayback {
        guard scene.activationState == .foregroundActive else {
            throw XRackError(message: "Voice playback requires an active window scene.")
        }
        return XRackVoicePlayback(
            native: try VoicePlaybackHandle(),
            lifecycle: XRackApplicationLifecycle(scene: scene)
        )
    }

    /// Offer a 48 kHz mono frame from the transport task. A full buffer drops its oldest samples.
    /// While opening, the frame is skipped. An audio interruption or output disconnect
    /// discards queued audio. After `.stopped`, start a new player with fresh frames.
    public nonisolated func enqueue(_ frame: XRackVoiceFrame) throws -> XRackVoicePlaybackWrite {
        try native.enqueue(frame)
    }

    /// Mono samples consumed by the current audio device, without underrun padding.
    public nonisolated func playedSamples() throws -> UInt64 {
        var count: UInt64 = 0
        guard xrack_ios_voice_playback_samples(native.pointer, &count) == 0 else {
            throw VoicePlaybackHandle.error()
        }
        return count
    }

    public func stop() {
        xrack_ios_voice_playback_stop(native.pointer)
        lifecycle.cancel()
    }
}

// Rust owns the audio device on its worker, and synchronizes calls from
// transport tasks. The last Swift reference releases the native handle.
private final class VoicePlaybackHandle: @unchecked Sendable {
    let pointer: OpaquePointer

    init() throws {
        guard let pointer = xrack_ios_voice_playback_open() else { throw Self.error() }
        self.pointer = pointer
    }

    func enqueue(_ frame: XRackVoiceFrame) throws -> XRackVoicePlaybackWrite {
        guard frame.samples.count == XRackVoiceCapture.samplesPerFrame else {
            throw XRackError(message: "XRack voice frames require exactly 480 samples.")
        }
        let result = frame.samples.withUnsafeBufferPointer {
            xrack_ios_voice_playback_enqueue(pointer, $0.baseAddress, $0.count, frame.sequence)
        }
        switch result {
        case 0: return .stopped
        case 1: return .accepted
        case 2: return .opening
        default: throw Self.error()
        }
    }

    deinit { xrack_ios_voice_playback_drop(pointer) }

    static func error() -> XRackError {
        XRackError(message: xrack_last_error().map { String(cString: $0) } ?? "XRack voice playback failed.")
    }
}
