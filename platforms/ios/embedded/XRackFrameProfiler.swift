import XRackMobileCore

/// Bounded UI-thread samples. These measure synchronous work through submission.
@MainActor
public final class XRackFrameProfiler {
    public struct Summary: Sendable {
        public let samples, submitted, overBudget: Int
        public let p50Ms, p95Ms, maxMs: Double
    }

    var stages = [UInt64](repeating: 0, count: 8)
    private var history: [UInt64]
    private var written: UInt64 = 0

    public init(capacity: Int = 600) {
        precondition((1...65536).contains(capacity))
        history = Array(repeating: 0, count: capacity * 10)
    }

    func record(milliseconds: Double, submitted: Bool) {
        let index = Int(written % UInt64(history.count / 10)) * 10
        history[index] = submitted ? 1 : 0
        history[index + 1] = UInt64((max(0, milliseconds) * 1_000_000).rounded())
        for i in stages.indices { history[index + 2 + i] = stages[i] }
        written &+= 1
    }

    public func reset() { written = 0 }

    public func csv() -> String {
        let result = history.withUnsafeBufferPointer {
            xrack_ios_profile_csv($0.baseAddress, $0.count, written)
        }
        guard let result else { preconditionFailure("Invalid frame history") }
        defer { xrack_state_data_drop(result) }
        var bytes = xrack_bytes()
        let status = xrack_state_data_bytes(result, &bytes)
        precondition(status == 0)
        return decodeBytes(bytes)
    }

    public func summary(budgetMs: Double = 1000.0 / 60) -> Summary {
        precondition(budgetMs > 0 && budgetMs.isFinite)
        var values = [Double](repeating: 0, count: 6)
        let status = history.withUnsafeBufferPointer {
            xrack_ios_profile_summary($0.baseAddress, $0.count, written, budgetMs, &values, 6)
        }
        precondition(status == 0)
        return Summary(samples: Int(values[0]), submitted: Int(values[1]), overBudget: Int(values[2]),
            p50Ms: values[3], p95Ms: values[4], maxMs: values[5])
    }
}
