// Shared implementation compiled as C or as Objective-C for the iOS backend.
#include "audio_device.h"
#ifdef XRACK_MOBILE_VOICE
#define MA_NO_MP3
#define MA_NO_FLAC
#else
#define MA_NO_DECODING
#endif
#define MA_NO_ENCODING
#define MA_NO_RESOURCE_MANAGER
#define MA_NO_NODE_GRAPH
#define MA_NO_ENGINE
#define MA_NO_GENERATION
#define MINIAUDIO_IMPLEMENTATION
#include "miniaudio.h"
#include <stdbool.h>
#ifdef XRACK_MOBILE_VOICE
#include <stdatomic.h>
#endif
#include <stdlib.h>
#include <string.h>

#if defined(MA_APPLE_MOBILE) && defined(XRACK_MOBILE_VOICE)
#include <pthread.h>

// Capture and playback share one iOS audio session. Only the last device close deactivates it.
static pthread_mutex_t voice_context_lock = PTHREAD_MUTEX_INITIALIZER;
static ma_context voice_context;
static unsigned voice_context_users;

static ma_result ios_device_init(const ma_device_config *config, ma_device *device) {
    pthread_mutex_lock(&voice_context_lock);
    if (!voice_context_users) {
        ma_backend backend = ma_backend_coreaudio;
        ma_context_config context = ma_context_config_init();
        context.coreaudio.sessionCategory = ma_ios_session_category_play_and_record;
        ma_result result = ma_context_init(&backend, 1, &context, &voice_context);
        if (result != MA_SUCCESS) {
            pthread_mutex_unlock(&voice_context_lock);
            return result;
        }
    }
    ma_result result = ma_device_init(&voice_context, config, device);
    if (result == MA_SUCCESS)
        voice_context_users++;
    else if (!voice_context_users)
        ma_context_uninit(&voice_context);
    pthread_mutex_unlock(&voice_context_lock);
    return result;
}
#endif

static void close_device(ma_device *device, bool fixture) {
#if defined(MA_APPLE_MOBILE) && defined(XRACK_MOBILE_VOICE)
    if (!fixture) {
        pthread_mutex_lock(&voice_context_lock);
        ma_device_uninit(device);
        if (--voice_context_users == 0)
            ma_context_uninit(&voice_context);
        pthread_mutex_unlock(&voice_context_lock);
        return;
    }
#else
    (void)fixture;
#endif
    ma_device_uninit(device);
}

static bool test_audio_device(void) {
    const char *value = getenv("XRACK_MEDIA_TEST_AUDIO");
    return value && strcmp(value, "1") == 0;
}

static ma_result open_device(ma_device *device, const ma_device_config *config, bool fixture) {
    ma_result result;
    if (fixture) {
        ma_backend backend = ma_backend_null;
        result = ma_device_init_ex(&backend, 1, NULL, config, device);
    } else {
#if defined(MA_APPLE_MOBILE) && defined(XRACK_MOBILE_VOICE)
        result = ios_device_init(config, device);
#else
        result = ma_device_init(NULL, config, device);
#endif
    }
    if (result != MA_SUCCESS)
        return result;
    if (!fixture && device->pContext->backend == ma_backend_null)
        result = MA_NO_DEVICE;
    else
        result = ma_device_start(device);
    if (result != MA_SUCCESS)
        close_device(device, fixture);
    return result;
}

struct XrackAudioDevice {
    ma_device device;
    xr_audio_render render;
    void *user;
    bool fixture;
    bool host_session;
};

#ifdef XRACK_MOBILE_VOICE
static _Atomic uint32_t audio_interruptions;

uint32_t xr_audio_interruption_generation(void) {
    return atomic_load_explicit(&audio_interruptions, memory_order_acquire);
}

#ifndef MA_APPLE_MOBILE
static void output_notification(const ma_device_notification *notification) {
    if (notification->type == ma_device_notification_type_interruption_began)
        atomic_fetch_add_explicit(&audio_interruptions, 1, memory_order_release);
}
#endif
#endif

