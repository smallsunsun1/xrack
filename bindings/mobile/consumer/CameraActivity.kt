package dev.xrack.sdk.consumer

import android.app.Activity
import android.os.Bundle
import dev.xrack.platform.XRackCamera
import dev.xrack.platform.XRackCapturedPhoto
import dev.xrack.platform.XRackMediaPermissions
import dev.xrack.platform.XRackSurfaceView
import dev.xrack.platform.XRackValue
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch

class CameraActivity : Activity() {
    private val scope = MainScope()
    private lateinit var view: XRackSurfaceView
    private var photo: XRackCapturedPhoto? = null
    private var captureAfterPermission: Long? = null
    private val microphone = XRackMediaPermissions.Permission.MICROPHONE

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val module = File(cacheDir, "camera.mlir")
        assets.open(module.name).use { source -> module.outputStream().use { source.copyTo(it) } }
        view = XRackSurfaceView(this)
        view.open(module, "CameraConsumer")
        view.on("capture") {
            takePhoto(64L * 1024 * 1024)
            null
        }
        view.on("capture-with-limit") {
            takePhoto(1L)
            null
        }
        view.on("release") {
            val file = photo?.file
            photo?.close()
            photo = null
            view.setValue("has-photo", XRackValue.Bool(false))
            status(if (file?.exists() == false) "Photo released" else "Photo cleanup failed")
            null
        }
        view.on("request-microphone") {
            if (XRackMediaPermissions.status(this@CameraActivity, microphone) == XRackMediaPermissions.Status.GRANTED) {
                reportMicrophone()
            } else {
                requestPermissions(arrayOf(microphone.manifestPermission), MICROPHONE)
            }
            null
        }
        setContentView(view)
    }

    private fun takePhoto(maxBytes: Long) {
        val camera = XRackMediaPermissions.Permission.CAMERA
        if (XRackMediaPermissions.status(this, camera) != XRackMediaPermissions.Status.GRANTED) {
            captureAfterPermission = maxBytes
            requestPermissions(arrayOf(camera.manifestPermission), CAMERA)
            return
        }
        view.setValue("busy", XRackValue.Bool(true))
        scope.launch {
            try {
                val captured = XRackCamera.capturePhoto(this@CameraActivity, maxBytes)
                if (captured == null) {
                    status("Capture canceled")
                } else {
                    photo?.close()
                    photo = captured
                    view.setValue("has-photo", XRackValue.Bool(true))
                    status("Photo captured")
                }
            } catch (error: CancellationException) {
                throw error
            } catch (error: Exception) {
                status(error.message ?: "Capture failed")
            } finally {
                if (!isDestroyed) view.setValue("busy", XRackValue.Bool(false))
            }
        }
    }

    @Suppress("DEPRECATION")
    override fun onRequestPermissionsResult(
        requestCode: Int, permissions: Array<out String>, grantResults: IntArray,
    ) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (requestCode == MICROPHONE) reportMicrophone()
        if (requestCode == CAMERA) {
            val budget = captureAfterPermission
            captureAfterPermission = null
            if (budget != null && grantResults.firstOrNull() == android.content.pm.PackageManager.PERMISSION_GRANTED) {
                takePhoto(budget)
            } else {
                status("Camera access is unavailable.")
            }
        }
    }

    private fun reportMicrophone() {
        val granted = XRackMediaPermissions.status(this, microphone) == XRackMediaPermissions.Status.GRANTED
        view.setValue("microphone-status", XRackValue.String(
            if (granted) "Microphone access granted" else "Microphone access denied",
        ))
    }

    private fun status(message: String) { view.setValue("status", XRackValue.String(message)) }

    override fun onDestroy() {
        scope.cancel()
        photo?.close()
        view.close()
        super.onDestroy()
    }

    private companion object {
        const val MICROPHONE = 619
        const val CAMERA = 620
    }
}
