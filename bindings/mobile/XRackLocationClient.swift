import CoreLocation
import UIKit

/// Foreground location bound to the host window scene.
@MainActor
public struct XRackLocationClient {
    public enum Authorization: Equatable, Sendable {
        case notDetermined, denied, restricted, approximate, precise
    }

    public struct Fix: Sendable {
        public let latitude: Double
        public let longitude: Double
        public let horizontalAccuracyMeters: Double
        public let measuredAt: Date
    }

    public enum Error: LocalizedError {
        case missingUsageDescription, inactiveScene, permissionDenied, invalidDistance, timedOut

        public var errorDescription: String? {
            switch self {
            case .missingUsageDescription: "Add NSLocationWhenInUseUsageDescription to the application's Info.plist."
            case .inactiveScene: "Location request stopped when the app left the foreground."
            case .permissionDenied: "Location permission has not been granted."
            case .invalidDistance: "Minimum location distance must be finite and nonnegative."
            case .timedOut: "The iOS location request timed out."
            }
        }
    }

    private let scene: UIWindowScene

    public init(scene: UIWindowScene) { self.scene = scene }

    public var authorization: Authorization { Self.authorization(for: CLLocationManager()) }

    /// Observe the authorization and accuracy grant without starting location updates.
    public func observeAuthorization() -> XRackSceneObservation<Authorization> {
        let manager = CLLocationManager()
        let delegate = LocationAuthorizationObserver()
        let observation = XRackSceneObservation(scene: scene, onCancel: {
            manager.delegate = nil
            delegate.changed = nil
        }) { Self.authorization(for: manager) }
        delegate.changed = { [weak observation] in observation?.refresh() }
        manager.delegate = delegate
        return observation
    }

    public func requestAuthorization() async throws -> Authorization {
        let manager = try activeManager()
        let status = Self.authorization(for: manager)
        guard status == .notDetermined else { return status }
        let session = LocationSession(manager: manager)
        return try await withTaskCancellationHandler {
            try Task.checkCancellation()
            return try await withCheckedThrowingContinuation { reply in session.authorize(reply) }
        } onCancel: {
            Task { @MainActor in session.finish(CancellationError()) }
        }
    }

    public func current() async throws -> Fix {
        try Task.checkCancellation()
        let stream = try fixes(continuous: false, distance: 0)
        for try await fix in stream { return fix }
        throw CancellationError()
    }

    /// Produces the latest fix until iteration is canceled or this scene deactivates.
    public func updates(minimumDistanceMeters: Double = 0) throws -> AsyncThrowingStream<Fix, any Swift.Error> {
        guard minimumDistanceMeters.isFinite, minimumDistanceMeters >= 0 else { throw Error.invalidDistance }
        return try fixes(continuous: true, distance: minimumDistanceMeters)
    }

    private func fixes(continuous: Bool, distance: Double) throws -> AsyncThrowingStream<Fix, any Swift.Error> {
        let manager = try activeManager()
        let status = Self.authorization(for: manager)
        guard status == .precise || status == .approximate else { throw Error.permissionDenied }
        let (stream, output) = AsyncThrowingStream<Fix, any Swift.Error>.makeStream(bufferingPolicy: .bufferingNewest(1))
        let session = LocationSession(manager: manager)
        output.onTermination = { _ in Task { @MainActor in session.finish() } }
        session.locate(output, scene: scene, continuous: continuous, distance: distance)
        return stream
    }

    private func activeManager() throws -> CLLocationManager {
        guard let usage = Bundle.main.object(forInfoDictionaryKey: "NSLocationWhenInUseUsageDescription") as? String,
              !usage.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        else { throw Error.missingUsageDescription }
        guard scene.activationState == .foregroundActive else { throw Error.inactiveScene }
        return CLLocationManager()
    }