static void output(ma_device *device, void *buffer, const void *input, ma_uint32 frames) {
    (void)input;
    XrackAudioDevice *audio = device->pUserData;
    ma_uint32 rate = device->playback.internalSampleRate;
    ma_uint32 delay = rate ? (ma_uint32)((ma_uint64)device->playback.internalPeriodSizeInFrames * 48000 / rate) : frames;
    audio->render(audio->user, buffer, frames, delay);
}

#if defined(MA_APPLE_MOBILE) && defined(XRACK_MOBILE_VOICE)
static pthread_mutex_t route_observer_lock = PTHREAD_MUTEX_INITIALIZER;
static unsigned route_observer_users;
static id route_observer;
static id interruption_observer;

static bool output_was_removed(AVAudioSession *session, NSNotification *notification) {
    NSNumber *reason = notification.userInfo[AVAudioSessionRouteChangeReasonKey];
    if (reason.unsignedIntegerValue != AVAudioSessionRouteChangeReasonOldDeviceUnavailable)
        return false;
    AVAudioSessionRouteDescription *previous = notification.userInfo[AVAudioSessionRouteChangePreviousRouteKey];
    if (!previous)
        return true;
    NSMutableSet<NSString *> *current = [NSMutableSet set];
    for (AVAudioSessionPortDescription *port in session.currentRoute.outputs)
        [current addObject:port.UID];
    for (AVAudioSessionPortDescription *port in previous.outputs) {
        if (![current containsObject:port.UID])
            return true;
    }
    return false;
}

static void watch_output_route(void) {
    @autoreleasepool {
        pthread_mutex_lock(&route_observer_lock);
        if (route_observer_users++ == 0) {
            AVAudioSession *session = [AVAudioSession sharedInstance];
            // A single session may serve several outputs. Count each interruption
            // once and invalidate queued samples even if Core Audio stops pulling.
            interruption_observer = [[NSNotificationCenter defaultCenter]
                addObserverForName:AVAudioSessionInterruptionNotification object:session queue:nil
                usingBlock:^(NSNotification *notification) {
                    NSNumber *type = notification.userInfo[AVAudioSessionInterruptionTypeKey];
                    if (type && type.unsignedIntegerValue == AVAudioSessionInterruptionTypeBegan)
                        atomic_fetch_add_explicit(&audio_interruptions, 1, memory_order_release);
                }];
            route_observer = [[NSNotificationCenter defaultCenter]
                addObserverForName:AVAudioSessionRouteChangeNotification object:session queue:nil
                usingBlock:^(NSNotification *notification) {
                    @autoreleasepool {
                        if (output_was_removed(session, notification))
                            atomic_fetch_add_explicit(&audio_interruptions, 1, memory_order_release);
                    }
                }];
        }
        pthread_mutex_unlock(&route_observer_lock);
    }
}

static void unwatch_output_route(void) {
    pthread_mutex_lock(&route_observer_lock);
    if (--route_observer_users == 0) {
        [[NSNotificationCenter defaultCenter] removeObserver:route_observer];
        [[NSNotificationCenter defaultCenter] removeObserver:interruption_observer];
        route_observer = nil;
        interruption_observer = nil;
    }
    pthread_mutex_unlock(&route_observer_lock);
}

static ma_result open_effect_device(ma_device *device, const ma_device_config *config) {
    ma_backend backend = ma_backend_coreaudio;
    ma_context_config context = ma_context_config_init();
    // An embedded XRack view may share audio with its host. Keep the host's category
    // and leave the session active when a short-lived effect releases its device.
    context.coreaudio.sessionCategory = ma_ios_session_category_none;
    context.coreaudio.noAudioSessionDeactivate = MA_TRUE;
    ma_result result = ma_device_init_ex(&backend, 1, &context, config, device);
    if (result != MA_SUCCESS)
        return result;
    result = ma_device_start(device);
    if (result != MA_SUCCESS)
        ma_device_uninit(device);
    return result;
}

