package dev.xrack.sdk.consumer

import android.app.Activity
import android.os.Bundle
import dev.xrack.platform.XRackColor
import dev.xrack.platform.XRackLength
import dev.xrack.platform.XRackPoint2D
import dev.xrack.platform.XRackPoint3D
import dev.xrack.platform.XRackSurfaceView
import dev.xrack.sdk.consumer.visual.XRackUI
import java.io.File

class VisualValuesActivity : Activity() {
    private lateinit var module: File
    private lateinit var view: XRackSurfaceView
    private lateinit var ui: XRackUI.VisualValuesConsumer

    private val androidColor = 0x80E95125.toInt()
    private val sampleWidth = XRackLength(143.625)
    private val style = XRackUI.VisualStyle(XRackColor(0x256bc8f4u), XRackLength(101.5))

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        module = File(cacheDir, "visual-values.mlir")
        assets.open(module.name).use { source -> module.outputStream().use { source.copyTo(it) } }
        view = XRackSurfaceView(this)
        open(null)
        setContentView(view)
    }

    private fun open(restoring: ByteArray?) {
        ui = XRackUI.VisualValuesConsumer(view, module, restoring)
        var received = 0
        val listener = ui.connectProjected {
            check(it == XRackPoint3D(20.25, 0.0, -3.5))
            received++
        }
        ui.connectProjected { received += 10 }.use {
            ui.invokeProjectSample(XRackPoint2D(20.25, -3.5))
        }
        ui.invokeProjectSample(XRackPoint2D(20.25, -3.5))
        listener.disconnect()
        ui.invokeProjectSample(XRackPoint2D(0.0, 0.0))
        check(received == 12 && !listener.isConnected)
        ui.onApplyValues {
            ui.setSampleColor(XRackColor.fromArgb(androidColor))
            ui.setSampleWidth(sampleWidth)
            ui.setPalette(style)
            checkValues()
            ui.setHostStatus("Host values applied")
        }
        ui.onRestoreValues {
            val snapshot = view.saveState("sample-color", "sample-width", "palette")
            view.post {
                open(snapshot)
                checkValues()
                ui.setHostStatus("Host values restored")
            }
        }
        ui.onReportStyle { value ->
            check(value == style)
            ui.setHostStatus("Host callback received style")
        }
    }

    private fun checkValues() {
        check(ui.getSampleColor().toArgb() == androidColor)
        check(ui.getSampleWidth() == sampleWidth)
        check(ui.getPalette() == style)
        check(ui.invokeEchoStyle(style) == style)
    }

    override fun onDestroy() {
        view.close()
        super.onDestroy()
    }
}
