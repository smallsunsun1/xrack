import BackgroundTasks
import Foundation

/// One refresh attempt. Expiration always releases the OS completion handler,
/// even when the app is still unwinding cancelled work on a worker thread.
@MainActor
public final class XRackRefreshRun {
    private let worker: Task<Void, Error>
    private var completion: ((Bool) -> Void)?

    public init(work: @escaping @Sendable () async throws -> Void, completion: @escaping (Bool) -> Void) {
        self.completion = completion
        worker = Task.detached {
            try Task.checkCancellation()
            try await work()
        }
        Task {
            do {
                try await worker.value
                finish(!worker.isCancelled)
            } catch { finish(false) }
        }
    }

    public func expire() {
        guard completion != nil else { return }
        worker.cancel()
        finish(false)
    }

    private func finish(_ success: Bool) {
        let callback = completion
        completion = nil
        callback?(success)
    }
}

/// Register once in application launch, before the launch callback returns.
/// Enable Background Fetch and add the identifier to BGTaskSchedulerPermittedIdentifiers.
@MainActor
public enum XRackBackgroundRefresh {
    @discardableResult
    public static func register(_ identifier: String, work: @escaping @Sendable () async throws -> Void) -> Bool {
        BGTaskScheduler.shared.register(forTaskWithIdentifier: identifier, using: .main) { task in
            MainActor.assumeIsolated {
                let attempt = XRackRefreshRun(work: work) { success in
                    task.expirationHandler = nil
                    task.setTaskCompleted(success: success)
                }
                task.expirationHandler = { Task { @MainActor in attempt.expire() } }
            }
        }
    }

    public static func schedule(_ identifier: String, earliest: Date? = nil) throws {
        let request = BGAppRefreshTaskRequest(identifier: identifier)
        request.earliestBeginDate = earliest
        try BGTaskScheduler.shared.submit(request)
    }

    public static func cancel(_ identifier: String) {
        BGTaskScheduler.shared.cancel(taskRequestWithIdentifier: identifier)
    }
}