int xr_audio_resume(XrackAudioDevice *audio) {
    if (ma_device_is_started(&audio->device))
        return MA_SUCCESS;
    if (!audio->fixture) {
        @autoreleasepool {
            if (![[AVAudioSession sharedInstance] setActive:YES error:NULL])
                return MA_ERROR;
        }
    }
    return ma_device_start(&audio->device);
}
#endif

static XrackAudioDevice *audio_open(xr_audio_render render, void *user, bool effect) {
    XrackAudioDevice *audio = calloc(1, sizeof(*audio));
    if (!audio)
        return NULL;
    audio->render = render;
    audio->user = user;
    ma_device_config config = ma_device_config_init(ma_device_type_playback);
    config.playback.format = ma_format_f32;
    config.playback.channels = 2;
    config.sampleRate = 48000;
    config.periodSizeInMilliseconds = 10;
    config.dataCallback = output;
#if defined(XRACK_MOBILE_VOICE) && !defined(MA_APPLE_MOBILE)
    config.notificationCallback = output_notification;
#endif
    config.pUserData = audio;
    audio->fixture = test_audio_device();
    ma_result result;
#if defined(MA_APPLE_MOBILE) && defined(XRACK_MOBILE_VOICE)
    watch_output_route();
    audio->host_session = effect && !audio->fixture;
    if (audio->host_session)
        result = open_effect_device(&audio->device, &config);
    else
#else
    (void)effect;
#endif
        result = open_device(&audio->device, &config, audio->fixture);
    if (result != MA_SUCCESS) {
#if defined(MA_APPLE_MOBILE) && defined(XRACK_MOBILE_VOICE)
        unwatch_output_route();
#endif
        free(audio);
        return NULL;
    }
    return audio;
}

XrackAudioDevice *xr_audio_open(xr_audio_render render, void *user) {
    return audio_open(render, user, false);
}

XrackAudioDevice *xr_sound_audio_open(xr_audio_render render, void *user) {
    return audio_open(render, user, true);
}

void xr_audio_close(XrackAudioDevice *audio) {
    close_device(&audio->device, audio->fixture || audio->host_session);
#if defined(MA_APPLE_MOBILE) && defined(XRACK_MOBILE_VOICE)
    unwatch_output_route();
#endif
    free(audio);
}

#ifdef XRACK_MOBILE_VOICE
struct XrackWavReader {
    ma_decoder decoder;
};

XrackWavReader *xr_audio_wav_open(const void *path, int *error) {
    XrackWavReader *reader = malloc(sizeof(*reader));
    if (reader == NULL) {
        *error = MA_OUT_OF_MEMORY;
        return NULL;
    }
    ma_decoder_config config = ma_decoder_config_init(ma_format_f32, 2, XRACK_VOICE_RATE);
    config.encodingFormat = ma_encoding_format_wav;
#ifdef _WIN32
    *error = ma_decoder_init_file_w((const wchar_t *)path, &config, &reader->decoder);
#else
    *error = ma_decoder_init_file((const char *)path, &config, &reader->decoder);
#endif
    if (*error != MA_SUCCESS) {
        free(reader);
        return NULL;
    }
    return reader;
}

int xr_audio_wav_read(XrackWavReader *reader, float *output, uint64_t capacity, uint64_t *frames) {
    ma_uint64 read = 0;
    ma_result result = ma_decoder_read_pcm_frames(&reader->decoder, output, capacity, &read);
    *frames = read;
    return result == MA_AT_END ? MA_SUCCESS : result;
}

void xr_audio_wav_close(XrackWavReader *reader) {
    ma_decoder_uninit(&reader->decoder);
    free(reader);
}

enum { INPUT_PACKETS = 4 };

typedef struct {
    uint64_t sequence;
    float samples[XRACK_VOICE_SAMPLES];
} VoicePacket;

struct XrackVoiceInput {
    ma_device device;
    _Atomic uint32_t write_index;
    _Atomic uint32_t read_index;
    _Atomic bool interrupted;
    bool fixture;
    VoicePacket building;
    size_t filled;
    VoicePacket packets[INPUT_PACKETS];
};

