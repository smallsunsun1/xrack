package dev.xrack.platform

import android.graphics.BitmapFactory
import com.google.zxing.BarcodeFormat
import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.MultiFormatReader
import com.google.zxing.NotFoundException
import com.google.zxing.RGBLuminanceSource
import com.google.zxing.Result
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.multi.GenericMultipleBarcodeReader
import java.io.File
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext

/** Decode text from QR codes and common barcodes in an app-local photo. */
object XRackBarcodeReader {
    enum class Format(val value: String) {
        Aztec("aztec"),
        Code128("code128"),
        Code39("code39"),
        Code93("code93"),
        DataMatrix("data-matrix"),
        Ean13("ean13"),
        Ean8("ean8"),
        Pdf417("pdf417"),
        Qr("qr"),
        UpcE("upce"),
    }

    data class Barcode(val format: Format, val text: String)

    suspend fun decodeImage(file: File): List<Barcode> = withContext(Dispatchers.Default) {
        ensureActive()
        val results = readImage(file)
        ensureActive()
        results
    }

    internal fun readImage(file: File): List<Barcode> {
        val options = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeFile(file.absolutePath, options)
        val longest = maxOf(options.outWidth, options.outHeight)
        if (longest <= 0) throw IOException("Android could not read this image.")

        var sample = 1
        while ((longest.toLong() + sample - 1) / sample > MAXIMUM_EDGE) sample *= 2
        options.inJustDecodeBounds = false
        options.inSampleSize = sample
        val bitmap = BitmapFactory.decodeFile(file.absolutePath, options)
            ?: throw IOException("Android could not decode this image.")
        val source = try {
            val pixels = IntArray(bitmap.width * bitmap.height)
            bitmap.getPixels(pixels, 0, bitmap.width, 0, 0, bitmap.width, bitmap.height)
            RGBLuminanceSource(bitmap.width, bitmap.height, pixels)
        } finally {
            bitmap.recycle()
        }

        fun decode(image: com.google.zxing.LuminanceSource): List<Result> = try {
            GenericMultipleBarcodeReader(MultiFormatReader()).decodeMultiple(
                BinaryBitmap(HybridBinarizer(image)), hints,
            ).asList()
        } catch (_: NotFoundException) {
            emptyList()
        }

        return (decode(source) + decode(source.invert()))
            .mapNotNull(::barcode)
            .distinct()
            .sortedWith(compareBy({ it.format.value }, { it.text }))
    }

    private fun barcode(result: Result): Barcode? {
        val format = when (result.barcodeFormat) {
            BarcodeFormat.AZTEC -> Format.Aztec
            BarcodeFormat.CODE_128 -> Format.Code128
            BarcodeFormat.CODE_39 -> Format.Code39
            BarcodeFormat.CODE_93 -> Format.Code93
            BarcodeFormat.DATA_MATRIX -> Format.DataMatrix
            BarcodeFormat.EAN_13, BarcodeFormat.UPC_A -> Format.Ean13
            BarcodeFormat.EAN_8 -> Format.Ean8
            BarcodeFormat.PDF_417 -> Format.Pdf417
            BarcodeFormat.QR_CODE -> Format.Qr
            BarcodeFormat.UPC_E -> Format.UpcE
            else -> return null
        }
        // Vision returns UPC-A in its equivalent zero-prefixed EAN-13 representation.
        val text = if (result.barcodeFormat == BarcodeFormat.UPC_A) "0${result.text}" else result.text
        return Barcode(format, text)
    }

    private const val MAXIMUM_EDGE = 2048
    private val hints = mapOf(
        DecodeHintType.TRY_HARDER to true,
        DecodeHintType.POSSIBLE_FORMATS to listOf(
            BarcodeFormat.AZTEC, BarcodeFormat.CODE_128, BarcodeFormat.CODE_39, BarcodeFormat.CODE_93,
            BarcodeFormat.DATA_MATRIX, BarcodeFormat.EAN_13, BarcodeFormat.UPC_A, BarcodeFormat.EAN_8,
            BarcodeFormat.PDF_417, BarcodeFormat.QR_CODE, BarcodeFormat.UPC_E,
        ),
    )
}
