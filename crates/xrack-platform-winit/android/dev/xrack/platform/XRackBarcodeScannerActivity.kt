package dev.xrack.platform

import android.annotation.SuppressLint
import android.app.Activity
import android.content.Intent
import android.graphics.Color
import android.graphics.ImageFormat
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CaptureRequest
import android.media.ImageReader
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.os.SystemClock
import android.util.Size
import android.view.Gravity
import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.WindowInsets
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView
import kotlin.math.abs
import kotlin.math.min

/** Private camera screen returning one textual barcode to the embedder. */
class XRackBarcodeScannerActivity : Activity(), SurfaceHolder.Callback {
    private val main = Handler(Looper.getMainLooper())
    private val analysis = HandlerThread("xrack-barcode-camera")
    private lateinit var analyzer: Handler
    private lateinit var preview: SurfaceView
    private var resumed = false
    @Volatile private var generation = 0
    private var opening = false
    private var completed = false
    private var camera: CameraDevice? = null
    private var session: CameraCaptureSession? = null
    private var images: ImageReader? = null
    private var previewSize: Size? = null
    private var orientation = 0
    private var frontCamera = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        analysis.start()
        analyzer = Handler(analysis.looper)
        preview = SurfaceView(this).apply { holder.addCallback(this@XRackBarcodeScannerActivity) }
        val title = TextView(this).apply {
            text = "Point the camera at a barcode"
            textSize = 18f
            setTextColor(Color.WHITE)
            gravity = Gravity.CENTER
            setPadding(dp(16), dp(12), dp(16), dp(12))
        }
        val close = Button(this).apply {
            text = "Cancel"
            setOnClickListener { finishScan() }
        }
        val column = LinearLayout(this).apply {
            this.orientation = LinearLayout.VERTICAL
            setBackgroundColor(Color.rgb(13, 22, 27))
            addView(title, LinearLayout.LayoutParams(-1, -2))
            addView(preview, LinearLayout.LayoutParams(-1, 0, 1f))
            addView(close, LinearLayout.LayoutParams(-1, -2))
            setOnApplyWindowInsetsListener { view, insets ->
                @Suppress("DEPRECATION")
                view.setPadding(
                    insets.systemWindowInsetLeft,
                    insets.systemWindowInsetTop,
                    insets.systemWindowInsetRight,
                    insets.systemWindowInsetBottom,
                )
                insets
            }
        }
        setContentView(column)
    }

    override fun onResume() {
        super.onResume()
        resumed = true
        startCamera()
    }

    override fun onPause() {
        resumed = false
        stopCamera()
        super.onPause()
    }

    override fun onDestroy() {
        preview.holder.removeCallback(this)
        stopCamera()
        analysis.quitSafely()
        super.onDestroy()
    }

    override fun surfaceCreated(holder: SurfaceHolder) = startCamera()
    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
        rescalePreview(width, height)
        startCamera()
    }
    override fun surfaceDestroyed(holder: SurfaceHolder) = stopCamera()

    private fun finishScan(barcode: XRackBarcodeReader.Barcode? = null, error: String? = null) {
        if (completed) return
        completed = true
        stopCamera()
        when {
            barcode != null -> setResult(RESULT_OK, Intent()
                .putExtra(XRackBarcodeReader.SCAN_FORMAT, barcode.format.value)
                .putExtra(XRackBarcodeReader.SCAN_TEXT, barcode.text))
            error != null -> setResult(RESULT_OK, Intent().putExtra(XRackBarcodeReader.SCAN_ERROR, error))
            else -> setResult(RESULT_CANCELED)
        }
        finish()
    }

    @SuppressLint("MissingPermission")
    private fun startCamera() {
        if (!resumed || completed || opening || camera != null || !preview.holder.surface.isValid) return
        if (XRackMediaPermissions.status(this, XRackMediaPermissions.Permission.CAMERA) !=
            XRackMediaPermissions.Status.GRANTED) {
            finishScan(error = "Camera access is unavailable.")
            return
        }
        val attempt = ++generation
        opening = true
        try {
            val manager = checkNotNull(getSystemService(CameraManager::class.java))
            val candidates = manager.cameraIdList
            val id = candidates.firstOrNull {
                manager.getCameraCharacteristics(it).get(CameraCharacteristics.LENS_FACING) ==
                    CameraCharacteristics.LENS_FACING_BACK
            } ?: candidates.firstOrNull()
            checkNotNull(id) { "No camera is available for barcode scanning." }
            val properties = manager.getCameraCharacteristics(id)
            val outputs = checkNotNull(properties.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP))
            val sizes = outputs.getOutputSizes(ImageFormat.YUV_420_888).orEmpty()
            val available = outputs.getOutputSizes(SurfaceHolder::class.java).orEmpty().toSet()
            val size = sizes.filter { it in available && maxOf(it.width, it.height) <= 2048 }
                .minByOrNull { abs(it.width * it.height - 1280 * 720) }
                ?: error("This camera does not provide a compatible preview size.")
            orientation = properties.get(CameraCharacteristics.SENSOR_ORIENTATION) ?: 0
            frontCamera = properties.get(CameraCharacteristics.LENS_FACING) == CameraCharacteristics.LENS_FACING_FRONT
            previewSize = size
            preview.holder.setFixedSize(size.width, size.height)
            rescalePreview(preview.width, preview.height)
            val autoFocus = properties.get(CameraCharacteristics.CONTROL_AF_AVAILABLE_MODES)
                ?.contains(CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_PICTURE) == true
            manager.openCamera(id, object : CameraDevice.StateCallback() {
                override fun onOpened(device: CameraDevice) {
                    if (attempt != generation || !resumed) {
                        device.close()
                        return
                    }
                    opening = false
                    camera = device
                    startPreview(device, size, autoFocus, attempt)
                }

                override fun onDisconnected(device: CameraDevice) {
                    device.close()
                    if (attempt == generation) finishScan(error = "The camera was disconnected.")
                }

                override fun onError(device: CameraDevice, error: Int) {
                    device.close()
                    if (attempt == generation) finishScan(error = "The camera could not start ($error).")
                }
            }, main)
        } catch (failure: Exception) {
            finishScan(error = failure.message ?: "The camera could not open.")
        }
    }

    @Suppress("DEPRECATION")
    private fun startPreview(device: CameraDevice, size: Size, autoFocus: Boolean, attempt: Int) {
        try {
            val reader = ImageReader.newInstance(size.width, size.height, ImageFormat.YUV_420_888, 2)
            images = reader
            val decoder = XRackBarcodeReader.FrameDecoder()
            var lastFrame = 0L
            reader.setOnImageAvailableListener({ input ->
                if (attempt != generation) return@setOnImageAvailableListener
                val latest = try {
                    input.acquireLatestImage()
                } catch (_: IllegalStateException) {
                    return@setOnImageAvailableListener
                }
                latest?.use { image ->
                    val now = SystemClock.elapsedRealtime()
                    if (now - lastFrame >= 100) {
                        lastFrame = now
                        decoder.decode(image)?.let { code ->
                            main.post { if (attempt == generation && resumed) finishScan(code) }
                        }
                    }
                }
            }, analyzer)
            val surface = preview.holder.surface
            val request = device.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW).apply {
                addTarget(surface)
                addTarget(reader.surface)
                if (autoFocus) set(CaptureRequest.CONTROL_AF_MODE, CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_PICTURE)
            }.build()
            device.createCaptureSession(listOf(surface, reader.surface), object : CameraCaptureSession.StateCallback() {
                override fun onConfigured(capture: CameraCaptureSession) {
                    if (attempt != generation || !resumed) {
                        capture.close()
                        return
                    }
                    session = capture
                    try {
                        capture.setRepeatingRequest(request, null, main)
                    } catch (failure: Exception) {
                        finishScan(error = failure.message ?: "The camera preview could not start.")
                    }
                }

                override fun onConfigureFailed(capture: CameraCaptureSession) {
                    capture.close()
                    if (attempt == generation) finishScan(error = "The camera could not configure its preview.")
                }
            }, main)
        } catch (failure: Exception) {
            finishScan(error = failure.message ?: "The camera preview could not start.")
        }
    }

    private fun stopCamera() {
        generation++
        opening = false
        session?.close()
        session = null
        camera?.close()
        camera = null
        images?.let { reader ->
            reader.setOnImageAvailableListener(null, null)
            analyzer.post { reader.close() }
        }
        images = null
    }

    private fun rescalePreview(width: Int, height: Int) {
        val size = previewSize ?: return
        if (width <= 0 || height <= 0) return
        val degrees = when (preview.display?.rotation) {
            Surface.ROTATION_90 -> 90
            Surface.ROTATION_180 -> 180
            Surface.ROTATION_270 -> 270
            else -> 0
        }
        val rotated = (orientation + if (frontCamera) degrees else -degrees) % 180 != 0
        val w = if (rotated) size.height else size.width
        val h = if (rotated) size.width else size.height
        val fit = min(width.toFloat() / w, height.toFloat() / h)
        preview.scaleX = w * fit / width
        preview.scaleY = h * fit / height
    }

    private fun dp(value: Int): Int = (value * resources.displayMetrics.density).toInt()
}
