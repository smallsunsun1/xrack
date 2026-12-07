package dev.xrack.platform

import android.app.Activity
import android.content.Intent
import android.webkit.MimeTypeMap
import java.io.File
import java.io.IOException
import java.nio.file.Files
import java.util.Locale
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.withContext

/** Uses Android's system file browser to import and export app-owned copies. */
object XRackDocumentPicker {
    /** Returns null on dismissal. Keep the batch open while reading its files. */
    @Suppress("DEPRECATION")
    suspend fun pickFiles(
        activity: Activity,
        mimeTypes: List<String> = listOf("*/*"),
        limit: Int = 1,
        maxTotalBytes: Long = 64L * 1024 * 1024,
    ): XRackOpenedDocuments? {
        require(mimeTypes.isNotEmpty() && mimeTypes.none(String::isBlank)) { "Specify at least one MIME type." }
        require(limit in 1..32) { "The file selection limit must be between 1 and 32." }
        require(maxTotalBytes > 0) { "The file selection byte limit must be positive." }
        val picker = Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE)
            .setType(mimeTypes.singleOrNull() ?: "*/*")
            .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, limit > 1)
        if (mimeTypes.size > 1) picker.putExtra(Intent.EXTRA_MIME_TYPES, mimeTypes.toTypedArray())
        return XRackPicker.open(
            activity,
            { host, code -> host.startActivityForResult(picker, code) },
            XRackOpenedDocuments::close,
        ) { host, result ->
            val uris = XRackPicker.selectedUris(result)
            require(uris.size <= limit) { "Choose no more than $limit files." }
            XRackOpenedDocuments.copyFromUris(host, uris, maxTotalBytes)
        }
    }

    /** Returns true once a private snapshot has been written to the user-selected destination. */
    @Suppress("DEPRECATION")
    suspend fun exportFile(
        activity: Activity,
        source: File,
        mimeType: String? = null,
        maxTotalBytes: Long = 64L * 1024 * 1024,
    ): Boolean {
        require(source.isAbsolute) { "The export source must be an absolute file path." }
        require(maxTotalBytes > 0) { "The export byte limit must be positive." }
        val type = mimeType ?: MimeTypeMap.getSingleton()
            .getMimeTypeFromExtension(source.extension.lowercase(Locale.ROOT)) ?: "application/octet-stream"
        require(type.isNotBlank() && '*' !in type) { "Specify a concrete MIME type to export a file." }
        val context = activity.applicationContext
        var staging: File? = null
        try {
            val copy = withContext(Dispatchers.IO) {
                val directory = Files.createTempDirectory(context.cacheDir.toPath(), "xrack-export-").toFile()
                staging = directory
                val target = File(directory, source.name)
                source.inputStream().use { input ->
                    target.outputStream().use { output ->
                        copyWithinBudget(input, output, maxTotalBytes, "The exported file exceeds the requested byte limit.")
                    }
                }
                target
            }
            val picker = Intent(Intent.ACTION_CREATE_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE)
                .setType(type).putExtra(Intent.EXTRA_TITLE, source.name)
            return XRackPicker.open(activity, { host, code -> host.startActivityForResult(picker, code) }) { host, result ->
                val uri = XRackPicker.selectedUris(result).single()
                withContext(Dispatchers.IO) {
                    copy.inputStream().use { input ->
                        val output = host.contentResolver.openOutputStream(uri, "wt")
                            ?: throw IOException("Could not open the export destination.")
                        output.use { input.copyTo(it) }
                    }
                    true
                }
            } ?: false
        } finally {
            staging?.let { directory ->
                withContext(Dispatchers.IO + NonCancellable) { directory.deleteRecursively() }
            }
        }
    }
}
