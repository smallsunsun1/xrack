import Foundation
import Security

/// Application-private storage for small credentials on this device.
public struct XRackCredentialStore: Sendable {
    public enum Error: LocalizedError {
        case invalidName
        case missingBundleIdentifier
        case unexpectedData
        case keychain(OSStatus)

        public var errorDescription: String? {
            switch self {
            case .invalidName: "A credential name must be nonempty and contain no NUL characters."
            case .missingBundleIdentifier: "The application has no iOS bundle identifier."
            case .unexpectedData: "The iOS Keychain did not return credential data."
            case .keychain(let status): "iOS Keychain failed (OSStatus \(status))."
            }
        }
    }

    private static let operations = DispatchQueue(label: "dev.xrack.credentials")

    public init() {}

    /// Returns nil for a missing credential and an empty Data for a stored empty value.
    public func read(_ name: String) async throws -> Data? {
        try await Self.perform {
            var query = try Self.query(for: name)
            query[kSecReturnData as String] = true
            query[kSecMatchLimit as String] = kSecMatchLimitOne
            var item: CFTypeRef?
            let status = SecItemCopyMatching(query as CFDictionary, &item)
            if status == errSecItemNotFound { return nil }
            try Self.check(status)
            guard let data = item as? Data else { throw Error.unexpectedData }
            return data
        }
    }

    /// Atomically creates a credential or replaces its previous value.
    public func write(_ name: String, value: Data) async throws {
        try await Self.perform {
            let query = try Self.query(for: name)
            let replacement = [kSecValueData as String: value]
            var item = query
            item[kSecValueData as String] = value
            item[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
            let status = SecItemAdd(item as CFDictionary, nil)
            if status == errSecDuplicateItem {
                try Self.check(SecItemUpdate(query as CFDictionary, replacement as CFDictionary))
            } else {
                try Self.check(status)
            }
        }
    }

    /// Removing a missing credential succeeds.
    public func remove(_ name: String) async throws {
        try await Self.perform {
            let status = SecItemDelete(try Self.query(for: name) as CFDictionary)
            if status != errSecItemNotFound { try Self.check(status) }
        }
    }

    private static func query(for name: String) throws -> [String: Any] {
        guard !name.isEmpty, !name.utf8.contains(0) else { throw Error.invalidName }
        guard let bundle = Bundle.main.bundleIdentifier else { throw Error.missingBundleIdentifier }
        // Keep the same service and item attributes as the standalone Rust host.
        return [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: "\(bundle).xrack.credentials.v1",
            kSecAttrAccount as String: name,
            kSecAttrSynchronizable as String: false,
        ]
    }

    private static func check(_ status: OSStatus) throws {
        guard status == errSecSuccess else { throw Error.keychain(status) }
    }

    private static func perform<Value: Sendable>(
        _ operation: @escaping @Sendable () throws -> Value
    ) async throws -> Value {
        try Task.checkCancellation()
        return try await withCheckedThrowingContinuation { continuation in
            operations.async { continuation.resume(with: Result(catching: operation)) }
        }
    }
}
