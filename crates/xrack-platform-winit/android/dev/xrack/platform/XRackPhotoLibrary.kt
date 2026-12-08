package dev.xrack.platform

import android.Manifest
import android.content.ContentValues
import android.content.Context
import android.content.pm.PackageManager
import android.graphics.BitmapFactory
import android.media.MediaScannerConnection
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.MediaStore
import android.webkit.MimeTypeMap
import java.io.File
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

/** Adds a local image to the Android gallery without reading other photos. */
object XRackPhotoLibrary {
    /** Returns the content URI for the copy. Keep the source file alive until the call completes. */
    suspend fun saveImage(context: Context, file: File, displayName: String = file.name): Uri =
        withContext(Dispatchers.IO) {
            require(displayName.isNotBlank() && !displayName.startsWith(".") &&
                displayName.none { it == '/' || it == '\\' || it.isISOControl() }) {
                "Provide a visible file name without path separators."
            }
            require(file.isFile) { "The image file is missing." }
            val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeFile(file.path, bounds)
            val type = bounds.outMimeType
            require(type != null && bounds.outWidth > 0 && bounds.outHeight > 0) {
                "Provide a supported image file."
            }
            val extension = requireNotNull(MimeTypeMap.getSingleton().getExtensionFromMimeType(type)) {
                "The image type does not have a gallery file extension."
            }
            val name = "${displayName.substringBeforeLast('.')}.$extension"
            val application = context.applicationContext
            if (Build.VERSION.SDK_INT >= 29) savePending(application, file, name, type)
            else saveLegacy(application, file, name, type)
        }

    @android.annotation.TargetApi(29)
    private suspend fun savePending(context: Context, file: File, name: String, type: String): Uri {
        val resolver = context.contentResolver
        val collection = MediaStore.Images.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
        val values = ContentValues().apply {
            put(MediaStore.Images.Media.DISPLAY_NAME, name)
            put(MediaStore.Images.Media.MIME_TYPE, type)
            put(MediaStore.Images.Media.RELATIVE_PATH, Environment.DIRECTORY_PICTURES)
            put(MediaStore.Images.Media.IS_PENDING, 1)
        }
        val entry = checkNotNull(resolver.insert(collection, values)) { "The gallery could not create the photo." }
        try {
            val output = checkNotNull(resolver.openOutputStream(entry, "w")) { "The gallery file could not be opened." }
            output.use { stream ->
                check(file.inputStream().use { it.copyTo(stream) } > 0) { "The image file is empty." }
            }
            currentCoroutineContext().ensureActive()
            val published = ContentValues().apply { put(MediaStore.Images.Media.IS_PENDING, 0) }
            check(resolver.update(entry, published, null, null) == 1) { "The gallery could not publish the photo." }
            return entry
        } catch (failure: Exception) {
            runCatching { resolver.delete(entry, null, null) }
                .exceptionOrNull()?.let(failure::addSuppressed)
            throw failure
        }
    }

    @Suppress("DEPRECATION")
    private suspend fun saveLegacy(context: Context, file: File, name: String, type: String): Uri {
        check(context.checkSelfPermission(Manifest.permission.WRITE_EXTERNAL_STORAGE) == PackageManager.PERMISSION_GRANTED) {
            "Grant storage write permission on Android 9 or earlier before saving a photo."
        }
        val pictures = Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_PICTURES).toPath()
        Files.createDirectories(pictures)
        val staging = Files.createTempFile(pictures, ".xrack-", ".pending")
        val target = pictures.resolve("${name.substringBeforeLast('.')}-${UUID.randomUUID()}.${name.substringAfterLast('.')}")
        try {
            Files.newOutputStream(staging).use { stream ->
                check(file.inputStream().use { it.copyTo(stream) } > 0) { "The image file is empty." }
            }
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
                } ?: error("The gallery could not index the photo.")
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
