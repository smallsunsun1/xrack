package dev.xrack.sdk.consumer

import android.app.Activity
import android.graphics.Bitmap
import android.os.Bundle
import dev.xrack.platform.XRackImageClipboard
import dev.xrack.platform.XRackOpenedDocuments
import dev.xrack.platform.XRackSurfaceView
import dev.xrack.platform.XRackValue
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

class ImageClipboardActivity : Activity() {
    private val scope = MainScope()
    private lateinit var view: XRackSurfaceView
    private var pastedImage: XRackOpenedDocuments? = null

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        val module = File(cacheDir, "image-clipboard.mlir")
        assets.open(module.name).use { source -> module.outputStream().use { source.copyTo(it) } }
        view = XRackSurfaceView(this)
        view.open(module, "ImageClipboardConsumer")
        view.setValue("android-paste", XRackValue.Bool(true))
        view.on("copy-image") {
            submit { copyFixture() }
            null
        }
        view.on("paste-image") {
            submit { paste(64L * 1024 * 1024) }
            null
        }
        view.on("paste-small-budget") {
            submit { paste(1) }
            null
        }
        setContentView(view)
    }

    private suspend fun copyFixture(): String {
        val file = File(cacheDir, "clipboard-fixture")
        try {
            withContext(Dispatchers.IO) {
                val image = Bitmap.createBitmap(37, 23, Bitmap.Config.ARGB_8888)
                try {
                    image.eraseColor(0xff4abf87.toInt())
                    file.outputStream().use { check(image.compress(Bitmap.CompressFormat.PNG, 100, it)) }
                } finally {
                    image.recycle()
                }
            }
            XRackImageClipboard.copy(this, file)
            return "Image copied"
        } finally {
            file.delete()
        }
    }

    private suspend fun paste(maxBytes: Long): String {
        val batch = XRackImageClipboard.paste(this, maxBytes) ?: return "Clipboard has no image"
        val previous = pastedImage
        pastedImage = batch
        view.setValue("image-path", XRackValue.String(batch.files.single().absolutePath))
        view.invoke("load-preview")
        previous?.close()
        return "Image pasted"
    }

    private fun submit(operation: suspend () -> String) {
        view.setValue("busy", XRackValue.Bool(true))
        scope.launch {
            try {
                view.setValue("clipboard-status", XRackValue.String(operation()))
            } catch (error: CancellationException) {
                throw error
            } catch (error: Exception) {
                view.setValue("clipboard-status", XRackValue.String(error.message ?: "Clipboard operation failed"))
            } finally {
                if (!isDestroyed) view.setValue("busy", XRackValue.Bool(false))
            }
        }
    }

    override fun onDestroy() {
        scope.cancel()
        view.close()
        pastedImage?.close()
        super.onDestroy()
    }
}
