/// Bounded UI-thread timings. The interval covers synchronous host and submission work,
/// including waits. It does not measure GPU completion or screen presentation.
@MainActor
public final class XRackFrameProfiler {
    public struct Summary: Sendable {
        public let samples, submitted, overBudget: Int
        public let p50Ms, p95Ms, maxMs: Double
    }

    private var samples: [(milliseconds: Double, submitted: Bool)]
    var stages = [UInt64](repeating: 0, count: 8)
    private var history: [UInt64]
    private var next = 0
    private var count = 0

    public init(capacity: Int = 600) {
        precondition((1...65536).contains(capacity))
        samples = Array(repeating: (0, false), count: capacity)
        history = Array(repeating: 0, count: capacity * 8)
    }

    func record(milliseconds: Double, submitted: Bool) {
        samples[next] = (max(0, milliseconds), submitted)
        for phase in stages.indices { history[next * stages.count + phase] = stages[phase] }
        next = (next + 1) % samples.count
        count = min(samples.count, count + 1)
    }

    public func reset() {
        next = 0
        count = 0
    }

    /// Chronological, exclusive wall times in ns. Host includes SDK work outside Rust.
    public func csv() -> String {
        var text = "submitted,total_ns,scene_ns,layout_ns,acquire_ns,paint_ns,encode_ns,submit_ns,present_ns,bridge_ns,host_ns\n"
        for position in 0..<count {
            let i = (next - count + samples.count + position) % samples.count
            let total = UInt64((samples[i].milliseconds * 1_000_000).rounded())
            let start = i * stages.count
            let values = history[start..<(start + stages.count)]
            let measured = values.reduce(0, +)
            let row: [UInt64] = [samples[i].submitted ? 1 : 0, total] + values + [total - min(measured, total)]
            text += row.map(String.init).joined(separator: ",") + "\n"
        }
        return text
    }

    public func summary(budgetMs: Double = 1000.0 / 60) -> Summary {
        precondition(budgetMs > 0 && budgetMs.isFinite)
        let items = samples.prefix(count)
        let values = items.map(\.milliseconds).sorted()
        func percentile(_ p: Int) -> Double { count == 0 ? 0 : values[(p * count - 1) / 100] }
        return Summary(samples: count, submitted: items.filter(\.submitted).count,
            overBudget: values.filter { $0 > budgetMs }.count,
            p50Ms: percentile(50), p95Ms: percentile(95), maxMs: percentile(100))
    }
}
