import XRackMobileCore

/// Identity of a row in a live model. It remains stable while the row is moved or edited.
public struct XRackRowKey: Hashable, Sendable {
    private let model: UInt64
    private let row: UInt64
    private let scope: UInt64

    init(_ native: xrack_model_row_key) {
        model = native.model
        row = native.row
        scope = native.scope
    }

    var native: xrack_model_row_key { xrack_model_row_key(model: model, row: row, scope: scope) }
}

/// Typed access to the record list currently bound to an XRack property.
@MainActor
public class XRackReadOnlyRecordModel<Row> {
    fileprivate let model: XRackRecordModel
    private let decode: (XRackValue) throws -> Row

    public init(_ model: XRackRecordModel, decode: @escaping (XRackValue) throws -> Row) {
        self.model = model
        self.decode = decode
    }

    public func count() throws -> Int { try model.count() }
    public func row(at index: Int) throws -> Row { try decode(model.row(at: index)) }
    public func key(at index: Int) throws -> XRackRowKey { try model.key(at: index) }
    public func index(of key: XRackRowKey) throws -> Int? { try model.index(of: key) }

    public func row(for key: XRackRowKey) throws -> Row? {
        guard let index = try index(of: key) else { return nil }
        return try row(at: index)
    }
}

/// Updates individual rows while preserving the identities of existing rows.
@MainActor
public final class XRackMutableRecordModel<Row>: XRackReadOnlyRecordModel<Row> {
    private let encode: (Row) -> XRackValue

    public init(
        _ model: XRackRecordModel,
        decode: @escaping (XRackValue) throws -> Row,
        encode: @escaping (Row) -> XRackValue
    ) {
        self.encode = encode
        super.init(model, decode: decode)
    }

    public func append(_ row: Row) throws { try model.append(encode(row)) }
    public func insert(_ row: Row, at index: Int) throws { try model.insert(encode(row), at: index) }
    public func replace(at index: Int, with row: Row) throws { try model.replace(at: index, with: encode(row)) }
    public func remove(at index: Int) throws { try model.remove(at: index) }
    public func move(from: Int, to: Int) throws { try model.move(from: from, to: to) }

    /// Returns false if the row has been removed or the model has been replaced.
    @discardableResult
    public func replace(_ key: XRackRowKey, with row: Row) throws -> Bool {
        guard let index = try index(of: key) else { return false }
        try replace(at: index, with: row)
        return true
    }

    /// Returns false if the row has been removed or the model has been replaced.
    @discardableResult
    public func remove(_ key: XRackRowKey) throws -> Bool {
        guard let index = try index(of: key) else { return false }
        try remove(at: index)
        return true
    }
}
