package dev.xrack.platform

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.graphics.BitmapFactory
import android.media.Image
import com.google.zxing.BarcodeFormat
import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.MultiFormatReader
import com.google.zxing.NotFoundException
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.RGBLuminanceSource
import com.google.zxing.ReaderException
import com.google.zxing.Result
import com.google.zxing.common.BitArray
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.multi.GenericMultipleBarcodeReader
import com.google.zxing.oned.MultiFormatOneDReader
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

    /** Open a live scanner. The host must declare and grant CAMERA before calling. */
    suspend fun scan(activity: Activity): Barcode? {
        check(XRackMediaPermissions.status(activity, XRackMediaPermissions.Permission.CAMERA) ==
            XRackMediaPermissions.Status.GRANTED) { "Grant ${Manifest.permission.CAMERA} before scanning." }
        return XRackPicker.open(
            activity,
            { host, code ->
                @Suppress("DEPRECATION")
                host.startActivityForResult(Intent(host, XRackBarcodeScannerActivity::class.java), code)
            },
        ) { _, result ->
            result?.getStringExtra(SCAN_ERROR)?.let { throw IOException(it) }
            val type = result?.getStringExtra(SCAN_FORMAT)
            val format = Format.entries.firstOrNull { it.value == type }
                ?: throw IOException("The scanner returned an unknown barcode format.")
            val text = result?.getStringExtra(SCAN_TEXT)
                ?: throw IOException("The scanner returned no barcode text.")
            Barcode(format, text)
        }
    }

    internal const val SCAN_FORMAT = "dev.xrack.barcode.FORMAT"
    internal const val SCAN_TEXT = "dev.xrack.barcode.TEXT"
    internal const val SCAN_ERROR = "dev.xrack.barcode.ERROR"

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

    internal class FrameDecoder {
        private val reader = MultiFormatReader().apply { setHints(hints) }
        private val linearReader = MultiFormatOneDReader(hints)
        private var luma = ByteArray(0)
        private var rotated = ByteArray(0)

        fun decode(image: Image): Barcode? {
            val crop = image.cropRect
            val width = crop.width()
            val height = crop.height()
            if (width <= 0 || height <= 0 || maxOf(width, height) > MAXIMUM_EDGE) return null
            val plane = image.planes.firstOrNull() ?: return null
            val pixels = plane.buffer
            val stride = plane.rowStride
            val step = plane.pixelStride
            if (luma.size != width * height) luma = ByteArray(width * height)
            for (row in 0 until height) {
                val start = (row + crop.top) * stride + crop.left * step
                if (start + (width - 1) * step >= pixels.limit()) return null
                if (step == 1) {
                    pixels.position(start)
                    pixels.get(luma, row * width, width)
                } else {
                    for (column in 0 until width) luma[row * width + column] = pixels.get(start + column * step)
                }
            }
            (scan(luma, width, height) ?: scanRows(luma, width, height))?.let { return it }
            if (rotated.size != luma.size) rotated = ByteArray(luma.size)
            for (row in 0 until height) {
                for (column in 0 until width) {
                    rotated[(width - 1 - column) * height + row] = luma[row * width + column]
                }
            }
            return scan(rotated, height, width) ?: scanRows(rotated, height, width)
        }

        private fun scan(pixels: ByteArray, width: Int, height: Int): Barcode? {
            val source = PlanarYUVLuminanceSource(pixels, width, height, 0, 0, width, height, false)
            return try {
                barcode(reader.decodeWithState(BinaryBitmap(HybridBinarizer(source))))
            } catch (_: NotFoundException) {
                null
            } finally {
                reader.reset()
            }
        }

        private fun scanRows(pixels: ByteArray, width: Int, height: Int): Barcode? {
            val row = BitArray(width)
            for (fraction in 1..7) {
                val y = height * fraction / 8
                val offset = y * width
                var darkest = 255
                var lightest = 0
                for (x in 0 until width) {
                    val value = pixels[offset + x].toInt() and 255
                    darkest = minOf(darkest, value)
                    lightest = maxOf(lightest, value)
                }
                if (lightest - darkest < 24) continue
                val threshold = (darkest + lightest) / 2
                row.clear()
                // A per-row threshold also preserves narrow bars in frames where the
                // general-purpose image binarizer cannot recover a linear barcode.
                for (x in 0 until width) {
                    if ((pixels[offset + x].toInt() and 255) < threshold) row.set(x)
                }
                readRow(y, row)?.let { return it }
                row.reverse()
                readRow(y, row)?.let { return it }
            }
            return null
        }

        private fun readRow(y: Int, row: BitArray): Barcode? = try {
            barcode(linearReader.decodeRow(y, row, hints))
        } catch (_: ReaderException) {
            null
        } finally {
            linearReader.reset()
        }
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
