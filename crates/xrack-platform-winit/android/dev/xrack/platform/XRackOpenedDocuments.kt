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

/** Private copies of files opened or shared with an Android host. */
class XRackOpenedDocuments private constructor(
    private val directory: File,
    val files: List<File>,
) : AutoCloseable {
    companion object {
        /** Copy the read grants delivered with a file VIEW or SEND intent. Call while the grant is still in scope. */
        suspend fun copyFromIntent(context: Context, intent: Intent, maxTotalBytes: Long): XRackOpenedDocuments {
            var directory: File? = null
            try {
                return withContext(Dispatchers.IO) {
                    val staging = Files.createTempDirectory(context.cacheDir.toPath(), "xrack-open-").toFile()
                    directory = staging
                    XRackOpenedDocuments(staging, copyInto(context, intent, staging, maxTotalBytes))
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
        ): List<File> {
            require(maxTotalBytes > 0) { "The document byte limit must be positive." }
            val uris = readUris(intent)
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
                        val buffer = ByteArray(DEFAULT_BUFFER_SIZE)
                        while (true) {
                            val length = source.read(buffer, 0, remaining.coerceAtMost(buffer.size.toLong() - 1).toInt() + 1)
                            if (length < 0) break
                            if (length > remaining) throw IOException("The received documents exceed the requested byte limit.")
                            output.write(buffer, 0, length)
                            remaining -= length
                        }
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
