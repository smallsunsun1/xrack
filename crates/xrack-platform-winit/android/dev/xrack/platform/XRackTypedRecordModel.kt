package dev.xrack.platform

/** Identity of a row in a live model. It remains stable while the row is moved or edited. */
@ConsistentCopyVisibility
data class XRackRowKey internal constructor(
    internal val model: Long,
    internal val row: Long,
    internal val scope: Long,
)

/** Typed access to the record list currently bound to a public property. Use on the UI thread. */
open class XRackReadOnlyRecordModel<Row>(
    private val model: XRackRecordModel,
    private val decode: (XRackValue.Record) -> Row,
) {
    fun count(): Int = model.count()
    fun row(index: Int): Row = decode(model.row(index))
    fun key(index: Int): XRackRowKey = model.key(index)
    fun indexOf(key: XRackRowKey): Int? = model.indexOf(key)
    fun row(key: XRackRowKey): Row? = indexOf(key)?.let(::row)
}

/** Updates individual rows while preserving the identities of existing rows. */
class XRackMutableRecordModel<Row>(
    private val model: XRackRecordModel,
    decode: (XRackValue.Record) -> Row,
    private val encode: (Row) -> XRackValue.Record,
) : XRackReadOnlyRecordModel<Row>(model, decode) {
    fun append(row: Row) = model.append(encode(row))
    fun insert(index: Int, row: Row) = model.insert(index, encode(row))
    fun replace(index: Int, row: Row) = model.replace(index, encode(row))
    fun remove(index: Int) = model.remove(index)
    fun move(from: Int, to: Int) = model.move(from, to)

    /** Returns false if the row has been removed or the model has been replaced. */
    fun replace(key: XRackRowKey, row: Row): Boolean {
        val index = indexOf(key) ?: return false
        replace(index, row)
        return true
    }

    /** Returns false if the row has been removed or the model has been replaced. */
    fun remove(key: XRackRowKey): Boolean {
        val index = indexOf(key) ?: return false
        remove(index)
        return true
    }
}
