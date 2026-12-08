package dev.xrack.sdk.consumer

import android.app.Activity
import android.graphics.Bitmap
import android.graphics.Color
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.MediaStore
import dev.xrack.platform.XRackPhotoLibrary
import dev.xrack.platform.XRackSurfaceView
import dev.xrack.platform.XRackValue
import java.io.ByteArrayOutputStream
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

class PhotoLibraryActivity : Activity() {
    private val scope = MainScope()
    private lateinit var view: XRackSurfaceView
    private var saved: Uri? = null
    private var expected: ByteArray? = null

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        val module = File(cacheDir, "photo-library.mlir")
        assets.open(module.name).use { source -> module.outputStream().use { source.copyTo(it) } }
        view = XRackSurfaceView(this)
        view.open(module, "PhotoLibraryConsumer")
        view.on("save-image") {
            submit { saveFixture() }
            null
        }
        view.on("check-image") {
            submit { verifyFixture() }
            null
        }
        setContentView(view)
    }

    private suspend fun saveFixture(): String {
        val directory = cacheDir
        val bitmap = Bitmap.createBitmap(37, 23, Bitmap.Config.ARGB_8888)
        val bytes = try {
            bitmap.eraseColor(Color.rgb(22, 157, 170))
            ByteArrayOutputStream().use {
                check(bitmap.compress(Bitmap.CompressFormat.PNG, 100, it)) { "Could not draw the fixture." }
                it.toByteArray()
            }
        } finally {
            bitmap.recycle()
        }
        val source = File.createTempFile("xrack-export-", ".png", directory)
        try {
            source.writeBytes(bytes)
            saved = XRackPhotoLibrary.saveImage(this, source, source.name)
            expected = bytes
        } finally {
            source.delete()
        }
        return "Image saved to Photos"
    }

    private fun verifyFixture(): String {
        val uri = checkNotNull(saved)
        if (Build.VERSION.SDK_INT >= 29) {
            val pending = MediaStore.Images.Media.IS_PENDING
            contentResolver.query(uri, arrayOf(pending), null, null, null)?.use {
                check(it.moveToFirst() && it.getInt(0) == 0) { "The photo is still pending." }
            } ?: error("The gallery row could not be read.")
        }
        val copy = contentResolver.openInputStream(uri)?.use { it.readBytes() }
        check(copy != null && copy.contentEquals(expected)) { "The gallery image differs from the exported image." }
        return "Gallery copy verified"
    }

    private fun submit(operation: suspend () -> String) {
        view.setValue("busy", XRackValue.Bool(true))
        scope.launch {
            try {
                val status = withContext(Dispatchers.IO) { operation() }
                view.setValue("saved", XRackValue.Bool(saved != null))
                view.setValue("status", XRackValue.String(status))
            } catch (error: CancellationException) {
                throw error
            } catch (error: Exception) {
                view.setValue("status", XRackValue.String(error.message ?: "Photo export failed"))
            } finally {
                if (!isDestroyed) view.setValue("busy", XRackValue.Bool(false))
            }
        }
    }

    override fun onDestroy() {
        scope.cancel()
        view.close()
        super.onDestroy()
    }
}
