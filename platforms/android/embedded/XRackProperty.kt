package dev.xrack.platform

/** A property of one open XRack component. All access belongs on the UI thread. */
open class XRackProperty<T : Any> internal constructor(
    private val current: () -> XRackSurfaceView,
    private val property: String,
    private val decode: (XRackValue) -> T,
) {
    fun read(): T = decode(current().getValue(property))

    /**
     * Deliver the current value and recheck after invalidation. A UI adapter
     * compares against its own local state, including synchronous local edits.
     */
    fun synchronize(handler: (T) -> Unit): XRackConnection =
        current().trackBinding(property) { handler(decode(it)) }
}

class XRackMutableProperty<T : Any> internal constructor(
    private val current: () -> XRackSurfaceView,
    private val property: String,
    decode: (XRackValue) -> T,
    private val encode: (T) -> XRackValue,
) : XRackProperty<T>(current, property, decode) {
    /** Return the value accepted by the component, even for a linked input. */
    fun write(value: T): T {
        if (read() == value) return value
        current().setValue(property, encode(value))
        return read()
    }
}
