// Per-application taps for the live aggregate (see app_taps.m).
#pragma once

#import <Foundation/Foundation.h>
#import <CoreAudio/CoreAudio.h>
#include <stdbool.h>
#include <stdint.h>

#define NF_MAX_APP_TAPS 64

typedef struct {
    uint32_t channels;
    uint32_t float32;
    double sample_rate;
} NFInputStream;

// Rust layout hook: publishes the tap layout before the first callback, or
// unpublishes it when streams is NULL. Returns 0 when accepted.
typedef int (*NFAppLayoutFn)(const NFInputStream *streams, uint32_t count,
                             uint32_t device_streams, uint32_t app_taps, double sample_rate);
// Rust realtime mixer: sums the main tap and every app pair into `mixed`
// (interleaved stereo) and returns the frame count, 0 for silence.
typedef uint32_t (*NFAppMixFn)(void *ctx, const AudioBufferList *input, float *mixed,
                               uint32_t max_frames);

// Stage the process objects of each app for the next pipeline. `lengths[i]`
// objects of `objects` belong to app i. A zero count clears the plan.
void nf_live_set_app_taps(const uint32_t *objects, const uint32_t *lengths, uint32_t count,
                          NFAppLayoutFn layout, NFAppMixFn mix);
void nf_app_taps_clear_plan(void);
// Create one private stereo tap per staged app and append its aggregate entry.
int nf_app_taps_create(NSMutableArray *tap_list, char *err, size_t err_len);
// Input stream count of the output device itself; 0 on success.
int nf_device_input_stream_count(AudioObjectID device, uint32_t *out);
// Wait for the aggregate input layout and publish it; no-op without app taps.
int nf_app_taps_publish(AudioObjectID aggregate, AudioObjectID output, double sample_rate,
                        char *err, size_t err_len);
// Destroy the app taps (after the aggregate) and unpublish the layout.
void nf_app_taps_destroy(void);
// The mixer for the IOProc, or NULL when no app layout is engaged.
NFAppMixFn nf_app_taps_mixer(void);
