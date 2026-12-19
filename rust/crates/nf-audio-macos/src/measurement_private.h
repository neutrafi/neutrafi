// Declarations shared by the room-measurement sources (measurement.m,
// measurement_devices.m and measurement_playback.m).
#pragma once

#import <Foundation/Foundation.h>
#import <CoreAudio/CoreAudio.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#define NF_MEASURE_UID_MAX 256
#define NF_MEASURE_NAME_MAX 256
#define NF_MEASURE_RATE_MAX 16
#define NF_MEASURE_MAX_FRAMES 8192

typedef struct {
    char uid[NF_MEASURE_UID_MAX];
    char name[NF_MEASURE_NAME_MAX];
    uint32_t input_channels;
    uint32_t output_channels;
    uint32_t transport;
    double nominal_sample_rate;
    double sample_rates[NF_MEASURE_RATE_MAX];
    uint32_t sample_rate_count;
    bool is_default_input;
} NFMeasureDeviceInfo;

extern void nf_measure_render_output(const float *, uint32_t, uint32_t, float *, uint32_t, uint32_t, uint32_t, const uint8_t *);
// Mirrors `MeasureLoopArgs` in measurement/render.rs: same field order, same
// widths. Built on the caller's stack for each call; the Rust side does not keep it.
typedef struct {
    const float *playback;
    const float *second;
    uint32_t total_frames;
    uint32_t position;
    float *output;
    uint32_t frames;
    uint32_t channels;
    uint32_t base;
    const uint8_t *mask;
    uint32_t second_channel;
} NfMeasureLoopArgs;

extern void nf_measure_render_loop(const NfMeasureLoopArgs *args);

void nf_measure_set_error(char *err, size_t err_len, const char *message);
OSStatus nf_measure_get_channel_count(AudioObjectID device, AudioObjectPropertyScope scope, uint32_t *channels);
OSStatus nf_measure_device_for_uid(NSString *uid, AudioObjectID *device);
OSStatus nf_measure_set_nominal_rate(AudioObjectID device, double rate);
bool nf_measure_wait_for_rate(AudioObjectID device, double expected);
uint32_t nf_measure_buffer_frame_size(AudioObjectID device);
int nf_measure_permission_status(void);
