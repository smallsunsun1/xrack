import Foundation
import XRackMobileCore

public enum XRackStateWriteOutcome: Sendable, Equatable {
    case applied
    case superseded
}

public struct XRackStateWriteConflict: LocalizedError, Sendable {
    public var errorDescription: String? { "The saved state changed in another editor" }
}

/// Orders snapshots and removals of one key. A new pending change replaces
/// the previous one without extending the first change's deadline.
@MainActor public final class XRackStateWriter {
    private var native: NativeHandle?

    init(directory: URL, key: String, intervalMillis: UInt64) throws {
        let pointer = withBytes(directory.path) { path in
            withBytes(key) { xrack_state_writer_new(path, $0, intervalMillis) }
        }
        guard let pointer else { throw XRackError.runtime() }
        native = NativeHandle(pointer) { xrack_state_writer_drop($0) }
    }

    init(directory: URL, key: String, expected: Data?, intervalMillis: UInt64) throws {
        let pointer = withBytes(directory.path) { path in
            withBytes(key) { name in
                XRackStateStore.withSnapshot(expected) { base in
                    xrack_state_writer_new_guarded(path, name, base, intervalMillis)
                }
            }
        }
        guard let pointer else { throw XRackError.runtime() }
        native = NativeHandle(pointer) { xrack_state_writer_drop($0) }
    }

    private typealias Results = AsyncThrowingStream<XRackStateWriteOutcome, Error>

    // Only the thread-safe continuation crosses into the Rust worker.
    private final class Completion: Sendable {
        let sink: Results.Continuation
        init(_ sink: Results.Continuation) { self.sink = sink }
    }

    /// Queue immediately, then await the returned task's value for confirmation.
    /// Passing nil deletes the key. Cancelling the task only stops observation.
    @discardableResult
    public func stage(_ snapshot: Data?) throws -> Task<XRackStateWriteOutcome, Error> {
        guard let native else { throw XRackError(message: "The XRack state writer is closed") }
        let (stream, sink) = Results.makeStream()
        let context = Unmanaged.passRetained(Completion(sink))
        let finish: xrack_state_write_fn = { raw, outcome, message in
            guard let raw else { return }
            let sink = Unmanaged<Completion>.fromOpaque(raw).takeRetainedValue().sink
            switch outcome {
            case 1: sink.yield(.applied)
            case 0: sink.yield(.superseded)
            case -2:
                sink.finish(throwing: XRackStateWriteConflict())
                return
            default:
                sink.finish(throwing: XRackError(message: decodeBytes(message)))
                return
            }
            sink.finish()
        }
        let status: Int32
        if let snapshot {
            status = snapshot.withUnsafeBytes { bytes in
                var value = xrack_bytes(data: bytes.bindMemory(to: CChar.self).baseAddress, size: bytes.count)
                return xrack_state_writer_stage(native.pointer, &value, finish, context.toOpaque())
            }
        } else {
            status = xrack_state_writer_stage(native.pointer, nil, finish, context.toOpaque())
        }
        guard status == 0 else {
            context.release()
            throw XRackError.runtime()
        }
        return Task {
            for try await result in stream { return result }
            throw CancellationError()
        }
    }

    /// Start the next pending operation without waiting for the batching interval.
    public func requestFlush() throws {
        guard let native else { throw XRackError(message: "The XRack state writer is closed") }
        guard xrack_state_writer_request_flush(native.pointer) == 0 else { throw XRackError.runtime() }
    }

    /// Request a final flush without waiting for the disk. Already staged tasks still resolve.
    public func close() { native = nil }
}
