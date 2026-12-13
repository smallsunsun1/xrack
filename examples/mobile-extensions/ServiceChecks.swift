// Simulator executable. No network calls or user permission prompts.
import Foundation
import XRackMobile

@main
@MainActor
struct ServiceChecks {
    enum Failure: Error { case expected }

    static func main() async throws {
        var rotation: [Data] = []
        var errors = 0
        let registration = XRackRemoteNotifications { result in
            switch result {
            case .success(let data): rotation.append(data)
            case .failure: errors += 1
            }
        }
        registration.registered(deviceToken: Data([1, 2]))
        registration.registered(deviceToken: Data([4, 8, 16]))
        registration.registered(deviceToken: Data())
        registration.registrationFailed(Failure.expected)
        precondition(rotation == [Data([1, 2]), Data([4, 8, 16])] && errors == 2)
        print("PASS token rotation, empty registration, failed registration")

        var results: [Bool] = []
        let expiration = XRackRefreshRun(work: {
            try await Task.sleep(for: .seconds(10))
        }, completion: { results.append($0) })
        expiration.expire()
        expiration.expire()
        precondition(results == [false])
        let failed = XRackRefreshRun(work: { throw Failure.expected }, completion: { results.append($0) })
        try await waitForCompletion { results.count == 2 }
        failed.expire()
        let finished = XRackRefreshRun(work: {}, completion: { results.append($0) })
        try await waitForCompletion { results.count == 3 }
        finished.expire()
        try await Task.sleep(for: .milliseconds(20))
        precondition(results == [false, false, true])
        print("PASS expiration, retryable failure and successful completion exactly once")
    }

    static func waitForCompletion(_ finished: () -> Bool) async throws {
        let clock = ContinuousClock()
        let end = clock.now + .seconds(5)
        while !finished() {
            if clock.now >= end { throw Failure.expected }
            try await Task.sleep(for: .milliseconds(5))
        }
    }
}
