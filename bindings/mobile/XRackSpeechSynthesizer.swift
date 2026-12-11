import AVFoundation
import Foundation

/// Reads text aloud with the voice and audio routing provided by iOS.
@MainActor public final class XRackSpeechSynthesizer: NSObject, AVSpeechSynthesizerDelegate {
    public enum Outcome: Sendable {
        case completed
        case stopped
    }

    private struct Request {
        let id: UUID
        let utterance: AVSpeechUtterance
        let reply: CheckedContinuation<Outcome, any Error>
    }

    // Delegate callbacks can arrive outside the main actor. Retain the original
    // utterance across the hop so its identity cannot be reused by a new request.
    private struct UtteranceReference: @unchecked Sendable {
        let value: AVSpeechUtterance
    }

    private let synthesizer = AVSpeechSynthesizer()
    private var pending: Request?

    public override init() {
        super.init()
        synthesizer.delegate = self
    }

    /// Starting another utterance stops the previous one. Rate 1 uses the platform default.
    public func speak(_ text: String, language: String? = nil, rate: Float = 1) async throws -> Outcome {
        try Task.checkCancellation()
        guard !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
            throw XRackError(message: "There is no text to read.")
        }
        guard (0.5...2).contains(rate) else {
            throw XRackError(message: "The speech rate must be between 0.5 and 2.")
        }
        let utterance = AVSpeechUtterance(string: text)
        if let language {
            let tag = language.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !tag.isEmpty, let voice = AVSpeechSynthesisVoice(language: tag) else {
                throw XRackError(message: "No speech voice is available for \(language).")
            }
            utterance.voice = voice
        }
        utterance.rate = min(AVSpeechUtteranceDefaultSpeechRate * rate, AVSpeechUtteranceMaximumSpeechRate)
        let id = UUID()
        return try await withTaskCancellationHandler {
            try Task.checkCancellation()
            return try await withCheckedThrowingContinuation { reply in
                stop()
                pending = Request(id: id, utterance: utterance, reply: reply)
                synthesizer.speak(utterance)
            }
        } onCancel: {
            Task { @MainActor in
                if self.pending?.id == id {
                    self.end(.failure(CancellationError()))
                }
            }
        }
    }

    /// Finish the outstanding request with Stopped and interrupt playback immediately.
    public func stop() {
        end(.success(.stopped))
    }

    public nonisolated func speechSynthesizer(
        _ synthesizer: AVSpeechSynthesizer,
        didFinish utterance: AVSpeechUtterance,
    ) {
        deliver(.completed, for: UtteranceReference(value: utterance))
    }

    public nonisolated func speechSynthesizer(
        _ synthesizer: AVSpeechSynthesizer,
        didCancel utterance: AVSpeechUtterance,
    ) {
        deliver(.stopped, for: UtteranceReference(value: utterance))
    }

    private nonisolated func deliver(_ outcome: Outcome, for utterance: UtteranceReference) {
        Task { @MainActor in
            guard let request = self.pending, request.utterance === utterance.value else { return }
            self.pending = nil
            request.reply.resume(returning: outcome)
        }
    }

    private func end(_ result: Result<Outcome, any Error>) {
        guard let request = pending else { return }
        pending = nil
        synthesizer.stopSpeaking(at: .immediate)
        request.reply.resume(with: result)
    }
}