    fileprivate static func authorization(for manager: CLLocationManager) -> Authorization {
        switch manager.authorizationStatus {
        case .notDetermined: .notDetermined
        case .restricted: .restricted
        case .authorizedAlways, .authorizedWhenInUse:
            manager.accuracyAuthorization == .fullAccuracy ? .precise : .approximate
        default: .denied
        }
    }
}

@MainActor
private final class LocationAuthorizationObserver: NSObject, @preconcurrency CLLocationManagerDelegate {
    var changed: (() -> Void)?

    func locationManagerDidChangeAuthorization(_ manager: CLLocationManager) {
        changed?()
    }
}

@MainActor
private final class LocationSession: NSObject, @preconcurrency CLLocationManagerDelegate {
    typealias Output = AsyncThrowingStream<XRackLocationClient.Fix, any Error>.Continuation

    private enum Operation {
        case authorization(CheckedContinuation<XRackLocationClient.Authorization, any Error>)
        case location(Output, continuous: Bool)
    }

    private let manager: CLLocationManager
    private var operation: Operation?
    private var timeout: Task<Void, Never>?

    init(manager: CLLocationManager) {
        self.manager = manager
        super.init()
    }

    func authorize(_ reply: CheckedContinuation<XRackLocationClient.Authorization, any Error>) {
        operation = .authorization(reply)
        manager.delegate = self
        manager.requestWhenInUseAuthorization()
    }

    func locate(_ output: Output, scene: UIWindowScene, continuous: Bool, distance: Double) {
        operation = .location(output, continuous: continuous)
        NotificationCenter.default.addObserver(
            self, selector: #selector(leftForeground), name: UIScene.willDeactivateNotification, object: scene
        )
        manager.delegate = self
        manager.desiredAccuracy = kCLLocationAccuracyBest
        if continuous {
            manager.distanceFilter = distance == 0 ? kCLDistanceFilterNone : distance
            manager.startUpdatingLocation()
        } else {
            timeout = Task { [weak self] in
                do {
                    try await Task.sleep(for: .seconds(30))
                    self?.finish(XRackLocationClient.Error.timedOut)
                } catch is CancellationError {
                    return
                } catch {
                    self?.finish(error)
                }
            }
            manager.requestLocation()
        }
    }

    @objc private func leftForeground() { finish(XRackLocationClient.Error.inactiveScene) }

    func finish(_ error: (any Error)? = nil) {
        guard let current = operation else { return }
        operation = nil
        manager.delegate = nil
        manager.stopUpdatingLocation()
        timeout?.cancel()
        timeout = nil
        NotificationCenter.default.removeObserver(self)
        switch current {
        case .authorization(let reply):
            if let error { reply.resume(throwing: error) }
            else { reply.resume(returning: XRackLocationClient.authorization(for: manager)) }
        case .location(let output, _):
            output.finish(throwing: error)
        }
    }

    func locationManagerDidChangeAuthorization(_ manager: CLLocationManager) {
        let status = XRackLocationClient.authorization(for: manager)
        switch operation {
        case .authorization where status != .notDetermined: finish()
        case .location where status != .precise && status != .approximate:
            finish(XRackLocationClient.Error.permissionDenied)
        default: break
        }
    }

    func locationManager(_ manager: CLLocationManager, didUpdateLocations locations: [CLLocation]) {
        guard case .location(let output, let continuous) = operation,
              let fix = locations.last(where: {
                  CLLocationCoordinate2DIsValid($0.coordinate)
                      && $0.horizontalAccuracy.isFinite && $0.horizontalAccuracy >= 0
              })
        else { return }
        output.yield(.init(
            latitude: fix.coordinate.latitude, longitude: fix.coordinate.longitude,
            horizontalAccuracyMeters: fix.horizontalAccuracy, measuredAt: fix.timestamp
        ))
        if !continuous { finish() }
    }

    func locationManager(_ manager: CLLocationManager, didFailWithError error: any Error) {
        if case .location(_, continuous: true) = operation, (error as? CLError)?.code == .locationUnknown { return }
        finish(error)
    }
}
