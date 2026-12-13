package dev.xrack.consumer

import android.app.Activity
import android.os.Build
import android.os.Bundle
import android.view.WindowInsets
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView
import androidx.core.view.WindowCompat
import dev.xrack.platform.XRackSdk
import dev.xrack.platform.XRackStateStore
import dev.xrack.platform.XRackStateWriteOutcome
import dev.xrack.platform.XRackSurfaceView
import dev.xrack.platform.XRackSystemBarContent
import dev.xrack.platform.XRackSystemBars
import dev.xrack.platform.XRackValue
import dev.xrack.platform.XRackVoiceCapture
import dev.xrack.platform.XRackVoiceFrame
import dev.xrack.platform.XRackVoicePlayback
import dev.xrack.platform.XRackVoicePlaybackWrite
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

class MainActivity : Activity() {
    private val scope = MainScope()
    private var rack: XRackSurfaceView? = null

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        val status = TextView(this).apply {
            text = "Preparing XRack"
            textSize = 18f
            setTextColor(0xff172744.toInt())
            val inset = (16 * resources.displayMetrics.density).toInt()
            setPadding(inset, inset, inset, inset / 2)
        }
        val read = Button(this).apply {
            text = "Read XRack count"
            isEnabled = false
            setOnClickListener { rack?.let { status.text = "XRack count: ${it.getInt("count")}" } }
        }
        val content = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            addView(status)
            addView(read)
            if (intent.getBooleanExtra("xrack-test-output", false)) {
                addView(Button(this@MainActivity).apply {
                    text = "Check voice output"
                    setOnClickListener {
                        isEnabled = false
                        scope.launch {
                            try {
                                checkVoiceOutput()
                                status.text = "Voice samples played"
                            } catch (failure: CancellationException) {
                                throw failure
                            } catch (failure: Exception) {
                                status.text = failure.message ?: "Voice output failed"
                            } finally {
                                isEnabled = true
                            }
                        }
                    }
                })
            }
        }
        if (Build.VERSION.SDK_INT >= 30) {
            WindowCompat.setDecorFitsSystemWindows(window, false)
            XRackSystemBars(content = XRackSystemBarContent.Dark).applyTo(window)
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
                if (intent.getBooleanExtra("xrack-test-writer", false)) checkStateWriter(view)
                content.addView(view, LinearLayout.LayoutParams(
                    LinearLayout.LayoutParams.MATCH_PARENT, 0, 1f
                ))
                status.text = "Native Kotlin host"
                // Keep the observation path active in the minified release APK.
                // The view closes this subscription with the Activity.
                view.observe("count", emitInitial = false) { value ->
                    status.text = "Kotlin received ${(value as XRackValue.Int).value}"
                }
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

    // Exercise both inline and worker-thread JNI callbacks after R8 shrinking.
    private suspend fun checkStateWriter(view: XRackSurfaceView) {
        val store = XRackStateStore(this)
        val key = "verification/r8-counter"
        store.writer(key, intervalMillis = 60_000).use { writer ->
            val replaced = writer.stage(null)
            val snapshot = view.saveState("count")
            val saved = writer.stage(snapshot)
            writer.requestFlush()
            check(replaced.await() == XRackStateWriteOutcome.SUPERSEDED)
            check(saved.await() == XRackStateWriteOutcome.APPLIED)
            check(store.load(key)?.contentEquals(snapshot) == true)
            val removal = writer.stage(null)
            writer.requestFlush()
            check(removal.await() == XRackStateWriteOutcome.APPLIED)
            check(store.load(key) == null)
        }
    }

    // Exercise the AAR's JNI lookups under R8 without recording or playing a tone.
    private suspend fun checkVoiceOutput() {
        val silence = FloatArray(XRackVoiceCapture.SAMPLES_PER_FRAME)
        XRackVoicePlayback.start(this).use { output ->
            val played = withTimeoutOrNull(5000) {
                var sequence = 0L
                while (output.playedSamples() == 0L) {
                    val result = output.enqueue(XRackVoiceFrame(sequence++, silence))
                    check(result != XRackVoicePlaybackWrite.Stopped) { "Voice output stopped" }
                    delay(10)
                }
                true
            }
            check(played == true) { "No voice samples played" }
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
