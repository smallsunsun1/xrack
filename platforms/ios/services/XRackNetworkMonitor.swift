import Foundation
import Network

public enum XRackNetworkAvailability: Sendable, Equatable {
    case unknown, unavailable, available
}

/// The default network path reported by the operating system.
public struct XRackNetworkStatus: Sendable, Equatable {
    public let availability: XRackNetworkAvailability
    public let metered: Bool?
    public let constrained: Bool?
}

/// Keep this object alive while observing its stream. Cancel it to stop native monitoring.
public final class XRackNetworkMonitor: Sendable {
    public let updates: AsyncStream<XRackNetworkStatus>
    private let continuation: AsyncStream<XRackNetworkStatus>.Continuation
    private let monitor = NWPathMonitor()

    public init() {
        let stream = AsyncStream<XRackNetworkStatus>.makeStream(bufferingPolicy: .bufferingNewest(1))
        updates = stream.stream
        continuation = stream.continuation
        let sink = stream.continuation
        sink.yield(XRackNetworkStatus(availability: .unknown, metered: nil, constrained: nil))
        monitor.pathUpdateHandler = { path in
            let available = path.status == .satisfied
            sink.yield(XRackNetworkStatus(
                availability: available ? .available : .unavailable,
                metered: available ? path.isExpensive : nil,
                constrained: available ? path.isConstrained : nil
            ))
        }
        monitor.start(queue: DispatchQueue(label: "dev.xrack.network"))
    }

    public func cancel() {
        monitor.cancel()
        continuation.finish()
    }

    deinit { cancel() }
}