static void input(ma_device *device, void *output_buffer, const void *input_buffer, ma_uint32 frames) {
    (void)output_buffer;
    XrackVoiceInput *capture = device->pUserData;
    const float *samples = input_buffer;
    if (!samples || atomic_load_explicit(&capture->interrupted, memory_order_relaxed))
        return;
    while (frames) {
        size_t count = XRACK_VOICE_SAMPLES - capture->filled;
        if (count > frames)
            count = frames;
        memcpy(capture->building.samples + capture->filled, samples, count * sizeof(float));
        capture->filled += count;
        samples += count;
        frames -= (ma_uint32)count;
        if (capture->filled == XRACK_VOICE_SAMPLES) {
            uint32_t write = atomic_load_explicit(&capture->write_index, memory_order_relaxed);
            uint32_t read = atomic_load_explicit(&capture->read_index, memory_order_acquire);
            if (write - read < INPUT_PACKETS) {
                capture->packets[write % INPUT_PACKETS] = capture->building;
                atomic_store_explicit(&capture->write_index, write + 1, memory_order_release);
            }
            // Preserve the gap when the consumer cannot keep up. The callback never waits.
            capture->building.sequence++;
            capture->filled = 0;
        }
    }
}

static void input_notification(const ma_device_notification *notification) {
    XrackVoiceInput *capture = notification->pDevice->pUserData;
    if (notification->type == ma_device_notification_type_stopped ||
        notification->type == ma_device_notification_type_interruption_began) {
        atomic_store_explicit(&capture->interrupted, true, memory_order_release);
    }
}

XrackVoiceInput *xr_voice_input_open(int fixture, int *error) {
    const bool use_fixture = fixture != 0 || test_audio_device();
#ifdef MA_APPLE_MOBILE
    if (!use_fixture) {
        @autoreleasepool {
            if ([AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeAudio] !=
                AVAuthorizationStatusAuthorized) {
                *error = MA_ACCESS_DENIED;
                return NULL;
            }
        }
    }
#endif
    XrackVoiceInput *capture = calloc(1, sizeof(*capture));
    if (!capture) {
        *error = MA_OUT_OF_MEMORY;
        return NULL;
    }
    atomic_init(&capture->write_index, 0);
    atomic_init(&capture->read_index, 0);
    atomic_init(&capture->interrupted, false);
    capture->fixture = use_fixture;
    ma_device_config config = ma_device_config_init(ma_device_type_capture);
    config.capture.format = ma_format_f32;
    config.capture.channels = 1;
    config.sampleRate = XRACK_VOICE_RATE;
    config.periodSizeInMilliseconds = 10;
    config.dataCallback = input;
    config.notificationCallback = input_notification;
    config.pUserData = capture;

    ma_result result = open_device(&capture->device, &config, capture->fixture);
    if (result != MA_SUCCESS) {
        free(capture);
        *error = result;
        return NULL;
    }
    return capture;
}

int xr_voice_input_read(XrackVoiceInput *capture, uint64_t *sequence, float *samples) {
    if (atomic_load_explicit(&capture->interrupted, memory_order_acquire))
        return -1;
    uint32_t read = atomic_load_explicit(&capture->read_index, memory_order_relaxed);
    uint32_t write = atomic_load_explicit(&capture->write_index, memory_order_acquire);
    if (read == write)
        return 0;
    const VoicePacket *packet = &capture->packets[read % INPUT_PACKETS];
    *sequence = packet->sequence;
    memcpy(samples, packet->samples, sizeof(packet->samples));
    atomic_store_explicit(&capture->read_index, read + 1, memory_order_release);
    return 1;
}

const char *xr_voice_input_error(int error) {
    return ma_result_description(error);
}

void xr_voice_input_close(XrackVoiceInput *capture) {
    close_device(&capture->device, capture->fixture);
    free(capture);
}
#endif
