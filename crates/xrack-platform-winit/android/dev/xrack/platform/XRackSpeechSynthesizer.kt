package dev.xrack.platform

import android.content.Context
import android.media.AudioAttributes
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.speech.tts.TextToSpeech
import android.speech.tts.UtteranceProgressListener
import android.speech.tts.Voice
import java.util.Locale
import java.util.concurrent.atomic.AtomicLong
import kotlin.coroutines.resumeWithException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext

/** Plays text through the system voice selected on this device. */
class XRackSpeechSynthesizer(context: Context) : AutoCloseable {
    enum class Outcome { Completed, Stopped }

    private data class Request(
        val token: Long,
        val text: String,
        val language: String?,
        val rate: Float,
        val reply: (Result<Outcome>) -> Unit,
    )

    private val context = context.applicationContext
    private val main = Handler(Looper.getMainLooper())
    private val tokens = AtomicLong(1)
    private var engine: TextToSpeech? = null
    private var initialized = false
    private var closed = false
    private var defaultVoice: Voice? = null
    private var current: Request? = null

    /** A new utterance replaces this synthesizer's previous utterance. */
    suspend fun speak(
        text: String,
        language: String? = null,
        rate: Float = 1f,
    ): Outcome = withContext(Dispatchers.Main.immediate) {
        suspendCancellableCoroutine { reply ->
            val token = tokens.getAndIncrement()
            reply.invokeOnCancellation { main.post { stop(token) } }
            if (reply.isActive) {
                start(token, text, language, rate) { result ->
                    result.fold(
                        { reply.resumeWith(Result.success(it)) },
                        { reply.resumeWithException(it) },
                    )
                }
            }
        }
    }

    /** Request an immediate stop. The active call returns Stopped. */
    fun stop() = onMain { stop(0) }

    override fun close() = onMain {
        if (!closed) {
            closed = true
            stop(0)
            engine?.shutdown()
            engine = null
        }
    }

    internal fun start(
        token: Long,
        text: String,
        language: String?,
        rate: Float,
        reply: (Result<Outcome>) -> Unit,
    ) {
        check(Looper.myLooper() == Looper.getMainLooper())
        val problem = when {
            closed -> "The speech engine is closed."
            text.isBlank() -> "There is no text to read."
            text.length > TextToSpeech.getMaxSpeechInputLength() -> "The text exceeds the Android speech engine's input limit."
            rate !in 0.5f..2f -> "The speech rate must be between 0.5 and 2."
            language != null && language.isBlank() -> "The speech language is empty."
            else -> null
        }
        if (problem != null) {
            reply(Result.failure(IllegalArgumentException(problem)))
            return
        }
        val previous = current
        current = Request(token, text, language, rate, reply)
        if (previous != null) {
            if (initialized) engine?.stop()
            previous.reply(Result.success(Outcome.Stopped))
        }
        if (current?.token != token) return
        if (initialized) {
            playCurrent()
        } else if (engine == null) {
            // Some engines report an initialization error before the constructor returns.
            engine = TextToSpeech(context) { status -> main.post { finishInitialization(status) } }
        }
    }

    internal fun stop(token: Long) {
        check(Looper.myLooper() == Looper.getMainLooper())
        val request = current ?: return
        if (token != 0L && request.token != token) return
        current = null
        if (initialized) engine?.stop()
        request.reply(Result.success(Outcome.Stopped))
    }

    private fun finishInitialization(status: Int) {
        val speech = engine ?: return
        if (closed) return
        if (status != TextToSpeech.SUCCESS) {
            engine = null
            speech.shutdown()
            failCurrent("The Android speech engine is unavailable.")
            return
        }
        defaultVoice = speech.defaultVoice
        speech.setAudioAttributes(
            AudioAttributes.Builder()
                .setUsage(AudioAttributes.USAGE_MEDIA)
                .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
                .build(),
        )
        val listener = object : UtteranceProgressListener() {
            override fun onStart(utteranceId: String) = Unit
            override fun onDone(utteranceId: String) = finish(utteranceId, Result.success(Outcome.Completed))
            override fun onStop(utteranceId: String, interrupted: Boolean) =
                finish(utteranceId, Result.success(Outcome.Stopped))

            @Deprecated("Required by UtteranceProgressListener")
            override fun onError(utteranceId: String) {
                onError(utteranceId, TextToSpeech.ERROR)
            }

            override fun onError(utteranceId: String, errorCode: Int) =
                finish(utteranceId, Result.failure(IllegalStateException("The speech engine reported error $errorCode.")))
        }
        if (speech.setOnUtteranceProgressListener(listener) != TextToSpeech.SUCCESS) {
            engine = null
            speech.shutdown()
            failCurrent("The Android speech engine could not register its playback callback.")
            return
        }
        initialized = true
        playCurrent()
    }

    private fun playCurrent() {
        val speech = engine ?: return
        val request = current ?: return
        val language = request.language
        val voiceReady = if (language == null) {
            defaultVoice?.let { speech.setVoice(it) == TextToSpeech.SUCCESS } ?: true
        } else {
            val locale = Locale.forLanguageTag(language.trim())
            locale.language.isNotEmpty() && speech.setLanguage(locale) >= TextToSpeech.LANG_AVAILABLE
        }
        if (!voiceReady) {
            failCurrent("No Android speech voice is available for ${language ?: "the default language"}.")
        } else if (speech.setSpeechRate(request.rate) != TextToSpeech.SUCCESS ||
            speech.speak(request.text, TextToSpeech.QUEUE_FLUSH, Bundle(), request.token.toString()) != TextToSpeech.SUCCESS
        ) {
            failCurrent("The Android speech engine could not start playback.")
        }
    }

    private fun failCurrent(message: String) {
        val request = current ?: return
        current = null
        request.reply(Result.failure(IllegalStateException(message)))
    }

    private fun finish(id: String, result: Result<Outcome>) {
        main.post {
            val request = current
            if (request != null && request.token.toString() == id) {
                current = null
                request.reply(result)
            }
        }
    }

    private fun onMain(action: () -> Unit) {
        if (Looper.myLooper() == Looper.getMainLooper()) action() else main.post(action)
    }
}
