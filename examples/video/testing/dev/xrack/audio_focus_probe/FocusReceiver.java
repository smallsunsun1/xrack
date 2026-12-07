package dev.xrack.audio_focus_probe;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.media.AudioAttributes;
import android.media.AudioFocusRequest;
import android.media.AudioManager;

/** A competing focus client that leaves the tested application's window in front. */
public final class FocusReceiver extends BroadcastReceiver {
    private static AudioFocusRequest grant;

    @Override
    public void onReceive(Context context, Intent intent) {
        AudioManager audio = context.getSystemService(AudioManager.class);
        if (audio == null) {
            setResultData("audio manager unavailable");
            return;
        }
        if (grant != null) {
            audio.abandonAudioFocusRequest(grant);
            grant = null;
        }
        if ("dev.xrack.audio_focus_probe.TAKE".equals(intent.getAction())) {
            AudioAttributes attributes = new AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_MEDIA)
                    .build();
            AudioFocusRequest request = new AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
                    .setAudioAttributes(attributes)
                    .setOnAudioFocusChangeListener(change -> { })
                    .build();
            if (audio.requestAudioFocus(request) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED) {
                grant = request;
                setResultData("focus granted");
            } else {
                setResultData("focus denied");
            }
        } else {
            setResultData("focus released");
        }
    }
}
