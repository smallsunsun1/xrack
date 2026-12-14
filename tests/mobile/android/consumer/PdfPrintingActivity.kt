package dev.xrack.sdk.consumer

import android.app.Activity
import android.os.Bundle
import dev.xrack.platform.XRackPdfPrinting
import dev.xrack.platform.XRackSurfaceView
import dev.xrack.platform.XRackValue
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch

class PdfPrintingActivity : Activity() {
    private val scope = MainScope()
    private lateinit var view: XRackSurfaceView

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        val module = copyAsset("pdf-printing.mlir")
        val pdf = copyAsset("print-sample.pdf")
        view = XRackSurfaceView(this)
        view.open(module, "PrintSample")
        view.on("print") {
            view.setValue("printing", XRackValue.Bool(true))
            scope.launch {
                val status = try {
                    if (XRackPdfPrinting.print(this@PdfPrintingActivity, pdf, "XRack Print Sample")) {
                        "Print accepted"
                    } else {
                        "Print canceled"
                    }
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Exception) {
                    error.message ?: "Android could not open the print panel."
                }
                view.setValue("status", XRackValue.String(status))
                view.setValue("printing", XRackValue.Bool(false))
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

    private fun copyAsset(name: String): File = File(cacheDir, name).also { file ->
        assets.open(name).use { source -> file.outputStream().use { source.copyTo(it) } }
    }
}
