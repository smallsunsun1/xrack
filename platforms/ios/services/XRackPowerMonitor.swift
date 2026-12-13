import Foundation

public enum XRackThermalState: String, Sendable {
    case nominal, fair, serious, critical
}

/// Power policy and thermal pressure reported by the operating system.
public struct XRackPowerStatus: Sendable, Equatable {
    public let lowPowerMode: Bool
    public let thermalState: XRackThermalState?

    fileprivate static func read() -> Self {
        let info = ProcessInfo.processInfo
        let thermal: XRackThermalState?
        switch info.thermalState {
        case .nominal: thermal = .nominal
        case .fair: thermal = .fair
        case .serious: thermal = .serious
        case .critical: thermal = .critical
        @unknown default: thermal = nil
        }
        return Self(lowPowerMode: info.isLowPowerModeEnabled, thermalState: thermal)
    }
}

/// Keep this object alive while collecting state changes.
@MainActor public final class XRackPowerMonitor: NSObject {
    public private(set) var status: XRackPowerStatus
    public let updates: AsyncStream<XRackPowerStatus>
    private let continuation: AsyncStream<XRackPowerStatus>.Continuation
    private var canceled = false

    public override init() {
        // Foundation requires an initial thermal read before observing notifications.
        status = XRackPowerStatus.read()
        let stream = AsyncStream<XRackPowerStatus>.makeStream(bufferingPolicy: .bufferingNewest(1))
        updates = stream.stream
        continuation = stream.continuation
        super.init()

        for name in [Notification.Name.NSProcessInfoPowerStateDidChange,
                     ProcessInfo.thermalStateDidChangeNotification] {
            NotificationCenter.default.addObserver(self, selector: #selector(powerChanged(_:)), name: name, object: nil)
        }
        status = XRackPowerStatus.read()
        continuation.yield(status)
    }

    /// Stop observing and end the stream.
    public func cancel() {
        canceled = true
        NotificationCenter.default.removeObserver(self)
        continuation.finish()
    }

    deinit { continuation.finish() }

    // Foundation may post on a background thread. Read and deliver on the main actor.
    @objc private nonisolated func powerChanged(_: Notification) {
        Task { @MainActor [weak self] in
            guard let self, !canceled else { return }
            let next = XRackPowerStatus.read()
            guard status != next else { return }
            status = next
            continuation.yield(next)
        }
    }
}
