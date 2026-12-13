import Foundation
import XRackMobileCore

/// The ABI version implemented by the bundled XRack host runtime.
public enum XRackMobile {
    public static var abiVersion: UInt32 { xrack_host_abi_version() }
}

public struct XRackError: LocalizedError, Sendable {
    public let message: String
    public var errorDescription: String? { message }

    static func runtime() -> Self {
        Self(message: xrack_last_error().map { String(cString: $0) } ?? "XRack operation failed")
    }
}

func withBytes<T>(_ text: String, _ body: (xrack_bytes) -> T) -> T {
    text.withCString { bytes in body(xrack_bytes(data: bytes, size: text.utf8.count)) }
}

func decodeBytes(_ bytes: xrack_bytes) -> String {
    bytes.data.map {
        String(decoding: UnsafeRawBufferPointer(start: $0, count: bytes.size), as: UTF8.self)
    } ?? ""
}

final class NativeHandle {
    let pointer: OpaquePointer
    let release: @Sendable (OpaquePointer) -> Void

    init(_ pointer: OpaquePointer, release: @escaping @Sendable (OpaquePointer) -> Void) {
        self.pointer = pointer
        self.release = release
    }

    deinit {
        if Thread.isMainThread {
            release(pointer)
        } else {
            let address = UInt(bitPattern: pointer)
            let release = self.release
            DispatchQueue.main.async {
                if let pointer = OpaquePointer(bitPattern: address) { release(pointer) }
            }
        }
    }
}
