package dev.xrack.platform

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ContentProvider
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.provider.OpenableColumns
import android.provider.MediaStore
import java.io.File
import java.io.FileNotFoundException
import java.io.IOException

/** Grants a camera app access to one output file in an XRack-owned cache directory. */
class XRackCameraProvider : ContentProvider() {
    companion object {
        internal const val GRANTS = Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION

        private val directoryName = Regex("xrack-camera-[A-Za-z0-9]+")

        @JvmStatic
        fun output(context: Context, directory: String): Uri = Uri.Builder()
            .scheme("content").authority(authority(context)).appendPath(directory).build()

        @Suppress("DEPRECATION")
        internal fun launch(activity: Activity, requestCode: Int, output: Uri): Boolean {
            val camera = Intent(MediaStore.ACTION_IMAGE_CAPTURE).putExtra(MediaStore.EXTRA_OUTPUT, output)
                .addFlags(GRANTS)
            camera.clipData = ClipData.newRawUri("photo", output)
            return try {
                activity.startActivityForResult(camera, requestCode)
                true
            } catch (_: ActivityNotFoundException) {
                false
            }
        }

        private fun authority(context: Context) = "${context.packageName}.xrack.camera"
    }

    private fun resolve(uri: Uri): File {
        val application = context ?: throw FileNotFoundException("Camera context is unavailable")
        val directoryName = uri.pathSegments.singleOrNull()
        if (uri.authority != authority(application) || directoryName == null ||
            !Companion.directoryName.matches(directoryName)
        ) {
            throw FileNotFoundException("Invalid camera output URI")
        }
        try {
            val directory = File(application.cacheDir.canonicalFile, directoryName)
            val image = File(directory, "capture.jpg")
            if (!directory.isDirectory || directory != directory.canonicalFile || image != image.canonicalFile) {
                throw FileNotFoundException("Camera output is outside its temporary directory")
            }
            return image
        } catch (error: IOException) {
            throw FileNotFoundException("Camera output is unavailable").apply { initCause(error) }
        }
    }

    override fun onCreate() = true
    override fun getType(uri: Uri) = "image/jpeg"

    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor =
        ParcelFileDescriptor.open(resolve(uri), ParcelFileDescriptor.parseMode(mode))

    override fun query(
        uri: Uri, projection: Array<out String>?, selection: String?,
        selectionArgs: Array<out String>?, sortOrder: String?,
    ): Cursor? {
        val image = try { resolve(uri) } catch (_: FileNotFoundException) { return null }
        val columns = projection ?: arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE)
        return MatrixCursor(columns, 1).apply {
            addRow(columns.map { column ->
                when (column) {
                    OpenableColumns.DISPLAY_NAME -> image.name
                    OpenableColumns.SIZE -> image.length()
                    else -> null
                }
            })
        }
    }

    override fun insert(uri: Uri, values: ContentValues?): Uri? = throw UnsupportedOperationException()
    override fun update(uri: Uri, values: ContentValues?, selection: String?, args: Array<out String>?): Int =
        throw UnsupportedOperationException()
    override fun delete(uri: Uri, selection: String?, args: Array<out String>?): Int =
        throw UnsupportedOperationException()
}
