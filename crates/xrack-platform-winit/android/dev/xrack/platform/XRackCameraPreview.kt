package dev.xrack.platform

import android.Manifest
import android.annotation.SuppressLint
import android.content.Context
import android.content.pm.PackageManager
import android.graphics.Matrix
import android.graphics.SurfaceTexture
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.os.Handler
import android.os.Looper
import android.util.Size
import android.view.Surface
import android.view.TextureView
import kotlin.math.max

/** A viewfinder, without recording. Request CAMERA from a user action before mounting. */
class XRackCameraPreview private constructor(
    context: Context,
    private val front: Boolean,
    private val onError: (Exception) -> Unit,
) : TextureView(context), TextureView.SurfaceTextureListener {
    private val main = Handler(Looper.getMainLooper())
    private var active = false
    private var generation = 0L
    private var camera: CameraDevice? = null
    private var session: CameraCaptureSession? = null
    private var surface: Surface? = null
    private var sensorAngle = 0
    private var size: Size? = null

    companion object {
        fun content(context: Context, front: Boolean = false, onError: (Exception) -> Unit): XRackNativeContent {
            val view = XRackCameraPreview(context, front, onError)
            view.surfaceTextureListener = view
            return XRackNativeContent(view, { visible ->
                view.active = visible
                if (visible) view.start() else view.stop()
            }, {
                view.stop()
                view.surfaceTextureListener = null
            })
        }
    }

    override fun onSurfaceTextureAvailable(texture: SurfaceTexture, width: Int, height: Int) = start()
    override fun onSurfaceTextureSizeChanged(texture: SurfaceTexture, width: Int, height: Int) = fit()
    override fun onSurfaceTextureUpdated(texture: SurfaceTexture) = Unit
    override fun onSurfaceTextureDestroyed(texture: SurfaceTexture): Boolean {
        stop()
        return true
    }

    private fun fit() {
        val pixels = size ?: return
        if (width == 0 || height == 0) return
        val rotation = (display?.rotation ?: Surface.ROTATION_0) * 90
        val swapped = (sensorAngle - rotation + 360) % 180 != 0
        val w = if (swapped) pixels.height else pixels.width
        val h = if (swapped) pixels.width else pixels.height
        val scale = max(width.toFloat() / w, height.toFloat() / h)
        val cx = width / 2f
        val cy = height / 2f
        val matrix = Matrix()
        matrix.setRotate(-rotation.toFloat(), cx, cy)
        val rotated = rotation % 180 != 0
        matrix.postScale(w * scale / (if (rotated) height else width),
            h * scale / (if (rotated) width else height), cx, cy)
        setTransform(matrix)
    }

    private fun stop() {
        generation++
        session?.close()
        camera?.close()
        surface?.release()
        session = null
        camera = null
        surface = null
        size = null
    }

    private fun failed(token: Long, problem: Exception) {
        if (generation != token) return
        stop()
        onError(problem)
    }

    @Suppress("DEPRECATION")
    @SuppressLint("MissingPermission")
    private fun start() {
        val texture = surfaceTexture ?: return
        if (!active || surface != null) return
        val token = ++generation
        try {
            if (context.checkSelfPermission(Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED) {
                throw SecurityException("Camera permission is required")
            }
            val manager = checkNotNull(context.getSystemService(CameraManager::class.java))
            val facing = if (front) CameraCharacteristics.LENS_FACING_FRONT else CameraCharacteristics.LENS_FACING_BACK
            val id = manager.cameraIdList.firstOrNull {
                manager.getCameraCharacteristics(it).get(CameraCharacteristics.LENS_FACING) == facing
            } ?: error("Requested camera unavailable")
            val info = manager.getCameraCharacteristics(id)
            sensorAngle = info.get(CameraCharacteristics.SENSOR_ORIENTATION) ?: 0
            val outputs = info.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP)
                ?.getOutputSizes(SurfaceTexture::class.java).orEmpty()
            val pixels = outputs.filter { it.width <= 1280 && it.height <= 1280 }.maxByOrNull { it.width * it.height }
                ?: outputs.minByOrNull { it.width * it.height } ?: error("No camera preview sizes")
            size = pixels
            fit()
            texture.setDefaultBufferSize(pixels.width, pixels.height)
            val target = Surface(texture)
            surface = target
            manager.openCamera(id, object : CameraDevice.StateCallback() {
                override fun onOpened(device: CameraDevice) {
                    if (generation != token) { device.close(); return }
                    camera = device
                    try {
                        device.createCaptureSession(listOf(target), object : CameraCaptureSession.StateCallback() {
                            override fun onConfigured(value: CameraCaptureSession) {
                                if (generation != token) { value.close(); return }
                                session = value
                                try {
                                    val request = device.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW)
                                    request.addTarget(target)
                                    value.setRepeatingRequest(request.build(), null, main)
                                } catch (error: Exception) { failed(token, error) }
                            }
                            override fun onConfigureFailed(value: CameraCaptureSession) {
                                value.close()
                                failed(token, IllegalStateException("Cannot configure preview"))
                            }
                        }, main)
                    } catch (error: Exception) { failed(token, error) }
                }
                override fun onDisconnected(device: CameraDevice) {
                    device.close()
                    failed(token, IllegalStateException("Camera disconnected"))
                }
                override fun onError(device: CameraDevice, code: Int) {
                    device.close()
                    failed(token, IllegalStateException("Camera failed ($code)"))
                }
            }, main)
        } catch (error: Exception) { failed(token, error) }
    }
}
