package dev.xrack.platform

/** An XRack length in logical pixels. */
@JvmInline value class XRackLength(val pixels: Double)

/** A packed sRGB color with eight bits per channel, in 0xRRGGBBAA order. */
@JvmInline value class XRackColor(val rgba: UInt) {
    /** Convert to the 0xAARRGGBB order used by Android Color. */
    fun toArgb(): Int = ((rgba shr 8) or (rgba shl 24)).toInt()

    companion object {
        fun fromArgb(argb: Int): XRackColor {
            val value = argb.toUInt()
            return XRackColor((value shl 8) or (value shr 24))
        }
    }
}

/** A value shared by an XRack component and its native host. */
sealed interface XRackValue {
    data class Bool(val value: Boolean) : XRackValue
    data class Int(val value: Long) : XRackValue
    data class Float(val value: Double) : XRackValue
    data class String(val value: kotlin.String) : XRackValue
    data class Length(val value: XRackLength) : XRackValue
    data class Color(val value: XRackColor) : XRackValue
    data class Record(val type: kotlin.String, val fields: Map<kotlin.String, XRackValue>) : XRackValue
    data class List(val elementType: kotlin.String, val values: kotlin.collections.List<XRackValue>) : XRackValue
}

internal class XRackNativeLength(val pixels: Double)
internal class XRackNativeColor(val rgba: Int)
internal class XRackNativeRecord(val type: String, val names: Array<String>, val values: Array<Any>)
internal class XRackNativeList(val type: String, val values: Array<Any>)

internal fun XRackValue.toNative(): Any = when (this) {
    is XRackValue.Bool -> value
    is XRackValue.Int -> value
    is XRackValue.Float -> value
    is XRackValue.String -> value
    is XRackValue.Length -> XRackNativeLength(value.pixels)
    is XRackValue.Color -> XRackNativeColor(value.rgba.toInt())
    is XRackValue.Record -> {
        val entries = fields.entries.toList()
        XRackNativeRecord(type, Array(entries.size) { entries[it].key }, Array(entries.size) { entries[it].value.toNative() })
    }
    is XRackValue.List -> XRackNativeList(elementType, Array(values.size) { values[it].toNative() })
}

internal fun nativeValue(value: Any): XRackValue = when (value) {
    is Boolean -> XRackValue.Bool(value)
    is Long -> XRackValue.Int(value)
    is Double -> XRackValue.Float(value)
    is String -> XRackValue.String(value)
    is XRackNativeLength -> XRackValue.Length(XRackLength(value.pixels))
    is XRackNativeColor -> XRackValue.Color(XRackColor(value.rgba.toUInt()))
    is XRackNativeRecord -> XRackValue.Record(value.type,
        value.names.indices.associate { value.names[it] to nativeValue(value.values[it]) })
    is XRackNativeList -> XRackValue.List(value.type, value.values.map(::nativeValue))
    else -> error("Unsupported XRack value for the mobile SDK")
}

internal fun interface XRackHostCallback {
    fun dispatch(arguments: Array<Any>): Any?
}
