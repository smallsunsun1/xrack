package dev.xrack.platform

import java.time.LocalDate
import java.time.LocalTime

/** Coordinates in logical pixels. */
data class XRackPoint2D(val x: Double, val y: Double)

/** Coordinates in scene units. */
data class XRackPoint3D(val x: Double, val y: Double, val z: Double)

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

enum class XRackColorScheme(internal val code: Int) {
    SYSTEM(0), LIGHT(1), DARK(2)
}

/** A value shared by an XRack component and its native host. */
sealed interface XRackValue {
    data class Point2D(val value: XRackPoint2D) : XRackValue
    data class Point3D(val value: XRackPoint3D) : XRackValue
    data class Bool(val value: Boolean) : XRackValue
    data class Int(val value: Long) : XRackValue
    data class Float(val value: Double) : XRackValue
    data class String(val value: kotlin.String) : XRackValue
    data class Length(val value: XRackLength) : XRackValue
    data class Color(val value: XRackColor) : XRackValue
    data class ColorScheme(val value: XRackColorScheme) : XRackValue
    data class Date(val value: LocalDate) : XRackValue
    data class Time(val value: LocalTime) : XRackValue
    data class Record(val type: kotlin.String, val fields: Map<kotlin.String, XRackValue>) : XRackValue
    data class List(val elementType: kotlin.String, val values: kotlin.collections.List<XRackValue>) : XRackValue
}

internal class XRackNativeLength(val pixels: Double)
internal class XRackNativeColor(val rgba: Int)
internal class XRackNativeColorScheme(val code: Int)
// Primitive fields keep JNI independent of core library desugaring in the app.
internal class XRackNativeDate(val year: Int, val month: Int, val day: Int)
internal class XRackNativeTime(val hour: Int, val minute: Int, val second: Int)
internal class XRackNativeRecord(val type: String, val names: Array<String>, val values: Array<Any>)
internal class XRackNativeList(val type: String, val values: Array<Any>)

internal fun XRackValue.toNative(): Any = when (this) {
    is XRackValue.Bool -> value
    is XRackValue.Int -> value
    is XRackValue.Float -> value
    is XRackValue.String -> value
    is XRackValue.Point2D -> value
    is XRackValue.Point3D -> value
    is XRackValue.Length -> XRackNativeLength(value.pixels)
    is XRackValue.Color -> XRackNativeColor(value.rgba.toInt())
    is XRackValue.ColorScheme -> XRackNativeColorScheme(value.code)
    is XRackValue.Date -> XRackNativeDate(value.year, value.monthValue, value.dayOfMonth)
    is XRackValue.Time -> {
        require(value.nano == 0) { "Use whole seconds for an XRack time value." }
        XRackNativeTime(value.hour, value.minute, value.second)
    }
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
    is XRackPoint2D -> XRackValue.Point2D(value)
    is XRackPoint3D -> XRackValue.Point3D(value)
    is XRackNativeLength -> XRackValue.Length(XRackLength(value.pixels))
    is XRackNativeColor -> XRackValue.Color(XRackColor(value.rgba.toUInt()))
    is XRackNativeColorScheme -> XRackValue.ColorScheme(XRackColorScheme.entries.first { it.code == value.code })
    is XRackNativeDate -> XRackValue.Date(LocalDate.of(value.year, value.month, value.day))
    is XRackNativeTime -> XRackValue.Time(LocalTime.of(value.hour, value.minute, value.second))
    is XRackNativeRecord -> XRackValue.Record(value.type,
        value.names.indices.associate { value.names[it] to nativeValue(value.values[it]) })
    is XRackNativeList -> XRackValue.List(value.type, value.values.map(::nativeValue))
    else -> error("Unsupported XRack value for the mobile SDK")
}

internal fun interface XRackHostCallback {
    fun dispatch(arguments: Array<Any>): Any?
}
