package dev.xrack.platform

import android.app.Activity
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ContentResolver
import android.content.Intent
import android.graphics.BitmapFactory
import android.net.Uri
import android.webkit.MimeTypeMap
import java.io.File
import java.nio.file.Files
import java.util.Locale
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.withContext

/** Copies and pastes image files in response to a user action in a focused Activity. */
object XRackImageClipboard {
    private const val DEFAULT_LIMIT = 64L * 1024 * 1024

    /** Publish a private copy of an image so other apps can paste it after the source closes. */
    suspend fun copy(activity: Activity, file: File, maxBytes: Long = DEFAULT_LIMIT) {
        require(maxBytes > 0) { "The image byte limit must be positive." }
        withContext(Dispatchers.Main.immediate) { clipboard(activity) }
        val context = activity.applicationContext
        var prepared: Intent? = null
        var published = false
        try {
            val clip = withContext(Dispatchers.IO) {
                val share = XRackShareProvider.prepare(context, arrayOf(file.path), maxBytes)
                prepared = share
                val uri = checkNotNull(share.clipData?.getItemAt(0)?.uri) { "The image has no share URI." }
                val options = BitmapFactory.Options().apply { inJustDecodeBounds = true }
                context.contentResolver.openFileDescriptor(uri, "r")?.use {
                    BitmapFactory.decodeFileDescriptor(it.fileDescriptor, null, options)
                }
                ClipData("XRack image", arrayOf(imageType(options)), ClipData.Item(uri))
            }
            withContext(Dispatchers.Main.immediate) {
                clipboard(activity).setPrimaryClip(clip)
                published = true
            }
        } finally {
            if (!published) prepared?.let { share ->
                withContext(Dispatchers.IO + NonCancellable) { XRackShareProvider.discard(context, share) }
            }
        }
    }

    /** Copy the first available clipboard image into app-private storage. Close the batch when done. */
    suspend fun paste(activity: Activity, maxBytes: Long = DEFAULT_LIMIT): XRackOpenedDocuments? {
        require(maxBytes > 0) { "The image byte limit must be positive." }
        val clip = withContext(Dispatchers.Main.immediate) { clipboard(activity).primaryClip } ?: return null
        val context = activity.applicationContext
        val uri = withContext(Dispatchers.IO) { firstImage(context.contentResolver, clip) } ?: return null
        return XRackOpenedDocuments.copyFromUris(context, listOf(uri), maxBytes, ::prepareImage)
    }

    private fun clipboard(activity: Activity): ClipboardManager {
        check(activity.hasWindowFocus() && !activity.isFinishing && !activity.isDestroyed) {
            "The image clipboard requires a focused Activity."
        }
        return checkNotNull(activity.getSystemService(ClipboardManager::class.java)) { "The clipboard is unavailable." }
    }

    private fun firstImage(resolver: ContentResolver, clip: ClipData): Uri? {
        for (index in 0 until clip.itemCount) {
            val uri = clip.getItemAt(index).uri ?: continue
            if (uri.scheme != "content") continue
            val isImage = when (val type = resolver.getType(uri)) {
                null, "application/octet-stream" -> clip.description.hasMimeType("image/*")
                else -> type.startsWith("image/")
            }
            if (isImage) return uri
        }
        return null
    }

    private fun prepareImage(file: File): File {
        val options = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeFile(file.absolutePath, options)
        val mime = imageType(options)
        val types = MimeTypeMap.getSingleton()
        if (types.getMimeTypeFromExtension(file.extension.lowercase(Locale.ROOT)) == mime) return file

        val extension = types.getExtensionFromMimeType(mime) ?: return file
        val named = file.resolveSibling("${file.nameWithoutExtension}.$extension")
        Files.move(file.toPath(), named.toPath())
        return named
    }

    private fun imageType(options: BitmapFactory.Options): String {
        val mime = options.outMimeType
        check(mime != null && mime.startsWith("image/") && options.outWidth > 0 && options.outHeight > 0) {
            "The clipboard item is not a supported image."
        }
        return mime
    }
}
