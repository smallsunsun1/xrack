package dev.xrack.testing.speech

import android.app.Activity
import android.os.Build
import android.os.Bundle
import android.view.WindowInsets
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView
import dev.xrack.platform.XRackSpeechSynthesizer
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch

/** Exercises the public Kotlin SDK against Android's actual speech-service API. */
class SpeechProbeActivity : Activity() {
    private val scope = MainScope()
    private lateinit var speaker: XRackSpeechSynthesizer

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        speaker = XRackSpeechSynthesizer(this)
        val layout = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        if (Build.VERSION.SDK_INT >= 30) {
            layout.setOnApplyWindowInsetsListener { view, insets ->
                val bars = insets.getInsets(WindowInsets.Type.systemBars())
                view.setPadding(bars.left, bars.top, bars.right, bars.bottom)
                insets
            }
        }
        val status = TextView(this).apply { text = "Ready to read" }
        fun action(label: String, perform: () -> Unit) {
            layout.addView(Button(this).apply {
                text = label
                setOnClickListener { perform() }
            })
        }

        fun speak(text: String, language: String) {
            scope.launch {
                status.text = "Reading"
                try {
                    status.text = when (speaker.speak(text, language)) {
                        XRackSpeechSynthesizer.Outcome.Completed -> "Finished reading"
                        XRackSpeechSynthesizer.Outcome.Stopped -> "Reading stopped"
                    }
                } catch (error: IllegalStateException) {
                    status.text = error.message
                }
            }
        }

        action("Read aloud") { speak("XRack is ready to read.", "en-US") }
        action("Read long text") { speak("The speech engine is active. ".repeat(10), "en-US") }
        action("Unsupported language") { speak("Unavailable language", "ja-JP") }
        action("Stop") { speaker.stop() }
        layout.addView(status)
        setContentView(layout)
        layout.requestApplyInsets()
    }

    override fun onStop() {
        speaker.stop()
        super.onStop()
    }

    override fun onDestroy() {
        scope.cancel()
        speaker.close()
        super.onDestroy()
    }
}
