package dev.xrack.platform

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.os.Build
import android.os.Handler
import android.os.Looper

/** Applications share one focus request across their playing MediaPlayer instances. */
object XRackAudioFocus {
    private data class Grant(
        val id: Long,
        val audio: AudioManager,
        val request: AudioFocusRequest,
        val context: Context,
        val noisy: BroadcastReceiver,
        var users: Int = 1,
    )

    private var current: Grant? = null
    private var sequence = 0L

    @JvmStatic
    private external fun audioInterrupted()

    @JvmStatic
    @Synchronized
    fun acquire(context: Context): Long {
        current?.let { grant ->
            grant.users++
            return grant.id
        }
        val application = context.applicationContext ?: context
        val audio = application.getSystemService(AudioManager::class.java) ?: return 0L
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
        val noisy = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) {
                if (intent.action == AudioManager.ACTION_AUDIO_BECOMING_NOISY) lose(id)
            }
        }
        val filter = IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY)
        try {
            if (Build.VERSION.SDK_INT >= 33) {
                application.registerReceiver(noisy, filter, Context.RECEIVER_NOT_EXPORTED)
            } else {
                @Suppress("DEPRECATION")
                application.registerReceiver(noisy, filter)
            }
        } catch (error: RuntimeException) {
            audio.abandonAudioFocusRequest(request)
            android.util.Log.w("XRackAudioFocus", "Could not observe audio output changes", error)
            return 0L
        }
        current = Grant(id, audio, request, application, noisy)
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
        audioInterrupted()
        abandon(grant)
    }

    private fun abandon(grant: Grant) {
        current = null
        try {
            grant.context.unregisterReceiver(grant.noisy)
        } finally {
            grant.audio.abandonAudioFocusRequest(grant.request)
        }
    }
}
