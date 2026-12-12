import Foundation
import LocalAuthentication

/// System verification of the device owner from a foreground scene.
@MainActor public enum XRackDeviceAuthentication {
    public enum Outcome: Sendable, Equatable {
        case authenticated, canceled, unavailable
    }

    @MainActor private final class Challenge {
        let context = LAContext()
        func cancel() { context.invalidate() }
    }

    private static var authenticating = false

    /// Call in response to a user action. Cancelling the task dismisses its prompt.
    public static func authenticate(reason: String) async throws -> Outcome {
        try Task.checkCancellation()
        let reason = reason.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !reason.isEmpty else {
            throw XRackError(message: "Device authentication requires a nonempty reason.")
        }
        guard !authenticating else {
            throw XRackError(message: "Another device authentication request is active.")
        }
        authenticating = true
        let challenge = Challenge()
        let context = challenge.context
        defer {
            challenge.cancel()
            authenticating = false
        }
        do {
            var failure: NSError?
            guard context.canEvaluatePolicy(.deviceOwnerAuthentication, error: &failure) else {
                if let failure { throw failure }
                throw XRackError(message: "iOS could not verify the device owner.")
            }
            if context.biometryType == .faceID {
                let description = Bundle.main.object(forInfoDictionaryKey: "NSFaceIDUsageDescription") as? String
                guard let description, !description.isEmpty else {
                    throw XRackError(message: "Add a nonempty NSFaceIDUsageDescription to the application's Info.plist.")
                }
            }
            let passed = try await withTaskCancellationHandler {
                try await context.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: reason)
            } onCancel: {
                Task { @MainActor in challenge.cancel() }
            }
            try Task.checkCancellation()
            guard passed else { throw XRackError(message: "iOS could not verify the device owner.") }
            return .authenticated
        } catch {
            try Task.checkCancellation()
            guard let failure = error as? LAError else { throw error }
            switch failure.code {
            case .appCancel, .systemCancel, .userCancel, .userFallback: return .canceled
            case .passcodeNotSet, .biometryNotAvailable, .biometryNotEnrolled: return .unavailable
            default: throw error
            }
        }
    }
}
