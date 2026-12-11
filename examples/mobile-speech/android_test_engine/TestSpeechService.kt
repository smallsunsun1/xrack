package dev.xrack.testing.speech

import android.media.AudioFormat
import android.speech.tts.SynthesisCallback
import android.speech.tts.SynthesisRequest
import android.speech.tts.TextToSpeech
import android.speech.tts.TextToSpeechService
import java.util.concurrent.atomic.AtomicLong
import kotlin.math.sin

/** Deterministic PCM for emulator tests of the Android speech-service lifecycle. */
class TestSpeechService : TextToSpeechService() {
    private val stops = AtomicLong()

    @Deprecated("Required by TextToSpeechService")
    override fun onGetLanguage(): Array<String> = arrayOf("eng", "USA", "")

    override fun onIsLanguageAvailable(language: String, country: String, variant: String): Int =
        when {
            language != "eng" -> TextToSpeech.LANG_NOT_SUPPORTED
            country == "USA" -> TextToSpeech.LANG_COUNTRY_AVAILABLE
            else -> TextToSpeech.LANG_AVAILABLE
        }

    override fun onLoadLanguage(language: String, country: String, variant: String): Int =
        onIsLanguageAvailable(language, country, variant)

    override fun onStop() {
        stops.incrementAndGet()
    }

    override fun onSynthesizeText(request: SynthesisRequest, callback: SynthesisCallback) {
        val epoch = stops.get()
        val rate = 16_000
        val samples = (callback.maxBufferSize / 2).coerceAtMost(1024)
        val tone = ByteArray(samples * 2)
        val frames = if (request.charSequenceText.length > 60) 12 * rate else rate / 2
        if (samples == 0 || callback.start(rate, AudioFormat.ENCODING_PCM_16BIT, 1) != TextToSpeech.SUCCESS) return
        var offset = 0
        while (offset < frames && stops.get() == epoch) {
            val count = minOf(samples, frames - offset)
            for (index in 0 until count) {
                val amplitude = (sin((offset + index) * 2.0 * Math.PI * 440.0 / rate) * 512.0).toInt()
                tone[index * 2] = amplitude.toByte()
                tone[index * 2 + 1] = (amplitude shr 8).toByte()
            }
            if (callback.audioAvailable(tone, 0, count * 2) != TextToSpeech.SUCCESS) return
            offset += count
        }
        if (stops.get() == epoch) callback.done()
    }
}
