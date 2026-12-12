package dev.xrack.sdk.consumer

import android.Manifest
import android.app.Activity
import android.os.Bundle
import android.system.Os
import dev.xrack.platform.XRackDocumentPicker
import dev.xrack.platform.XRackMediaPermissions
import dev.xrack.platform.XRackSurfaceView
import dev.xrack.platform.XRackValue
import dev.xrack.platform.XRackVoiceCapture
import dev.xrack.platform.XRackVoicePlayback
import dev.xrack.platform.XRackVoicePlaybackWrite
import dev.xrack.platform.XRackVoiceRecorder
import java.io.File
import java.util.UUID
import kotlin.math.abs
import kotlin.math.roundToLong
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch

class VoiceCaptureActivity : Activity() {
    private val scope = MainScope()
    private lateinit var view: XRackSurfaceView
    private var capture: XRackVoiceCapture? = null
    private var playback: XRackVoicePlayback? = null
    private var reportedPlayback = false
    private var recorder: XRackVoiceRecorder? = null
    private var voiceNote: File? = null
    private var virtualAudio = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        virtualAudio = intent.getBooleanExtra("xrack-virtual-audio", false)
        if (virtualAudio) {
            Os.setenv("XRACK_MEDIA_TEST_AUDIO", "1", true)
        }
        val module = File(cacheDir, "voice-capture.mlir")
        assets.open(module.name).use { source -> module.outputStream().use { source.copyTo(it) } }
        view = XRackSurfaceView(this)
        view.open(module, "VoiceDemo")
        view.on("start-input") {
            if (XRackMediaPermissions.status(this@VoiceCaptureActivity, XRackMediaPermissions.Permission.MICROPHONE)
                == XRackMediaPermissions.Status.GRANTED) {
                startCapture()
            } else {
                requestPermissions(arrayOf(Manifest.permission.RECORD_AUDIO), 1)
                setValue("status", XRackValue.String("Grant permission, then tap Start microphone"))
            }
            null
        }
        view.on("start-loopback") {
            startLoopback()
            null
        }
        view.on("stop-loopback") {
            stopLoopback("Playback stopped")
            null
        }
        view.on("stop-input") {
            playback?.close()
            capture?.close()
            null
        }
        view.on("start-note") { recordNote(); null }
        view.on("stop-note") { recorder?.stop(); null }
        view.on("export-note") { exportNote(); null }
        if (virtualAudio && intent.getBooleanExtra("xrack-test-output", false)) {
            showAudioRouteFixture(view, testFocus = true)
        } else {
            setContentView(view)
        }
    }

    private fun recordNote() {
        if (capture != null || recorder != null) return
        if (XRackMediaPermissions.status(this, XRackMediaPermissions.Permission.MICROPHONE) !=
            XRackMediaPermissions.Status.GRANTED) {
            requestPermissions(arrayOf(Manifest.permission.RECORD_AUDIO), 1)
            view.setValue("note-status", XRackValue.String("Grant permission, then tap Record note"))
            return
        }
        val file = File(cacheDir, "voice-note-${UUID.randomUUID()}.wav")
        val input = try {
            XRackVoiceRecorder.start(this, file)
        } catch (error: Exception) {
            view.setValue("note-status", XRackValue.String(error.message ?: "Recording failed"))
            return
        }
        recorder = input
        view.setValue("note-active", XRackValue.Bool(true))
        view.setValue("note-status", XRackValue.String("Recording voice note"))
        scope.launch {
            try {
                val recording = input.awaitRecording()
                val milliseconds = input.status().samples * 1000 / XRackVoiceCapture.SAMPLE_RATE
                view.setValue("note-source", XRackValue.String(recording.absolutePath))
                voiceNote?.delete()
                voiceNote = recording
                view.setValue("note-duration", XRackValue.Int(milliseconds))
                view.setValue("note-status", XRackValue.String("Recording ready"))
            } catch (error: CancellationException) {
                throw error
            } catch (error: Exception) {
                view.setValue("note-status", XRackValue.String(error.message ?: "Recording failed"))
            } finally {
                input.close()
                recorder = null
                if (!isDestroyed) view.setValue("note-active", XRackValue.Bool(false))
            }
        }
    }

    private fun exportNote() {
        val file = voiceNote ?: return
        view.setValue("note-exporting", XRackValue.Bool(true))
        scope.launch {
            try {
                val exported = XRackDocumentPicker.exportFile(this@VoiceCaptureActivity, file, "audio/wav")
                view.setValue("note-status", XRackValue.String(if (exported) "Recording exported" else "Export canceled"))
            } catch (error: CancellationException) {
                throw error
            } catch (error: Exception) {
                view.setValue("note-status", XRackValue.String(error.message ?: "Export failed"))
            } finally {
                if (!isDestroyed) view.setValue("note-exporting", XRackValue.Bool(false))
            }
        }
    }

    private fun startLoopback() {
        if (capture == null || playback != null) return
        try {
            playback = XRackVoicePlayback.start(this)
            reportedPlayback = false
            view.setValue("loopback", XRackValue.Bool(true))
            view.setValue("playback-status", XRackValue.String("Opening playback"))
        } catch (error: IllegalStateException) {
            view.setValue("playback-status", XRackValue.String(error.message ?: "Playback failed"))
        }
    }

    private fun stopLoopback(status: String) {
        playback?.close()
        playback = null
        view.setValue("loopback", XRackValue.Bool(false))
        view.setValue("playback-status", XRackValue.String(status))
    }

    private fun startCapture() {
        if (capture != null) return
        val input = try {
            XRackVoiceCapture.start(this)
        } catch (error: IllegalStateException) {
            view.setValue("status", XRackValue.String(error.message ?: "Microphone failed"))
            return
        }
        capture = input
        view.setValue("active", XRackValue.Bool(true))
        view.setValue("status", XRackValue.String("Opening microphone"))
        view.setValue("packet-count", XRackValue.Int(0))
        view.setValue("playback-status", XRackValue.String("Playback idle"))
        scope.launch {
            var status = "Stopped"
            try {
                var count = 0L
                while (true) {
                    val frame = input.nextFrame() ?: break
                    check(frame.samples.size == XRackVoiceCapture.SAMPLES_PER_FRAME)
                    count += 1
                    playback?.let { output ->
                        try {
                            if (output.enqueue(frame) == XRackVoicePlaybackWrite.Stopped) {
                                stopLoopback("Playback interrupted")
                            } else if (!reportedPlayback && output.playedSamples() > 0) {
                                reportedPlayback = true
                                view.setValue("playback-status", XRackValue.String("Playing PCM"))
                            }
                        } catch (error: RuntimeException) {
                            stopLoopback(error.message ?: "Playback failed")
                        }
                    }
                    if (count == 1L || (!virtualAudio && count % 10 == 0L)) {
                        view.setValue("status", XRackValue.String("Receiving PCM"))
                        view.setValue("packet-count", XRackValue.Int(count))
                        val peak = frame.samples.maxOf { abs(it) }.coerceAtMost(1f)
                        view.setValue("input-level", XRackValue.Int((peak * 100).roundToLong()))
                    }
                }
            } catch (error: CancellationException) {
                throw error
            } catch (error: Exception) {
                status = error.message ?: "Microphone failed"
            } finally {
                playback?.close()
                playback = null
                input.close()
                capture = null
                if (!isDestroyed) {
                    view.setValue("active", XRackValue.Bool(false))
                    view.setValue("loopback", XRackValue.Bool(false))
                    view.setValue("playback-status", XRackValue.String("Playback stopped"))
                    view.setValue("status", XRackValue.String(status))
                }
            }
        }
    }

    override fun onDestroy() {
        playback?.close()
        capture?.close()
        recorder?.close()
        voiceNote?.delete()
        scope.cancel()
        view.close()
        super.onDestroy()
    }
}
