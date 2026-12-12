package dev.xrack.platform

import android.app.Activity
import android.content.Context
import android.graphics.BitmapFactory
import android.media.MediaMetadataRetriever
import android.net.Uri
import java.io.File
import java.nio.file.Files
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.withContext

/** Owns a private JPEG and its temporary directory. Close it after using the file. */
class XRackCapturedPhoto internal constructor(private val directory: File, val file: File) : AutoCloseable {
    override fun close() {
        directory.deleteRecursively()
    }
}

/** Owns an app-private movie. Close it after playing, sharing, or saving its file. */
class XRackCapturedVideo internal constructor(private val directory: File, val file: File) : AutoCloseable {
    override fun close() {
        directory.deleteRecursively()
    }
}

/** Captures photos and movies using the system camera Activity. */
object XRackCamera {
    /** Returns null when the user dismisses the camera. */
    suspend fun capturePhoto(activity: Activity, maxBytes: Long = 64L * 1024 * 1024): XRackCapturedPhoto? {
        require(maxBytes > 0) { "The capture byte limit must be positive." }
        check(XRackMediaPermissions.status(activity, XRackMediaPermissions.Permission.CAMERA) !=
            XRackMediaPermissions.Status.DENIED) { "Grant the declared camera permission before taking a photo." }
        return withCaptureDirectory(activity) { staging ->
            val output = XRackCameraProvider.output(activity, staging.name)
            try {
                XRackPicker.open(
                    activity,
                    { host, code ->
                        check(XRackCameraProvider.launch(host, code, output)) { "No system camera app is available." }
                    },
                    XRackCapturedPhoto::close,
                ) { _, _ ->
                    withContext(Dispatchers.IO) { acceptedPhoto(staging, maxBytes) }
                }
            } finally {
                activity.revokeUriPermission(output, XRackCameraProvider.GRANTS)
            }
        }
    }

    /** Returns null when the user dismisses the camera. The default limits are 60 seconds and 256 MiB. */
    suspend fun recordVideo(
        activity: Activity, maxSeconds: Int = 60, maxBytes: Long = 256L * 1024 * 1024,
    ): XRackCapturedVideo? {
        require(maxSeconds > 0 && maxBytes > 0) { "The recording limits must be positive." }
        check(XRackMediaPermissions.status(activity, XRackMediaPermissions.Permission.CAMERA) !=
            XRackMediaPermissions.Status.DENIED) { "Grant the declared camera permission before recording." }
        return withCaptureDirectory(activity) { staging ->
            recordVideoToDirectory(activity, staging.name, maxSeconds, maxBytes)?.let {
                XRackCapturedVideo(staging, it)
            }
        }
    }

    internal suspend fun recordVideoToDirectory(
        activity: Activity, directory: String, maxSeconds: Int, maxBytes: Long,
    ): File? {
        val output = XRackCameraProvider.output(activity, directory, video = true)
        return try {
            XRackPicker.open(
                activity,
                { host, code ->
                    check(XRackCameraProvider.launch(host, code, output, maxSeconds, maxBytes)) {
                        "No system video camera app is available."
                    }
                },
                { file: File -> file.delete() },
            ) { host, result ->
                withContext(Dispatchers.IO) {
                    acceptedVideo(host, File(host.cacheDir, directory), result?.data, maxBytes)
                }
            }
        } finally {
            activity.revokeUriPermission(output, XRackCameraProvider.GRANTS)
        }
    }

    private suspend fun <T : Any> withCaptureDirectory(
        activity: Activity, capture: suspend (File) -> T?,
    ): T? {
        var directory: File? = null
        var transferred = false
        try {
            val staging = withContext(Dispatchers.IO) {
                Files.createTempDirectory(activity.cacheDir.toPath(), "xrack-camera-").toFile()
                    .also { directory = it }
            }
            val result = capture(staging)
            transferred = result != null
            return result
        } finally {
            if (!transferred) {
                withContext(Dispatchers.IO + NonCancellable) { directory?.deleteRecursively() }
            }
        }
    }

    private fun acceptedVideo(
        context: Context, directory: File, returned: Uri?, maxBytes: Long,
    ): File {
        val staging = File(directory, "capture.mp4")
        val video = File(directory, "video.mp4")
        val input = if (staging.length() > 0L) staging.inputStream() else {
            val uri = requireNotNull(returned?.takeIf { it.scheme == "content" }) {
                "The camera did not return a video."
            }
            checkNotNull(context.contentResolver.openInputStream(uri)) { "Cannot open the captured video." }
        }
        input.use { source ->
            video.outputStream().use { output ->
                check(copyWithinBudget(source, output, maxBytes, "The recorded video exceeds the requested byte limit.") > 0) {
                    "The camera returned an empty video."
                }
            }
        }
        val retriever = MediaMetadataRetriever()
        try {
            retriever.setDataSource(video.absolutePath)
            check(retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_HAS_VIDEO) == "yes") {
                "The camera did not return a video track."
            }
        } finally {
            retriever.release()
        }
        staging.delete()
        return video
    }

    private fun acceptedPhoto(directory: File, maxBytes: Long): XRackCapturedPhoto {
        val source = File(directory, "capture.jpg")
        val photo = File(directory, "photo.jpg")
        // The camera only receives a grant to capture.jpg.
        source.inputStream().use { input ->
            photo.outputStream().use { output ->
                copyWithinBudget(input, output, maxBytes, "The captured photo exceeds the requested byte limit.")
            }
        }
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeFile(photo.path, bounds)
        check(bounds.outMimeType == "image/jpeg" && bounds.outWidth > 0 && bounds.outHeight > 0) {
            "The camera did not return a valid JPEG."
        }
        source.delete()
        return XRackCapturedPhoto(directory, photo)
    }
}
