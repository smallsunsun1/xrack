#include "crates/xrack-media/audio_device.h"
#include <stdio.h>
#include <time.h>

int xrack_check_virtual_capture(void) {
    int error = 0;
    XrackVoiceInput *capture = xr_voice_input_open(1, &error);
    if (!capture) {
        fprintf(stderr, "Cannot open virtual input: %s\n", xr_voice_input_error(error));
        return 1;
    }
    const struct timespec delay = {.tv_sec = 0, .tv_nsec = 5000000};
    size_t count = 0;
    uint64_t previous = 0;
    int failure = 0;
    // A simulator can briefly suspend its virtual audio thread while the host is busy.
    for (unsigned attempt = 0; attempt < 2000 && count < 10; attempt++) {
        float samples[XRACK_VOICE_SAMPLES];
        uint64_t sequence;
        int result = xr_voice_input_read(capture, &sequence, samples);
        if (result == 0) {
            nanosleep(&delay, NULL);
            continue;
        }
        if (result < 0 || (count && sequence <= previous)) {
            failure = 1;
            break;
        }
        for (size_t index = 0; index < XRACK_VOICE_SAMPLES; index++) {
            if (samples[index] != 0.0f)
                failure = 1;
        }
        previous = sequence;
        count++;
    }
    xr_voice_input_close(capture);
    if (failure || count != 10) {
        fprintf(stderr, "Read %zu complete packets with result %d\n", count, failure);
        return 1;
    }
    printf("Verified 10 ordered 480-sample PCM packets and closed the virtual input.\n");
    return 0;
}

#ifdef __ANDROID__
int main(void) {
    return xrack_check_virtual_capture();
}
#endif
