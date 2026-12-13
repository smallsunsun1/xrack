package dev.xrack.platform

import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import java.io.ByteArrayOutputStream
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.withContext

/** A single document opened in its storage provider. */
class XRackOpenDocument private constructor(
    private val resolver: ContentResolver,
    private val uri: Uri,
    val name: String,
    val isWritable: Boolean,
) {
    /** Store this identifier in private app data. */
    val bookmark: String get() = uri.toString()

    suspend fun read(maxBytes: Int = 64 * 1024 * 1024): ByteArray =
        withContext(Dispatchers.IO) { readBytes(maxBytes) }

    /** Replace the original document with a complete new payload. */
    suspend fun replace(contents: ByteArray) = withContext(Dispatchers.IO) { replaceBytes(contents) }

    /** Release the app's persisted permissions for this document. */
    suspend fun releaseAccess() = withContext(Dispatchers.IO) { release(READ or WRITE) }

    internal fun readBytes(maxBytes: Int): ByteArray {
        require(maxBytes > 0) { "The document read limit must be positive." }
        val input = resolver.openInputStream(uri) ?: throw IOException("The provider did not open the document.")
        return input.use {
            val bytes = ByteArrayOutputStream()
            copyWithinBudget(it, bytes, maxBytes.toLong(), "The document exceeds the requested byte limit.")
            bytes.toByteArray()
        }
    }

    internal fun replaceBytes(contents: ByteArray) {
        check(isWritable) { "This handle was opened for reading." }
        val output = resolver.openOutputStream(uri, "wt")
            ?: throw IOException("The provider did not open the document for replacement.")
        output.use { it.write(contents) }
    }

    private fun release(modes: Int) {
        releaseModes(resolver, uri, modes)
    }

    internal class Selection(val document: XRackOpenDocument, private val added: Int) {
        fun discard() {
            runCatching { document.release(added) }
        }
    }

    companion object {
        private const val READ = Intent.FLAG_GRANT_READ_URI_PERMISSION
        private const val WRITE = Intent.FLAG_GRANT_WRITE_URI_PERMISSION

        suspend fun restore(context: Context, bookmark: String, writable: Boolean = false): XRackOpenDocument =
            withContext(Dispatchers.IO) { open(context, bookmark, writable, persisted = true) }

        /** Forget a bookmark even if the provider has removed the file. */
        suspend fun releaseAccess(context: Context, bookmark: String) =
            withContext(Dispatchers.IO) { forget(context, bookmark) }

        internal suspend fun remember(context: Context, data: Intent?, writable: Boolean): Selection {
            val uri = XRackPicker.selectedUris(data).single()
            val modes = modes(writable)
            require((data?.flags ?: 0) and modes == modes) { "The picker did not grant the requested document access." }
            var selection: Selection? = null
            try {
                return withContext(Dispatchers.IO) {
                    val document = open(context, uri.toString(), writable, persisted = false)
                    val before = persistedModes(context.contentResolver, uri)
                    retain(context, uri.toString(), writable)
                    Selection(document, modes and before.inv()).also { selection = it }
                }
            } catch (failure: kotlinx.coroutines.CancellationException) {
                withContext(Dispatchers.IO + NonCancellable) { selection?.discard() }
                throw failure
            }
        }

        internal fun open(context: Context, location: String, writable: Boolean, persisted: Boolean): XRackOpenDocument {
            val uri = documentUri(context, location)
            val resolver = context.contentResolver
            if (persisted) {
                val modes = modes(writable)
                check(persistedModes(resolver, uri) and modes == modes) { "Android no longer grants the requested document access." }
            }
            val name = resolver.query(
                uri, arrayOf(Document.COLUMN_DISPLAY_NAME, Document.COLUMN_MIME_TYPE, Document.COLUMN_FLAGS),
                null, null, null,
            )?.use { cursor ->
                if (!cursor.moveToFirst() || cursor.getString(1) == Document.MIME_TYPE_DIR) return@use null
                val flags = cursor.getInt(2)
                check(flags and Document.FLAG_VIRTUAL_DOCUMENT == 0) { "Choose a document with readable file content." }
                check(!writable || flags and Document.FLAG_SUPPORTS_WRITE != 0) { "This provider only permits reading the selected document." }
                cursor.getString(0)
            }
            return XRackOpenDocument(resolver, uri, checkNotNull(name) { "The selected document is no longer available." }, writable)
        }

        internal fun retain(context: Context, location: String, writable: Boolean) {
            val uri = documentUri(context, location)
            val requested = modes(writable)
            val resolver = context.contentResolver
            if (persistedModes(resolver, uri) and requested != requested) {
                resolver.takePersistableUriPermission(uri, requested)
            }
        }

        internal fun forget(context: Context, location: String) {
            releaseModes(context.contentResolver, documentUri(context, location), READ or WRITE)
        }

        private fun modes(writable: Boolean) = if (writable) READ or WRITE else READ

        private fun documentUri(context: Context, location: String): Uri = Uri.parse(location).also {
            require(it.scheme == "content" && DocumentsContract.isDocumentUri(context, it)) {
                "Expected a single-document content URI."
            }
        }

        private fun persistedModes(resolver: ContentResolver, uri: Uri): Int {
            val permission = resolver.persistedUriPermissions.firstOrNull { it.uri == uri } ?: return 0
            return (if (permission.isReadPermission) READ else 0) or (if (permission.isWritePermission) WRITE else 0)
        }

        private fun releaseModes(resolver: ContentResolver, uri: Uri, modes: Int) {
            val granted = persistedModes(resolver, uri) and modes
            if (granted != 0) resolver.releasePersistableUriPermission(uri, granted)
        }
    }
}
