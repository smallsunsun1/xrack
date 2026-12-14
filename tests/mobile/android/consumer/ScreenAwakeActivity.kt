package dev.xrack.sdk.consumer

import android.app.Activity
import android.os.Build
import android.os.Bundle
import android.view.WindowInsets
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView
import dev.xrack.platform.XRackScreenAwakeRequest
import dev.xrack.platform.XRackSurfaceView
import java.io.File

class ScreenAwakeActivity : Activity() {
    private lateinit var primary: XRackSurfaceView
    private lateinit var secondary: XRackSurfaceView
    private var first: XRackScreenAwakeRequest? = null
    private var extra: XRackScreenAwakeRequest? = null
    private var other: XRackScreenAwakeRequest? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val module = File(cacheDir, "consumer.mlir")
        assets.open(module.name).use { source -> module.outputStream().use { source.copyTo(it) } }
        primary = XRackSurfaceView(this).also { it.open(module, "Consumer") }
        secondary = XRackSurfaceView(this).also { it.open(module, "Consumer") }

        val panels = LinearLayout(this)
        fun attachPrimary() {
            panels.addView(primary, 0, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 1f))
        }
        attachPrimary()
        panels.addView(secondary, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 1f))

        val content = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        content.addView(TextView(this).apply { text = "Screen awake fixture" })
        fun action(label: String, callback: () -> Unit) {
            content.addView(Button(this).apply {
                text = label
                setOnClickListener { callback() }
            })
        }
        action("Hold primary") { if (first == null) first = primary.keepScreenAwake() }
        action("Hold extra") { if (extra == null) extra = primary.keepScreenAwake() }
        action("Hold secondary") { if (other == null) other = secondary.keepScreenAwake() }
        action("Release primary") { first?.close(); first = null }
        action("Release extra") { extra?.close(); extra = null }
        action("Release secondary") { other?.close(); other = null }
        action("Toggle primary attachment") {
            if (primary.parent == null) attachPrimary() else panels.removeView(primary)
        }
        action("Toggle host awake flag") {
            if (first == null && extra == null) primary.keepScreenOn = !primary.keepScreenOn
        }
        action("Close primary component") { primary.close() }
        content.addView(panels, LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, 0, 1f))
        if (Build.VERSION.SDK_INT >= 30) {
            window.setDecorFitsSystemWindows(false)
            content.setOnApplyWindowInsetsListener { view, insets ->
                val safe = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
                view.setPadding(safe.left, safe.top, safe.right, safe.bottom)
                insets
            }
        }
        setContentView(content)
    }

    override fun onDestroy() {
        first?.close()
        extra?.close()
        other?.close()
        primary.close()
        secondary.close()
        super.onDestroy()
    }
}
