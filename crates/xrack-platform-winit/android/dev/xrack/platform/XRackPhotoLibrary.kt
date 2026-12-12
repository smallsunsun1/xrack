package dev.xrack.platform

import android.Manifest
import android.content.ContentValues
import android.content.Context
import android.content.pm.PackageManager
import android.graphics.BitmapFactory
import android.media.MediaMetadataRetriever
import android.media.MediaScannerConnection
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.MediaStore
import android.webkit.MimeTypeMap
import java.io.File
import java.io.OutputStream
import java.nio.file.Files
import java.util.UUID
import kotlin.coroutines.resume
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout

/** Adds local images and videos to the Android gallery using MediaStore. */
object XRackPhotoLibrary {
    private enum class Media(val directory: String) {
        Image(Environment.DIRECTORY_PICTURES),
        Video(Environment.DIRECTORY_MOVIES),
    }

    /** Returns the content URI for the copy. Keep the source file alive until the call completes. */
    suspend fun saveImage(context: Context, file: File, displayName: String = file.name): Uri =
        save(context, file, displayName, Media.Image)

    /** Returns the content URI for a published video in the system's Movies collection. */
    suspend fun saveVideo(context: Context, file: File, displayName: String = file.name): Uri =
        save(context, file, displayName, Media.Video)

    private suspend fun save(context: Context, file: File, displayName: String, media: Media): Uri =
        withContext(Dispatchers.IO) {
            require(displayName.isNotBlank() && !displayName.startsWith(".") &&
                displayName.none { it == '/' || it == '\\' || it.isISOControl() }) {
                "Provide a visible file name without path separators."
            }
            require(file.isFile) { "The media file is missing." }
            val type = when (media) {
                Media.Image -> imageType(file)
                Media.Video -> videoType(file)
            }
            val extension = requireNotNull(MimeTypeMap.getSingleton().getExtensionFromMimeType(type)) {
                "The media type does not have a gallery file extension."
            }
            val name = "${displayName.substringBeforeLast('.')}.$extension"
            val application = context.applicationContext
            if (Build.VERSION.SDK_INT >= 29) savePending(application, file, name, type, media)
            else saveLegacy(application, file, name, type, media.directory)
        }

    private fun imageType(file: File): String {
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeFile(file.path, bounds)
        val type = bounds.outMimeType
        require(type != null && bounds.outWidth > 0 && bounds.outHeight > 0) {
            "Provide a supported image file."
        }
        return type
    }

    private fun videoType(file: File): String {
        val retriever = MediaMetadataRetriever()
        try {
            retriever.setDataSource(file.absolutePath)
            val type = retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_MIMETYPE)
            val hasVideo = retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_HAS_VIDEO)
            require(type != null && type.startsWith("video/") && hasVideo == "yes") {
                "Provide a supported video file."
            }
            return type
        } finally {
            retriever.release()
        }
    }

    private suspend fun copyFile(file: File, output: OutputStream) {
        val buffer = ByteArray(64 * 1024)
        var copied = false
        file.inputStream().use { input ->
            while (true) {
                currentCoroutineContext().ensureActive()
                val count = input.read(buffer)
                if (count < 0) break
                output.write(buffer, 0, count)
                copied = true
            }
        }
        check(copied) { "The media file is empty." }
    }

    @android.annotation.TargetApi(29)
    private suspend fun savePending(
        context: Context, file: File, name: String, type: String, media: Media,
    ): Uri {
        val resolver = context.contentResolver
        val collection = when (media) {
            Media.Image -> MediaStore.Images.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
            Media.Video -> MediaStore.Video.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
        }
        val values = ContentValues().apply {
            put(MediaStore.MediaColumns.DISPLAY_NAME, name)
            put(MediaStore.MediaColumns.MIME_TYPE, type)
            put(MediaStore.MediaColumns.RELATIVE_PATH, media.directory)
            put(MediaStore.MediaColumns.IS_PENDING, 1)
        }
        val entry = checkNotNull(resolver.insert(collection, values)) { "The gallery could not create the media file." }
        try {
            val output = checkNotNull(resolver.openOutputStream(entry, "w")) { "The gallery file could not be opened." }
            output.use { copyFile(file, it) }
            currentCoroutineContext().ensureActive()
            val published = ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }
            check(resolver.update(entry, published, null, null) == 1) { "The gallery could not publish the media file." }
            return entry
        } catch (failure: Exception) {
            runCatching { resolver.delete(entry, null, null) }
                .exceptionOrNull()?.let(failure::addSuppressed)
            throw failure
        }
    }

    @Suppress("DEPRECATION")
    private suspend fun saveLegacy(
        context: Context, file: File, name: String, type: String, directory: String,
    ): Uri {
        check(context.checkSelfPermission(Manifest.permission.WRITE_EXTERNAL_STORAGE) == PackageManager.PERMISSION_GRANTED) {
            "Grant storage write permission on Android 9 or earlier before saving gallery media."
        }
        val destination = Environment.getExternalStoragePublicDirectory(directory).toPath()
        Files.createDirectories(destination)
        val staging = Files.createTempFile(destination, ".xrack-", ".pending")
        val target = destination.resolve("${name.substringBeforeLast('.')}-${UUID.randomUUID()}.${name.substringAfterLast('.')}")
        try {
            Files.newOutputStream(staging).use { copyFile(file, it) }
            currentCoroutineContext().ensureActive()
            Files.move(staging, target)
            return try {
                withContext(NonCancellable) {
                    withTimeout(30_000) {
                        suspendCancellableCoroutine<Uri?> { reply ->
                            MediaScannerConnection.scanFile(
                                context, arrayOf(target.toString()), arrayOf(type),
                            ) { _, uri -> reply.resume(uri) }
                        }
                    }
                } ?: error("The gallery could not index the media file.")
            } catch (failure: Exception) {
                runCatching { Files.deleteIfExists(target) }
                    .exceptionOrNull()?.let(failure::addSuppressed)
                throw failure
            }
        } finally {
            staging.toFile().delete()
        }
    }
}
