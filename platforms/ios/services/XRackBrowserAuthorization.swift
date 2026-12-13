import Foundation
import XRackMobileCore

public struct XRackAuthorizationCode: Sendable, CustomDebugStringConvertible {
    public let code: String
    public let verifier: String
    public let redirectURI: String
    public var debugDescription: String { "XRackAuthorizationCode" }
}

public enum XRackAuthorizationResponse: Sendable {
    case code(XRackAuthorizationCode)
    case denied(String)
}

private final class OwnedAuthorization {
    var handle: OpaquePointer?

    init(_ handle: OpaquePointer) { self.handle = handle }

    func close() {
        if let handle {
            xrack_browser_authorization_drop(handle)
            self.handle = nil
        }
    }

    deinit { close() }
}

/// Open the authorization URL in the system browser and forward app link callbacks.
@MainActor
public final class XRackBrowserAuthorization {
    private let session: OwnedAuthorization
    public let authorizationURL: URL

    public init(endpoint: URL, clientID: String, redirectURI: String, scope: String = "") throws {
        guard let handle = Self.bytes(endpoint.absoluteString, { endpoint in
            Self.bytes(clientID) { id in
                Self.bytes(redirectURI) { redirect in
                    Self.bytes(scope) { xrack_browser_authorization_begin(endpoint, id, redirect, $0) }
                }
            }
        }) else { throw Self.nativeError() }
        let session = OwnedAuthorization(handle)
        var output = xrack_bytes()
        guard xrack_browser_authorization_url(handle, &output) == 0,
              let url = URL(string: Self.read(output)) else {
            throw Self.nativeError()
        }
        self.session = session
        authorizationURL = url
    }

    /// Accept the exact redirect and matching unused state. Invalid links leave
    /// the current transaction available for its valid response.
    public func receive(_ callback: URL) throws -> XRackAuthorizationResponse? {
        guard let handle = session.handle else { return nil }
        var output = xrack_authorization_response()
        switch Self.bytes(callback.absoluteString, { xrack_browser_authorization_receive(handle, $0, &output) }) {
        case 0:
            return nil
        case 1:
            let code = XRackAuthorizationCode(
                code: Self.read(output.code), verifier: Self.read(output.verifier),
                redirectURI: Self.read(output.redirect_uri)
            )
            session.close()
            return .code(code)
        case 2:
            let error = Self.read(output.denial)
            session.close()
            return .denied(error)
        default:
            throw Self.nativeError()
        }
    }

    public func cancel() { session.close() }

    private static func bytes<T>(_ text: String, _ body: (xrack_bytes) -> T) -> T {
        text.withCString { body(xrack_bytes(data: $0, size: text.utf8.count)) }
    }

    private static func read(_ value: xrack_bytes) -> String {
        String(decoding: UnsafeRawBufferPointer(start: value.data, count: value.size), as: UTF8.self)
    }

    private static func nativeError() -> XRackError {
        XRackError(message: String(cString: xrack_last_error()))
    }
}
