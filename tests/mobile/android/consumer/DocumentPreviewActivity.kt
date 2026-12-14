package dev.xrack.sdk.consumer

import android.app.Activity
import android.os.Bundle
import dev.xrack.platform.XRackDocumentPreview
import dev.xrack.platform.XRackSurfaceView
import dev.xrack.platform.XRackValue
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch

class DocumentPreviewActivity : Activity() {
    private val scope = MainScope()
    private lateinit var view: XRackSurfaceView

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        val module = copyAsset("document-preview.mlir", "document-preview.mlir")
        val pdf = copyAsset("print-sample.pdf", "xrack-preview-sample.pdf")
        val note = copyAsset("xrack-preview-note.txt", "xrack-preview-note.txt")
        view = XRackSurfaceView(this)
        view.open(module, "DocumentPreviewSample")
        view.on("preview") { arguments ->
            val usePdf = (arguments.singleOrNull() as? XRackValue.Bool)?.value ?: return@on null
            val file = if (usePdf) pdf else note
            view.setValue("previewing", XRackValue.Bool(true))
            scope.launch {
                val status = try {
                    if (XRackDocumentPreview.open(this@DocumentPreviewActivity, file)) {
                        "Preview requested"
                    } else {
                        "No compatible document viewer"
                    }
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Exception) {
                    error.message ?: "Android could not open the document viewer."
                }
                view.setValue("status", XRackValue.String(status))
                view.setValue("previewing", XRackValue.Bool(false))
            }
            null
        }
        setContentView(view)
    }

    override fun onDestroy() {
        scope.cancel()
        view.close()
        super.onDestroy()
    }

    private fun copyAsset(asset: String, name: String): File = File(cacheDir, name).also { file ->
        assets.open(asset).use { source -> file.outputStream().use { source.copyTo(it) } }
    }
}
