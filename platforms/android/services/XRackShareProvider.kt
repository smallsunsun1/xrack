package dev.xrack.platform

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
import android.webkit.MimeTypeMap
import java.io.File
import java.io.FileNotFoundException
import java.io.IOException
import java.nio.file.Files
import java.nio.file.attribute.FileTime
import java.util.Locale
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.TimeUnit

/** Serves copies of files explicitly shared by the app under temporary read-only grants. */
class XRackShareProvider : ContentProvider() {
    companion object {
        private val keepMillis = TimeUnit.DAYS.toMillis(1)
        private val batchName = Regex("[0-9a-f-]{36}")
        private val itemName = Regex("[0-9]+")
        private val columns = arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE)
        private val heldDragBatches = ConcurrentHashMap.newKeySet<File>()

        @JvmStatic
        fun prepare(context: Context, sources: Array<String>): Intent = prepare(context, sources, null)

        internal fun prepare(context: Context, sources: Array<String>, maxTotalBytes: Long?): Intent {
            require(sources.isNotEmpty()) { "Choose at least one file to share." }
            val root = root(context)
            Files.createDirectories(root.toPath())
            root.listFiles { file -> batchName.matches(file.name) && expired(file) }?.forEach(::removeBatch)
            val batch = File(root, UUID.randomUUID().toString())
            Files.createDirectory(batch.toPath())
            try {
                val uris = ArrayList<Uri>(sources.size)
                var type: String? = null
                var remaining = maxTotalBytes
                for ((index, path) in sources.withIndex()) {
                    val source = File(path)
                    if (!source.isAbsolute || !source.isFile) {
                        throw IOException("The share source must be an existing file with an absolute path.")
                    }
                    val directory = File(batch, index.toString())
                    Files.createDirectory(directory.toPath())
                    val destination = File(directory, source.name)
                    val budget = remaining
                    if (budget == null) {
                        Files.copy(source.toPath(), destination.toPath())
                    } else {
                        val size = source.inputStream().use { input ->
                            destination.outputStream().use { output ->
                                copyWithinBudget(input, output, budget, "The shared files exceed the requested byte limit.")
                            }
                        }
                        remaining = budget - size
                    }
                    uris.add(Uri.Builder().scheme("content").authority(authority(context))
                        .appendPath(batch.name).appendPath(directory.name).appendPath(source.name).build())
                    type = commonType(type, mimeType(source.name))
                }
                val mime = requireNotNull(type)
                val clip = ClipData(null, arrayOf(mime), ClipData.Item(uris[0]))
                val intent = if (uris.size == 1) {
                    Intent(Intent.ACTION_SEND).putExtra(Intent.EXTRA_STREAM, uris[0])
                } else {
                    for (index in 1 until uris.size) clip.addItem(ClipData.Item(uris[index]))
                    Intent(Intent.ACTION_SEND_MULTIPLE).putParcelableArrayListExtra(Intent.EXTRA_STREAM, uris)
                }
                Files.setLastModifiedTime(batch.toPath(), FileTime.fromMillis(System.currentTimeMillis()))
                return intent.setType(mime).apply {
                    clipData = clip
                    addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                }
            } catch (error: Exception) {
                removeBatch(batch)
                throw error
            }
        }

        @JvmStatic
        fun discard(context: Context, target: Intent) {
            batchFor(context, target)?.let(::removeBatch)
        }

        internal fun holdForDrag(context: Context, target: Intent) {
            batchFor(context, target)?.let { heldDragBatches.add(it) }
        }

        internal fun releaseDrag(context: Context, target: Intent, offered: Boolean) {
            val batch = batchFor(context, target) ?: return
            if (offered) {
                batch.setLastModified(System.currentTimeMillis())
            } else {
                removeBatch(batch)
            }
            heldDragBatches.remove(batch)
        }

        private fun batchFor(context: Context, target: Intent): File? {
            val clip = target.clipData ?: return null
            if (clip.itemCount == 0) return null
            val uri = clip.getItemAt(0).uri ?: return null
            return if (isShareUri(context, uri)) File(root(context), uri.pathSegments[0]) else null
        }

        private fun root(context: Context) = File(context.cacheDir, "xrack-shares")
        private fun authority(context: Context) = "${context.packageName}.xrack.share"
        private fun expired(batch: File) = batch !in heldDragBatches && System.currentTimeMillis() - batch.lastModified() >= keepMillis

        private fun removeBatch(batch: File) {
            if (!Files.isSymbolicLink(batch.toPath())) {
                batch.listFiles()?.forEach { item ->
                    if (!Files.isSymbolicLink(item.toPath())) item.listFiles()?.forEach { it.delete() }
                    item.delete()
                }
            }
            batch.delete()
        }

        private fun isShareUri(context: Context, uri: Uri): Boolean {
            if (uri.scheme != "content" || uri.authority != authority(context)) return false
            val parts = uri.pathSegments
            return parts.size == 3 && batchName.matches(parts[0]) && itemName.matches(parts[1]) &&
                '/' !in parts[2] && parts[2] != "." && parts[2] != ".."
        }

        private fun mimeType(name: String): String {
            val extension = name.substringAfterLast('.', "").lowercase(Locale.ROOT)
            return MimeTypeMap.getSingleton().getMimeTypeFromExtension(extension) ?: "application/octet-stream"
        }

        private fun commonType(current: String?, next: String): String {
            if (current == null || current == next) return next
            val group = current.substringBefore('/') + "/"
            return if (next.startsWith(group)) group + "*" else "*/*"
        }
    }

    private fun resolve(uri: Uri): File {
        val application = context
        if (application != null && isShareUri(application, uri)) {
            val (batchName, item, file) = uri.pathSegments
            val root = root(application)
            val batch = File(root, batchName)
            val path = File(File(batch, item), file)
            try {
                if (!expired(batch) && path.isFile &&
                    path.canonicalFile.toPath().startsWith(root.canonicalFile.toPath())
                ) return path
            } catch (_: IOException) {
                throw FileNotFoundException("The shared file cannot be resolved.")
            }
        }
        throw FileNotFoundException("The shared file is unavailable.")
    }

    override fun onCreate() = true

    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor {
        if (mode != "r") throw FileNotFoundException("The shared file is read-only.")
        return ParcelFileDescriptor.open(resolve(uri), ParcelFileDescriptor.MODE_READ_ONLY)
    }

    override fun getType(uri: Uri): String? =
        try { mimeType(resolve(uri).name) } catch (_: FileNotFoundException) { null }

    override fun query(
        uri: Uri, projection: Array<out String>?, selection: String?,
        args: Array<out String>?, sort: String?,
    ): Cursor = MatrixCursor(projection ?: columns, 1).apply {
        try {
            val file = resolve(uri)
            val row = newRow()
            for (column in columnNames) row.add(when (column) {
                OpenableColumns.DISPLAY_NAME -> file.name
                OpenableColumns.SIZE -> file.length()
                else -> null
            })
        } catch (_: FileNotFoundException) {
            // A cache eviction can invalidate a URI while the chooser is showing it.
        }
    }

    override fun insert(uri: Uri, values: ContentValues?): Uri? = throw UnsupportedOperationException()
    override fun update(uri: Uri, values: ContentValues?, selection: String?, args: Array<out String>?): Int =
        throw UnsupportedOperationException()
    override fun delete(uri: Uri, selection: String?, args: Array<out String>?): Int =
        throw UnsupportedOperationException()
}
