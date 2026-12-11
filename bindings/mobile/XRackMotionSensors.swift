import CoreMotion
import UIKit

public enum XRackMotionSensor: String, Hashable, Sendable {
    case accelerometer
    case gyroscope
}

/// Acceleration in m/s² or angular velocity in rad/s, along the device axes.
public struct XRackMotionSample: Sendable {
    public let sensor: XRackMotionSensor
    public let timestampSeconds: TimeInterval
    public let x: Double
    public let y: Double
    public let z: Double
}

public enum XRackMotionError: LocalizedError, Sendable {
    case unavailable(XRackMotionSensor)
    case invalidInterval
    case failed(String)

    public var errorDescription: String? {
        switch self {
        case .unavailable(let sensor): "The \(sensor.rawValue) is unavailable."
        case .invalidInterval: "Motion sampling interval must be finite and positive."
        case .failed(let message): message
        }
    }
}

@MainActor
public final class XRackMotionObservation {
    public let updates: AsyncThrowingStream<XRackMotionSample, Error>
    private let continuation: AsyncThrowingStream<XRackMotionSample, Error>.Continuation
    private let stop: @MainActor () -> Void

    fileprivate init(
        stream: AsyncThrowingStream<XRackMotionSample, Error>,
        continuation: AsyncThrowingStream<XRackMotionSample, Error>.Continuation,
        stop: @escaping @MainActor () -> Void
    ) {
        updates = stream
        self.continuation = continuation
        self.stop = stop
    }

    public func cancel() {
        stop()
        continuation.finish()
    }

    deinit { continuation.finish() }
}

/// Shares one Core Motion manager across the application's window scenes.
@MainActor
public final class XRackMotionSensors {
    public static let shared = XRackMotionSensors()

    private struct Subscription {
        let sensor: XRackMotionSensor
        let interval: TimeInterval
        let lifecycle: XRackApplicationLifecycle
        let task: Task<Void, Never>
        let continuation: AsyncThrowingStream<XRackMotionSample, Error>.Continuation
        var lastTimestamp: TimeInterval?
    }

    private let manager = CMMotionManager()
    private var subscriptions: [UUID: Subscription] = [:]
    private var running: [XRackMotionSensor: UInt64] = [:]
    private var generation: UInt64 = 0

    private init() {}

    public func isAvailable(_ sensor: XRackMotionSensor) -> Bool {
        switch sensor {
        case .accelerometer: manager.isAccelerometerAvailable
        case .gyroscope: manager.isGyroAvailable
        }
    }

    /// Start sampling while the scene is active and suspend when it becomes inactive.
    public func observe(
        _ sensor: XRackMotionSensor, in scene: UIWindowScene, interval: TimeInterval = 0.020
    ) throws -> XRackMotionObservation {
        guard interval.isFinite, interval > 0 else { throw XRackMotionError.invalidInterval }
        guard isAvailable(sensor) else { throw XRackMotionError.unavailable(sensor) }
        let id = UUID()
        let lifecycle = XRackApplicationLifecycle(scene: scene)
        let updates = AsyncThrowingStream<XRackMotionSample, Error>.makeStream(bufferingPolicy: .bufferingNewest(1))
        let task = Task { @MainActor [weak self] in
            for await _ in lifecycle.updates {
                self?.reconcile(sensor)
            }
            self?.remove(id)
        }
        subscriptions[id] = Subscription(sensor: sensor, interval: interval, lifecycle: lifecycle,
                                         task: task, continuation: updates.continuation)
        updates.continuation.onTermination = { [weak self] _ in
            Task { @MainActor in self?.remove(id) }
        }
        reconcile(sensor)
        return XRackMotionObservation(stream: updates.stream, continuation: updates.continuation) { [weak self] in
            self?.remove(id)
        }
    }

    private func remove(_ id: UUID) {
        guard let observation = subscriptions.removeValue(forKey: id) else { return }
        observation.continuation.finish()
        observation.task.cancel()
        observation.lifecycle.cancel()
        reconcile(observation.sensor)
    }

    private func reconcile(_ sensor: XRackMotionSensor) {
        let interval = subscriptions.values.lazy
            .filter { $0.sensor == sensor && $0.lifecycle.state == .active }
            .map(\.interval).min()
        guard let interval else {
            if running.removeValue(forKey: sensor) != nil {
                switch sensor {
                case .accelerometer: manager.stopAccelerometerUpdates()
                case .gyroscope: manager.stopGyroUpdates()
                }
            }
            return
        }
        switch sensor {
        case .accelerometer: manager.accelerometerUpdateInterval = interval
        case .gyroscope: manager.gyroUpdateInterval = interval
        }
        guard running[sensor] == nil else { return }
        generation &+= 1
        let token = generation
        running[sensor] = token
        switch sensor {
        case .accelerometer:
            manager.startAccelerometerUpdates(to: .main) { [weak self] data, error in
                let sample = data.map {
                    // Core Motion reports g with the opposite accelerometer
                    // sign from Android. Expose the Android convention in SI.
                    XRackMotionSample(sensor: sensor, timestampSeconds: $0.timestamp,
                                      x: -9.80665 * $0.acceleration.x, y: -9.80665 * $0.acceleration.y,
                                      z: -9.80665 * $0.acceleration.z)
                }
                MainActor.assumeIsolated { self?.receive(sample, error: error, from: sensor, token: token) }
            }
        case .gyroscope:
            manager.startGyroUpdates(to: .main) { [weak self] data, error in
                let sample = data.map {
                    XRackMotionSample(sensor: sensor, timestampSeconds: $0.timestamp,
                                      x: $0.rotationRate.x, y: $0.rotationRate.y, z: $0.rotationRate.z)
                }
                MainActor.assumeIsolated { self?.receive(sample, error: error, from: sensor, token: token) }
            }
        }
    }

    private func receive(_ sample: XRackMotionSample?, error: Error?, from sensor: XRackMotionSensor, token: UInt64) {
        guard running[sensor] == token else { return }
        if let error {
            let failed = subscriptions.filter { $0.value.sensor == sensor }
            for (id, observation) in failed {
                observation.continuation.finish(throwing: XRackMotionError.failed(error.localizedDescription))
                remove(id)
            }
            return
        }
        guard let sample, sample.timestampSeconds.isFinite, sample.x.isFinite, sample.y.isFinite,
              sample.z.isFinite else { return }
        for id in subscriptions.keys {
            guard var entry = subscriptions[id], entry.sensor == sensor, entry.lifecycle.state == .active else {
                continue
            }
            if let last = entry.lastTimestamp, sample.timestampSeconds - last < entry.interval * 0.9 {
                continue
            }
            entry.lastTimestamp = sample.timestampSeconds
            entry.continuation.yield(sample)
            subscriptions[id] = entry
        }
    }
}
