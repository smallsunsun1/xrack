package dev.xrack.platform

import android.content.Context
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.os.Handler
import android.os.Looper

/** Applications share one focus request across their playing MediaPlayer instances. */
object XRackAudioFocus {
    private data class Grant(
        val id: Long,
        val audio: AudioManager,
        val request: AudioFocusRequest,
        var users: Int = 1,
    )

    private var current: Grant? = null
    private var sequence = 0L

    @JvmStatic
    private external fun lostAudioFocus()

    @JvmStatic
    @Synchronized
    fun acquire(context: Context): Long {
        current?.let { grant ->
            grant.users++
            return grant.id
        }
        val audio = context.getSystemService(AudioManager::class.java) ?: return 0L
        val id = ++sequence
        val attributes = AudioAttributes.Builder()
            .setUsage(AudioAttributes.USAGE_MEDIA)
            .setContentType(AudioAttributes.CONTENT_TYPE_MOVIE)
            .build()
        val request = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
            .setAudioAttributes(attributes)
            .setWillPauseWhenDucked(true)
            .setOnAudioFocusChangeListener({ change ->
                if (change < 0) lose(id)
            }, Handler(Looper.getMainLooper()))
            .build()
        if (audio.requestAudioFocus(request) != AudioManager.AUDIOFOCUS_REQUEST_GRANTED) return 0L
        current = Grant(id, audio, request)
        return id
    }

    @JvmStatic
    @Synchronized
    fun release(id: Long) {
        val grant = current?.takeIf { it.id == id } ?: return
        if (--grant.users == 0) abandon(grant)
    }

    @Synchronized
    private fun lose(id: Long) {
        val grant = current?.takeIf { it.id == id } ?: return
        lostAudioFocus()
        abandon(grant)
    }

    private fun abandon(grant: Grant) {
        current = null
        grant.audio.abandonAudioFocusRequest(grant.request)
    }
}
