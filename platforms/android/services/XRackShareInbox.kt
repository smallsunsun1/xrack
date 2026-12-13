package dev.xrack.platform

import android.content.Context
import android.content.Intent
import java.io.File
import java.io.IOException
import java.nio.file.Files
import java.nio.file.LinkOption.NOFOLLOW_LINKS
import java.nio.file.NoSuchFileException
import java.nio.file.Path
import java.nio.file.StandardCopyOption.ATOMIC_MOVE
import java.nio.file.attribute.BasicFileAttributes
import java.util.Locale
import java.util.UUID
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext

/** A completed share. Its files remain readable until the delivery is acknowledged. */
data class XRackReceivedShare(val id: String, val text: String?, val files: List<File>)

/** Durable, private storage for content received from Android share and open intents. */
class XRackShareInbox(context: Context) {
    private val app = context.applicationContext
    private val root = app.filesDir.toPath().resolve("xrack-share-inbox-v1")

    companion object {
        fun accepts(intent: Intent): Boolean = XRackOpenedDocuments.accepts(intent)
    }

    /** Copy the batch while the sender's URI grants are still valid. */
    suspend fun accept(intent: Intent, maxTotalBytes: Long = 64L * 1024 * 1024): String =
        withContext(Dispatchers.IO) {
            val request = coroutineContext
            acceptOnWorker(intent, maxTotalBytes) { request.ensureActive() }
        }

    internal fun acceptOnWorker(intent: Intent, maxTotalBytes: Long, beforeCommit: () -> Unit = {}): String {
        require(accepts(intent)) { "Expected a share or document-open intent." }
        val id = UUID.randomUUID().toString().uppercase(Locale.ROOT)
        Files.createDirectories(root)
        val staging = Files.createTempDirectory(root, ".incoming-")
        try {
            val files = Files.createDirectory(staging.resolve("files"))
            val copied = XRackOpenedDocuments.copySharedInto(app, intent, files.toFile(), maxTotalBytes)
            copied.text?.let { Files.write(staging.resolve("text.txt"), it.toByteArray(Charsets.UTF_8)) }
            beforeCommit()
            Files.move(staging, root.resolve(id), ATOMIC_MOVE)
            return id
        } catch (failure: Exception) {
            try {
                deleteTree(staging)
            } catch (cleanup: IOException) {
                failure.addSuppressed(cleanup)
            }
            throw failure
        }
    }

    /** List complete deliveries, oldest first. Reading does not consume them. */
    suspend fun pending(): List<XRackReceivedShare> = withContext(Dispatchers.IO) {
        val entries = try {
            children(root)
        } catch (_: NoSuchFileException) {
            return@withContext emptyList()
        }
        entries.mapNotNull { entry ->
            val id = entry.fileName.toString()
            if (!validId(id)) return@mapNotNull null
            try {
                val metadata = Files.readAttributes(entry, BasicFileAttributes::class.java, NOFOLLOW_LINKS)
                if (!metadata.isDirectory) throw IOException("Invalid share directory.")
                val time = metadata.creationTime()
                readShare(id, entry) to time
            } catch (error: NoSuchFileException) {
                // An acknowledgment can move the whole batch while it is being read.
                if (Files.notExists(entry, NOFOLLOW_LINKS)) null else throw error
            }
        }.sortedWith(compareBy({ it.second }, { it.first.id })).map { it.first }
    }

    /** Release a batch after the app has saved or discarded its contents. */
    suspend fun acknowledge(id: String): Unit = withContext(Dispatchers.IO) {
        require(validId(id)) { "Invalid share identifier." }
        val directory = root.resolve(id)
        if (Files.notExists(directory, NOFOLLOW_LINKS)) return@withContext
        val staging = Files.createTempDirectory(root, ".acknowledged-")
        try {
            Files.move(directory, staging.resolve("share"), ATOMIC_MOVE)
        } catch (_: NoSuchFileException) {
            // A concurrent acknowledgment can remove the same delivery first.
        } finally {
            deleteTree(staging)
        }
    }

    private fun readShare(id: String, directory: Path): XRackReceivedShare {
        val textFile = directory.resolve("text.txt")
        val text = try {
            val kind = Files.readAttributes(textFile, BasicFileAttributes::class.java, NOFOLLOW_LINKS)
            if (!kind.isRegularFile) throw IOException("Invalid share text file.")
            Files.readAllBytes(textFile).decodeToString(throwOnInvalidSequence = true)
        } catch (_: NoSuchFileException) {
            null
        }
        val files = directory.resolve("files")
        val slots = if (Files.notExists(files, NOFOLLOW_LINKS)) emptyList() else children(files)
        if (slots.size > 32) throw IOException("The share has too many attachments.")
        val attachments = (0 until slots.size).map { index ->
            val file = children(files.resolve(index.toString())).singleOrNull()
                ?: throw IOException("Invalid share attachment.")
            if (!Files.isRegularFile(file, NOFOLLOW_LINKS)) throw IOException("Invalid share attachment.")
            file.toFile()
        }
        if (text == null && attachments.isEmpty()) throw IOException("The share has no content.")
        return XRackReceivedShare(id, text, attachments)
    }

    private fun children(path: Path): List<Path> {
        val metadata = Files.readAttributes(path, BasicFileAttributes::class.java, NOFOLLOW_LINKS)
        if (!metadata.isDirectory) throw IOException("Invalid share directory.")
        return Files.newDirectoryStream(path).use { it.toList() }
    }

    private fun deleteTree(directory: Path) {
        if (Files.notExists(directory, NOFOLLOW_LINKS)) return
        Files.walk(directory).use { entries ->
            entries.sorted(Comparator.reverseOrder()).forEach { Files.deleteIfExists(it) }
        }
    }

    private fun validId(id: String): Boolean =
        id.length == 36 && id.withIndex().all { (index, character) ->
            if (index == 8 || index == 13 || index == 18 || index == 23) character == '-'
            else character in '0'..'9' || character in 'A'..'F'
        }
}
