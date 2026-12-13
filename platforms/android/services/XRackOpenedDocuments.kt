package dev.xrack.platform

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Parcelable
import android.provider.OpenableColumns
import java.io.File
import java.io.IOException
import java.nio.file.Files
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.withContext

/** Private copies of files and optional plain text received by an Android host. */
class XRackOpenedDocuments private constructor(
    private val directory: File,
    val files: List<File>,
    val sharedText: String?,
) : AutoCloseable {
    internal data class Content(val files: List<File>, val text: String? = null)

    companion object {
        /** Copy content and grants from a VIEW or SEND intent while the grants are in scope. */
        suspend fun copyFromIntent(context: Context, intent: Intent, maxTotalBytes: Long): XRackOpenedDocuments =
            copy(context) { staging -> copySharedInto(context, intent, staging, maxTotalBytes) }

        internal suspend fun copyFromUris(
            context: Context, uris: List<Uri>, maxTotalBytes: Long, prepareFile: (File) -> File = { it },
        ): XRackOpenedDocuments = copy(context) { staging ->
            require(maxTotalBytes > 0) { "The document byte limit must be positive." }
            Content(copyInto(context, uris, staging, maxTotalBytes).map(prepareFile))
        }

        internal suspend fun copyFromFolders(context: Context, folders: List<String>): XRackOpenedDocuments =
            copy(context) { staging ->
                Content(XRackDocumentDirectory.copyAuthorizedFolders(context, folders.toTypedArray(), staging).map(::File))
            }

        private suspend fun copy(context: Context, prepare: (File) -> Content): XRackOpenedDocuments {
            var directory: File? = null
            try {
                return withContext(Dispatchers.IO) {
                    val staging = Files.createTempDirectory(context.cacheDir.toPath(), "xrack-open-").toFile()
                    directory = staging
                    val content = prepare(staging)
                    XRackOpenedDocuments(staging, content.files, content.text)
                }
            } catch (failure: Exception) {
                withContext(Dispatchers.IO + NonCancellable) { directory?.deleteRecursively() }
                throw failure
            }
        }

        internal fun accepts(intent: Intent): Boolean =
            (intent.action == Intent.ACTION_VIEW && intent.data?.scheme == "content") ||
                intent.action == Intent.ACTION_SEND || intent.action == Intent.ACTION_SEND_MULTIPLE

        internal fun copyInto(
            context: Context, intent: Intent, directory: File, maxTotalBytes: Long,
        ): List<File> = copyInto(context, readUris(intent), directory, maxTotalBytes)

        internal fun copySharedInto(
            context: Context, intent: Intent, directory: File, maxTotalBytes: Long,
        ): Content {
            require(maxTotalBytes > 0) { "The document byte limit must be positive." }
            val text = readShareText(intent)
            val uris = readUris(intent)
            require(text != null || uris.isNotEmpty()) { "The incoming share contains no text or documents." }
            val textBytes = text?.toByteArray(Charsets.UTF_8)?.size ?: 0
            check(textBytes <= maxTotalBytes) { "The incoming share exceeds the requested byte limit." }
            val remaining = maxTotalBytes - textBytes
            val files = if (uris.isEmpty()) emptyList() else copyInto(context, uris, directory, remaining)
            return Content(files, text)
        }

        @Suppress("DEPRECATION")
        private fun readShareText(intent: Intent): String? {
            if (intent.action != Intent.ACTION_SEND && intent.action != Intent.ACTION_SEND_MULTIPLE) return null
            val parts = LinkedHashSet<String>()
            fun add(value: CharSequence?) {
                value?.toString()?.takeIf(String::isNotEmpty)?.let(parts::add)
            }
            when (val extra = intent.extras?.get(Intent.EXTRA_TEXT)) {
                is CharSequence -> add(extra)
                is List<*> -> extra.filterIsInstance<CharSequence>().forEach(::add)
            }
            intent.clipData?.let { clip ->
                for (index in 0 until clip.itemCount) add(clip.getItemAt(index).text)
            }
            return parts.takeIf { it.isNotEmpty() }?.joinToString("\n")
        }

        private fun copyInto(
            context: Context, uris: List<Uri>, directory: File, maxTotalBytes: Long,
        ): List<File> {
            require(maxTotalBytes >= 0) { "The document byte limit must be nonnegative." }
            require(uris.size in 1..32 && uris.all { it.scheme == "content" }) {
                "Open between one and 32 content URIs per request."
            }
            val resolver = context.contentResolver
            var remaining = maxTotalBytes
            return uris.mapIndexed { index, uri ->
                val name = resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
                    ?.use { if (it.moveToFirst()) it.getString(0) else null }
                val safeName = name?.replace('/', '_')?.replace('\\', '_')?.replace('\u0000', '_')
                    ?.takeUnless { it.isBlank() || it == "." || it == ".." } ?: "document"
                val parent = File(directory, index.toString())
                if (!parent.mkdir()) throw IOException("Could not create the document cache folder.")
                val destination = File(parent, safeName)
                val input = resolver.openInputStream(uri)
                    ?: throw IOException("Could not open the received document.")
                input.use { source ->
                    destination.outputStream().use { output ->
                        remaining -= copyWithinBudget(source, output, remaining, "The received documents exceed the requested byte limit.")
                    }
                }
                destination
            }
        }

        @Suppress("DEPRECATION")
        private fun readUris(intent: Intent): List<Uri> {
            if (intent.action == Intent.ACTION_VIEW) return listOfNotNull(intent.data)
            if (intent.action != Intent.ACTION_SEND && intent.action != Intent.ACTION_SEND_MULTIPLE) return emptyList()
            val result = LinkedHashSet<Uri>()
            intent.clipData?.let { clip ->
                for (index in 0 until clip.itemCount) clip.getItemAt(index).uri?.let(result::add)
            }
            when (intent.action) {
                Intent.ACTION_SEND -> (intent.getParcelableExtra<Parcelable>(Intent.EXTRA_STREAM) as? Uri)?.let(result::add)
                Intent.ACTION_SEND_MULTIPLE -> intent.getParcelableArrayListExtra<Parcelable>(Intent.EXTRA_STREAM)
                    ?.filterIsInstance<Uri>()?.let(result::addAll)
            }
            return result.toList()
        }
    }

    override fun close() {
        directory.deleteRecursively()
    }
}
