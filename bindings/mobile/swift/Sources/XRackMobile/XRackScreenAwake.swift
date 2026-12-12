import UIKit

/// A request to keep the screen awake while its XRack view is visible in an active scene.
@MainActor public final class XRackScreenAwakeRequest {
    private var release: (@MainActor @Sendable () -> Void)?

    fileprivate init(release: @escaping @MainActor @Sendable () -> Void) {
        self.release = release
    }

    /// Release immediately on the main actor. Releasing the request object also removes the request.
    public func cancel() {
        let action = release
        release = nil
        action?()
    }

    deinit {
        if let release { Task { @MainActor in release() } }
    }
}

@MainActor final class XRackScreenAwakeState {
    private let owner = UUID()
    private var requests: Set<UUID> = []
    private var eligible = false
    private static var activeOwners: Set<UUID> = []
    private static var previousIdleTimer: Bool?

    func begin() -> XRackScreenAwakeRequest {
        let request = UUID()
        requests.insert(request)
        update()
        return XRackScreenAwakeRequest { [weak self] in
            self?.requests.remove(request)
            self?.update()
        }
    }

    func setEligible(_ eligible: Bool) {
        guard self.eligible != eligible else { return }
        self.eligible = eligible
        update()
    }

    private func update() { Self.setActive(owner, eligible && !requests.isEmpty) }

    private static func setActive(_ owner: UUID, _ active: Bool) {
        let hadRequests = !activeOwners.isEmpty
        if active { activeOwners.insert(owner) }
        else { activeOwners.remove(owner) }
        guard hadRequests != !activeOwners.isEmpty else { return }
        let app = UIApplication.shared
        if hadRequests {
            if let previousIdleTimer { app.isIdleTimerDisabled = previousIdleTimer }
            previousIdleTimer = nil
        } else {
            previousIdleTimer = app.isIdleTimerDisabled
            app.isIdleTimerDisabled = true
        }
    }

    deinit {
        let owner = owner
        Task { @MainActor in Self.setActive(owner, false) }
    }
}
