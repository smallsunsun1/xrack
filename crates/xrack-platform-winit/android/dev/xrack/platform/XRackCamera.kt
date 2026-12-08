package dev.xrack.platform

import android.app.Activity
import android.graphics.BitmapFactory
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

/** Captures a photo using the system camera Activity. */
object XRackCamera {
    /** Returns null when the user dismisses the camera. */
    suspend fun capturePhoto(activity: Activity, maxBytes: Long = 64L * 1024 * 1024): XRackCapturedPhoto? {
        require(maxBytes > 0) { "The capture byte limit must be positive." }
        check(XRackMediaPermissions.status(activity, XRackMediaPermissions.Permission.CAMERA) !=
            XRackMediaPermissions.Status.DENIED) { "Grant the declared camera permission before taking a photo." }

        var directory: File? = null
        var transferred = false
        try {
            val staging = withContext(Dispatchers.IO) {
                Files.createTempDirectory(activity.cacheDir.toPath(), "xrack-camera-").toFile()
                    .also { directory = it }
            }
            val output = XRackCameraProvider.output(activity, staging.name)
            val result = try {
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
            transferred = result != null
            return result
        } finally {
            if (!transferred) {
                withContext(Dispatchers.IO + NonCancellable) { directory?.deleteRecursively() }
            }
        }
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
