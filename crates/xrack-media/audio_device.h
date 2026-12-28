#ifndef XRACK_MEDIA_AUDIO_DEVICE_H
#define XRACK_MEDIA_AUDIO_DEVICE_H

#include <stddef.h>
#include <stdint.h>

typedef void (*xr_audio_render)(void *, float *, unsigned int, unsigned int);
typedef struct XrackAudioDevice XrackAudioDevice;
XrackAudioDevice *xr_audio_open(xr_audio_render render, void *user);
XrackAudioDevice *xr_sound_audio_open(xr_audio_render render, void *user);
void xr_audio_close(XrackAudioDevice *audio);
uint32_t xr_audio_interruption_generation(void);
int xr_audio_resume(XrackAudioDevice *audio);

// Local WAV reader. Paths are native wide strings on Windows and byte
// strings elsewhere. Reads emit interleaved stereo f32 at 48 kHz.
typedef struct XrackWavReader XrackWavReader;
XrackWavReader *xr_audio_wav_open(const void *path, int *error);
int xr_audio_wav_read(XrackWavReader *reader, float *output, uint64_t capacity, uint64_t *frames);
void xr_audio_wav_close(XrackWavReader *reader);

#define XRACK_VOICE_RATE 48000
#define XRACK_VOICE_SAMPLES 480

typedef struct XrackVoiceInput XrackVoiceInput;

// The fixture uses miniaudio's null device and never opens a microphone.
XrackVoiceInput *xr_voice_input_open(int fixture, int *error);
// Writes one complete packet (1), reports no data (0), or reports interruption (-1).
int xr_voice_input_read(XrackVoiceInput *capture, uint64_t *sequence, float *samples);
const char *xr_voice_input_error(int error);
void xr_voice_input_close(XrackVoiceInput *capture);

#endif
