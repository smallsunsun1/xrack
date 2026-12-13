package dev.xrack.platform

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.provider.DocumentsContract
import android.webkit.MimeTypeMap
import java.io.File
import java.io.IOException
import java.nio.file.Files
import java.util.Locale
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

/** Uses Android's system file browser to import and export app-owned copies. */
object XRackDocumentPicker {
    private val folderPicker = Mutex()
    private val documentPicker = Mutex()

    /** Open an original document and retain the requested access across launches. */
    @Suppress("DEPRECATION")
    suspend fun openDocument(
        activity: Activity, mimeTypes: List<String> = listOf("*/*"), writable: Boolean = false,
    ): XRackOpenDocument? = documentPicker.withLock {
        require(mimeTypes.isNotEmpty() && mimeTypes.none(String::isBlank)) { "Specify at least one MIME type." }
        val picker = Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE)
            .setType(mimeTypes.singleOrNull() ?: "*/*")
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION)
        if (writable) picker.addFlags(Intent.FLAG_GRANT_WRITE_URI_PERMISSION)
        if (mimeTypes.size > 1) picker.putExtra(Intent.EXTRA_MIME_TYPES, mimeTypes.toTypedArray())
        XRackPicker.open(
            activity,
            { host, code -> host.startActivityForResult(picker, code) },
            XRackOpenDocument.Selection::discard,
        ) { host, data -> XRackOpenDocument.remember(host, data, writable) }?.document
    }

    /** Pick a folder and retain its read grant across launches. Null means the picker was dismissed. */
    suspend fun pickDirectory(activity: Activity, initialUri: Uri? = null): XRackDocumentDirectory? =
        pickDirectory(activity, initialUri, writable = false)

    /** Pick a folder and retain the requested read or read/write access across launches. */
    @Suppress("DEPRECATION")
    suspend fun pickDirectory(activity: Activity, initialUri: Uri? = null, writable: Boolean): XRackDocumentDirectory? =
        folderPicker.withLock {
            pickDirectoryGrant(activity, initialUri, writable)?.directory
        }

    @Suppress("DEPRECATION")
    private suspend fun pickDirectoryGrant(activity: Activity, initialUri: Uri?, writable: Boolean): XRackDocumentDirectory.Selection? {
        val picker = Intent(Intent.ACTION_OPEN_DOCUMENT_TREE)
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION)
        if (writable) picker.addFlags(Intent.FLAG_GRANT_WRITE_URI_PERMISSION)
        if (initialUri != null) picker.putExtra(DocumentsContract.EXTRA_INITIAL_URI, initialUri)
        return XRackPicker.open(
            activity,
            { host, code -> host.startActivityForResult(picker, code) },
            XRackDocumentDirectory.Selection::discard,
        ) { host, data -> XRackDocumentDirectory.remember(host, data, writable) }
    }

    internal suspend fun importFolders(
        activity: Activity, initialUri: Uri?, multiple: Boolean,
        confirm: suspend (Int) -> FolderChoice,
    ): XRackOpenedDocuments? = folderPicker.withLock {
        val grants = mutableListOf<XRackDocumentDirectory.Selection>()
        val locations = linkedSetOf<String>()
        try {
            do {
                val selection = pickDirectoryGrant(activity, initialUri, writable = false) ?: return@withLock null
                grants += selection
                locations += selection.directory.bookmark
                check(locations.size <= 32) { "Choose at most 32 folders per import." }
                val choice = if (multiple) confirm(locations.size) else FolderChoice.IMPORT
                if (choice == FolderChoice.CANCEL) return@withLock null
            } while (choice == FolderChoice.ADD)
            XRackOpenedDocuments.copyFromFolders(activity, locations.toList())
        } finally {
            grants.asReversed().forEach(XRackDocumentDirectory.Selection::discard)
        }
    }

    internal enum class FolderChoice { IMPORT, ADD, CANCEL }

    /** Returns null on dismissal. Keep the batch open while reading its files. */
    @Suppress("DEPRECATION")
    suspend fun pickFiles(
        activity: Activity,
        mimeTypes: List<String> = listOf("*/*"),
        limit: Int = 1,
        maxTotalBytes: Long = 64L * 1024 * 1024,
    ): XRackOpenedDocuments? = pickFiles(activity, mimeTypes, limit, maxTotalBytes, "", null)

    @Suppress("DEPRECATION")
    internal suspend fun pickFiles(
        activity: Activity, mimeTypes: List<String>, limit: Int, maxTotalBytes: Long,
        title: String, initialUri: Uri?, acceptFile: (File) -> File = { it },
    ): XRackOpenedDocuments? {
        require(mimeTypes.isNotEmpty() && mimeTypes.none(String::isBlank)) { "Specify at least one MIME type." }
        require(limit in 1..32) { "The file selection limit must be between 1 and 32." }
        require(maxTotalBytes > 0) { "The file selection byte limit must be positive." }
        val picker = Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE)
            .setType(mimeTypes.singleOrNull() ?: "*/*")
            .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, limit > 1)
        if (mimeTypes.size > 1) picker.putExtra(Intent.EXTRA_MIME_TYPES, mimeTypes.toTypedArray())
        if (title.isNotEmpty()) picker.putExtra(Intent.EXTRA_TITLE, title)
        if (initialUri != null) picker.putExtra(DocumentsContract.EXTRA_INITIAL_URI, initialUri)
        return XRackPicker.open(
            activity,
            { host, code -> host.startActivityForResult(picker, code) },
            XRackOpenedDocuments::close,
        ) { host, result ->
            val uris = XRackPicker.selectedUris(result)
            require(uris.size <= limit) { "Choose no more than $limit files." }
            XRackOpenedDocuments.copyFromUris(host, uris, maxTotalBytes, acceptFile)
        }
    }

    /** Returns true once a private snapshot has been written to the user-selected destination. */
    @Suppress("DEPRECATION")
    suspend fun exportFile(
        activity: Activity,
        source: File,
        mimeType: String? = null,
        maxTotalBytes: Long = 64L * 1024 * 1024,
    ): Boolean = exportFile(activity, source, source.name, mimeType, maxTotalBytes)

    @Suppress("DEPRECATION")
    internal suspend fun exportFile(
        activity: Activity, source: File, name: String, mimeType: String?, maxTotalBytes: Long,
    ): Boolean {
        require(source.isAbsolute) { "The export source must be an absolute file path." }
        require(name.isNotBlank() && name != "." && name != ".." && name.none { it in "/\\\u0000" }) {
            "The suggested export name must be a single file name."
        }
        require(maxTotalBytes > 0) { "The export byte limit must be positive." }
        val type = mimeType ?: MimeTypeMap.getSingleton()
            .getMimeTypeFromExtension(File(name).extension.lowercase(Locale.ROOT)) ?: "application/octet-stream"
        require(type.isNotBlank() && '*' !in type) { "Specify a concrete MIME type to export a file." }
        val context = activity.applicationContext
        var staging: File? = null
        try {
            val copy = withContext(Dispatchers.IO) {
                check(source.isFile) { "The export source must be a file." }
                val directory = Files.createTempDirectory(context.cacheDir.toPath(), "xrack-export-").toFile()
                staging = directory
                val target = File(directory, name)
                source.inputStream().use { input ->
                    target.outputStream().use { output ->
                        copyWithinBudget(input, output, maxTotalBytes, "The exported file exceeds the requested byte limit.")
                    }
                }
                target
            }
            val picker = Intent(Intent.ACTION_CREATE_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE)
                .setType(type).putExtra(Intent.EXTRA_TITLE, name)
            return XRackPicker.open(activity, { host, code -> host.startActivityForResult(picker, code) }) { host, result ->
                val uri = XRackPicker.selectedUris(result).single()
                withContext(Dispatchers.IO) {
                    try {
                        copy.inputStream().use { input ->
                            val output = host.contentResolver.openOutputStream(uri, "wt")
                                ?: throw IOException("Could not open the export destination.")
                            output.use { input.copyTo(it) }
                        }
                    } catch (failure: Exception) {
                        // ACTION_CREATE_DOCUMENT only grants access to the newly created output here.
                        runCatching { DocumentsContract.deleteDocument(host.contentResolver, uri) }
                        throw failure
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
