package dev.xrack.platform

import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** A persisted Storage Access Framework grant for a folder chosen by the user. */
class XRackDocumentDirectory private constructor(
    private val resolver: ContentResolver,
    private val tree: Uri,
    val isWritable: Boolean,
) {
    /** Store this identifier in app-private data to restore the grant on a later launch. */
    val bookmark: String get() = tree.toString()

    /** List the immediate children of the selected directory. */
    suspend fun entries(): List<Entry> = children(rootId)

    /** Create a child directory using this handle's write grant. */
    suspend fun createDirectory(name: String): Entry = create(rootId, name, Document.MIME_TYPE_DIR, null)

    /** Save a new document with the requested name. Existing documents are preserved. */
    suspend fun createFile(name: String, mimeType: String, data: ByteArray): Entry =
        create(rootId, name, mimeType, data)

    /** Forget both persisted permissions, including an earlier write grant for the same URI. */
    suspend fun releaseAccess() = withContext(Dispatchers.IO) { release(READ or WRITE) }

    /** Remove this application's persisted read grant. Other handles to this bookmark lose access too. */
    suspend fun releaseReadAccess() {
        withContext(Dispatchers.IO) { release(READ) }
    }

    private val rootId get() = DocumentsContract.getTreeDocumentId(tree)

    private fun documentUri(id: String): Uri = DocumentsContract.buildDocumentUriUsingTree(tree, id)

    private fun release(modes: Int) {
        val granted = modes and persistedModes()
        if (granted != 0) resolver.releasePersistableUriPermission(tree, granted)
    }

    private fun requireReadAccess() {
        check(persistedModes() and READ != 0) { "Android no longer grants read access to this folder." }
    }

    private fun persistedModes(): Int {
        val permission = resolver.persistedUriPermissions.firstOrNull { it.uri == tree } ?: return 0
        return (if (permission.isReadPermission) READ else 0) or (if (permission.isWritePermission) WRITE else 0)
    }

    private fun requireDirectory(parent: String = rootId, writing: Boolean = false, persisted: Boolean = true) {
        if (persisted) {
            val modes = persistedModes()
            check(modes and READ != 0) { "Android no longer grants read access to this folder." }
            if (writing) check(modes and WRITE != 0 && isWritable) { "The folder has no write grant." }
        }
        val flags = resolver.query(
            documentUri(parent), arrayOf(Document.COLUMN_MIME_TYPE, Document.COLUMN_FLAGS), null, null, null,
        )?.use {
            if (it.moveToFirst() && it.getString(0) == Document.MIME_TYPE_DIR) it.getInt(1) else null
        }
        checkNotNull(flags) { "The selected folder is no longer available." }
        if (writing) check(flags and Document.FLAG_DIR_SUPPORTS_CREATE != 0) {
            "This document provider does not allow creating items in the folder."
        }
    }

    private fun queryChildren(parent: String, columns: Array<String>) = checkNotNull(resolver.query(
        DocumentsContract.buildChildDocumentsUriUsingTree(tree, parent), columns, null, null, null,
    )) { "The document provider did not list the folder." }

    private fun copyFolder(parent: String, target: File, budget: CopyBudget, ancestors: MutableSet<String>) {
        check(ancestors.size < 32 && ancestors.add(parent)) { "The selected folder has too many nested levels." }
        check(target.mkdir()) { "Could not create the folder copy." }
        val columns = arrayOf(Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME, Document.COLUMN_MIME_TYPE)
        queryChildren(parent, columns).use { cursor ->
            while (cursor.moveToNext()) {
                check(budget.entries > 0) { "The selected folders contain too many items." }
                budget.entries--
                val id = checkNotNull(cursor.getString(0)) { "A folder item has no document ID." }
                val name = checkNotNull(cursor.getString(1)) { "A folder item has no name." }
                val destination = target.resolve(childName(name))
                if (cursor.getString(2) == Document.MIME_TYPE_DIR) {
                    copyFolder(id, destination, budget, ancestors)
                } else {
                    check(destination.createNewFile()) { "The folder contains duplicate item names." }
                    val input = checkNotNull(resolver.openInputStream(documentUri(id))) { "Could not open the folder item." }
                    input.use { source ->
                        destination.outputStream().use { output ->
                            budget.bytes -= copyWithinBudget(source, output, budget.bytes, "The selected folders exceed 64 MiB.")
                        }
                    }
                }
            }
        }
        ancestors.remove(parent)
    }

    private class CopyBudget(var entries: Int = 2_048, var bytes: Long = 64L * 1024 * 1024)

    private suspend fun children(parent: String): List<Entry> = withContext(Dispatchers.IO) {
        requireReadAccess()
        queryChildren(parent, arrayOf(Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME, Document.COLUMN_MIME_TYPE)).use {
            buildList {
                while (it.moveToNext()) {
                    val id = it.getString(0) ?: continue
                    val name = it.getString(1) ?: continue
                    add(Entry(this@XRackDocumentDirectory, id, name,
                        it.getString(2) == Document.MIME_TYPE_DIR))
                }
            }
        }
    }

    private suspend fun create(parent: String, name: String, mimeType: String, data: ByteArray?): Entry =
        withContext(Dispatchers.IO) { createItem(parent, name, mimeType, data, persisted = true) }

    private fun createItem(parent: String, name: String, mimeType: String, data: ByteArray?, persisted: Boolean): Entry {
        if (data != null) require(mimeType.contains('/') && '*' !in mimeType && mimeType != Document.MIME_TYPE_DIR) {
            "Specify a concrete file MIME type."
        }
        require(name.isNotBlank() && name != "." && name != ".." && name.none { it in "/\\\u0000" }) {
            "Specify a single file or folder name."
        }
        requireDirectory(parent, writing = true, persisted = persisted)
        queryChildren(parent, arrayOf(Document.COLUMN_DISPLAY_NAME)).use {
            while (it.moveToNext()) check(it.getString(0) != name) { "An item with that name already exists." }
        }
        val created = checkNotNull(DocumentsContract.createDocument(resolver, documentUri(parent), mimeType, name)) {
            "The document provider could not create the item."
        }
        try {
            val entry = resolver.query(created, arrayOf(Document.COLUMN_DISPLAY_NAME, Document.COLUMN_MIME_TYPE), null, null, null)
                ?.use {
                    if (it.moveToFirst() && it.getString(0) == name) {
                        Entry(this@XRackDocumentDirectory, DocumentsContract.getDocumentId(created), name,
                            it.getString(1) == Document.MIME_TYPE_DIR)
                    } else null
                }
            check(entry != null) { "The document provider did not create an item with the requested name." }
            check(entry.isDirectory == (data == null)) { "The document provider changed the item type." }
            if (data != null) {
                val output = resolver.openOutputStream(created) ?: throw IOException("Could not open the new document.")
                output.use { it.write(data) }
            }
            return entry
        } catch (error: Exception) {
            // createDocument returns the identity of a new item, which is the only one we clean up.
            try {
                check(DocumentsContract.deleteDocument(resolver, created)) { "Could not remove the incomplete document." }
            } catch (cleanup: Exception) {
                error.addSuppressed(cleanup)
            }
            throw error
        }
    }

    private suspend fun read(id: String, maxBytes: Int): ByteArray = withContext(Dispatchers.IO) {
        require(maxBytes > 0) { "The file byte limit must be positive." }
        requireReadAccess()
        val uri = documentUri(id)
        val input = checkNotNull(resolver.openInputStream(uri)) { "Could not open the folder item." }
        input.use {
            val bytes = ByteArrayOutputStream()
            copyWithinBudget(it, bytes, maxBytes.toLong(), "The file exceeds the requested byte limit.")
            bytes.toByteArray()
        }
    }

    class Entry internal constructor(
        private val folder: XRackDocumentDirectory,
        internal val id: String,
        val name: String,
        val isDirectory: Boolean,
    ) {
        /** List an authorized subdirectory. */
        suspend fun entries(): List<Entry> {
            check(isDirectory) { "The item is not a directory." }
            return folder.children(id)
        }

        suspend fun createDirectory(name: String): Entry {
            check(isDirectory) { "The item is not a directory." }
            return folder.create(id, name, Document.MIME_TYPE_DIR, null)
        }

        suspend fun createFile(name: String, mimeType: String, data: ByteArray): Entry {
            check(isDirectory) { "The item is not a directory." }
            return folder.create(id, name, mimeType, data)
        }

        /** Read a file without exposing a raw filesystem path to its document provider. */
        suspend fun read(maxBytes: Int = 64 * 1024 * 1024): ByteArray {
            check(!isDirectory) { "The item is a directory." }
            return folder.read(id, maxBytes)
        }
    }

    internal data class Selection(val directory: XRackDocumentDirectory, val acquired: Int) {
        fun discard() {
            if (acquired != 0) runCatching { directory.release(acquired) }
        }
    }

    companion object {
        private const val READ = Intent.FLAG_GRANT_READ_URI_PERMISSION
        private const val WRITE = Intent.FLAG_GRANT_WRITE_URI_PERMISSION

        private fun childName(name: String): String {
            check(name.isNotBlank() && name != "." && name != ".." && name.none { it in "/\\\u0000" }) {
                "A folder item has an invalid name."
            }
            return name
        }

        /** Copy a batch under its live picker grants. The Rust caller owns the staging directory. */
        internal fun copyAuthorizedFolders(context: Context, locations: Array<String>, directory: File): Array<String> {
            val budget = CopyBudget()
            return locations.mapIndexed { index, location ->
                val folder = open(context, Uri.parse(location), writable = false)
                val root = folder.rootId
                val name = folder.resolver.query(
                    folder.documentUri(root), arrayOf(Document.COLUMN_DISPLAY_NAME, Document.COLUMN_MIME_TYPE), null, null, null,
                )?.use {
                    if (it.moveToFirst() && it.getString(1) == Document.MIME_TYPE_DIR) it.getString(0) else null
                }
                val staging = directory.resolve(index.toString())
                check(staging.mkdir()) { "Could not prepare the folder copy." }
                val target = staging.resolve(childName(checkNotNull(name) { "The selected folder is unavailable." }))
                folder.copyFolder(root, target, budget, mutableSetOf())
                target.absolutePath
            }.toTypedArray()
        }

        internal fun checkPersistedDirectory(context: Context, location: String, writable: Boolean) {
            open(context, Uri.parse(location), writable).requireDirectory(writing = writable)
        }

        /** Shared by the standalone Rust host, which may use a live picker grant. */
        internal fun createAuthorizedItem(context: Context, location: String, name: String, mimeType: String, data: ByteArray?): String {
            val uri = Uri.parse(location)
            require(uri.scheme == "content" && DocumentsContract.isTreeUri(uri)) { "Expected an Android document tree URI." }
            val rootId = DocumentsContract.getTreeDocumentId(uri)
            val authority = checkNotNull(uri.authority) { "The document provider has no authority." }
            val tree = DocumentsContract.buildTreeDocumentUri(authority, rootId)
            val folder = open(context, tree, writable = true)
            val parent = if (DocumentsContract.isDocumentUri(context, uri)) DocumentsContract.getDocumentId(uri) else rootId
            val entry = folder.createItem(parent, name, mimeType, data, persisted = false)
            return folder.documentUri(entry.id).toString()
        }

        /** Restore a previously chosen folder and check that its read grant still exists. */
        suspend fun restore(context: Context, bookmark: String): XRackDocumentDirectory =
            restore(context, bookmark, writable = false)

        /** Restore the requested persisted access and check that the folder is still available. */
        suspend fun restore(context: Context, bookmark: String, writable: Boolean): XRackDocumentDirectory =
            withContext(Dispatchers.IO) {
                open(context, Uri.parse(bookmark), writable).also { it.requireDirectory(writing = writable) }
            }

        /** Release a saved grant even when the original folder has moved or been removed. */
        suspend fun releaseReadAccess(context: Context, bookmark: String) {
            open(context, Uri.parse(bookmark), false).releaseReadAccess()
        }

        /** Release both grants even if the selected directory has moved or been removed. */
        suspend fun releaseAccess(context: Context, bookmark: String) {
            open(context, Uri.parse(bookmark), false).releaseAccess()
        }

        internal fun remember(context: Context, result: Intent?, writable: Boolean): Selection {
            val intent = requireNotNull(result) { "The picker returned no folder result." }
            val uri = requireNotNull(intent.data) { "The picker returned no folder URI." }
            val directory = open(context, uri, writable)
            val requested = if (writable) READ or WRITE else READ
            val acquired = requested and directory.persistedModes().inv()
            if (acquired != 0) {
                check(intent.flags and acquired == acquired) { "The picker did not grant the requested folder access." }
                directory.resolver.takePersistableUriPermission(uri, acquired)
            }
            return Selection(directory, acquired)
        }

        private fun open(context: Context, uri: Uri, writable: Boolean): XRackDocumentDirectory {
            require(uri.scheme == "content" && DocumentsContract.isTreeUri(uri)) {
                "The folder bookmark is not an Android document tree URI."
            }
            return XRackDocumentDirectory(context.applicationContext.contentResolver, uri, writable)
        }
    }
}
