package dev.xrack.consumer

import android.app.Activity
import android.os.Build
import android.os.Bundle
import android.view.WindowInsets
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView
import dev.xrack.platform.XRackSdk
import dev.xrack.platform.XRackSurfaceView
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

class MainActivity : Activity() {
    private val scope = MainScope()
    private var rack: XRackSurfaceView? = null

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        val status = TextView(this).apply { text = "Preparing XRack" }
        val read = Button(this).apply {
            text = "Read XRack count"
            isEnabled = false
            setOnClickListener { rack?.let { status.text = "XRack count: ${it.getInt("count")}" } }
        }
        val content = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            addView(status)
            addView(read)
        }
        if (Build.VERSION.SDK_INT >= 30) {
            window.setDecorFitsSystemWindows(false)
            content.setOnApplyWindowInsetsListener { view, insets ->
                val safe = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
                view.setPadding(safe.left, safe.top, safe.right, safe.bottom)
                insets
            }
        }
        setContentView(content)
        scope.launch {
            try {
                val module = withContext(Dispatchers.IO) {
                    XRackSdk.prepareBundledUi(this@MainActivity)
                }
                val view = XRackSurfaceView(this@MainActivity)
                rack = view
                view.open(module, "Consumer")
                view.setInt("count", state?.getLong(COUNT, 10L) ?: 10L)
                content.addView(view, LinearLayout.LayoutParams(
                    LinearLayout.LayoutParams.MATCH_PARENT, 0, 1f
                ))
                status.text = "Native Kotlin host"
                read.isEnabled = true
            } catch (failure: CancellationException) {
                throw failure
            } catch (failure: Exception) {
                rack?.close()
                rack = null
                status.text = failure.message ?: "Could not open the XRack UI"
            }
        }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        rack?.let { outState.putLong(COUNT, it.getInt("count")) }
    }

    override fun onDestroy() {
        scope.cancel()
        rack?.close()
        super.onDestroy()
    }

    private companion object { const val COUNT = "xrack-count" }
}
