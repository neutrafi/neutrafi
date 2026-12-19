#import <Foundation/Foundation.h>
#import <AVFoundation/AVFoundation.h>
#import <CoreAudio/CoreAudio.h>
#import <CoreAudio/AudioHardware.h>
#include <stdatomic.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <mach/mach_time.h>

#include "measurement_private.h"

// ---------------------------------------------------------------------------
// Output-only survey sweep playback
// ---------------------------------------------------------------------------

typedef struct {
    const char *output_uid;
    uint32_t output_channel;
    const uint16_t *route_channels;
    uint32_t route_count;
    double sample_rate;
    const float *playback;
    uint32_t total_frames;
    const float *second_playback;
    uint32_t second_channel;
    uint32_t looping;
} NFPlaybackRequest;

static AudioObjectID g_play_device = kAudioObjectUnknown;
static AudioDeviceIOProcID g_play_proc = NULL;
static const float *g_play_playback = NULL;
static uint32_t g_play_total_frames = 0;
static uint32_t g_playback_pos = 0;
static bool g_play_output_route[1024];
static const float *g_play_second = NULL;
static uint32_t g_play_second_channel = UINT32_MAX;
static bool g_play_looping = false;
static atomic_bool g_play_running = false;
static atomic_bool g_play_started = false;
static atomic_ullong g_play_start_host_time = 0;
static atomic_uint g_play_frames_played = 0;

static void playback_cleanup(void) {
    atomic_store(&g_play_running, false);
    if (g_play_device != kAudioObjectUnknown) {
        if (g_play_proc) {
            AudioDeviceStop(g_play_device, g_play_proc);
            AudioDeviceDestroyIOProcID(g_play_device, g_play_proc);
            g_play_proc = NULL;
        }
        g_play_device = kAudioObjectUnknown;
    }
    g_play_playback = NULL;
    g_play_total_frames = 0;
    g_playback_pos = 0;
    g_play_second = NULL;
    g_play_second_channel = UINT32_MAX;
    g_play_looping = false;
    memset(g_play_output_route, 0, sizeof(g_play_output_route));
    atomic_store(&g_play_started, false);
    atomic_store(&g_play_start_host_time, 0);
    atomic_store(&g_play_frames_played, 0);
}

static OSStatus playback_io_proc(AudioObjectID device,
                                 const AudioTimeStamp *now,
                                 const AudioBufferList *input_data,
                                 const AudioTimeStamp *input_time,
                                 AudioBufferList *output_data,
                                 const AudioTimeStamp *output_time,
                                 void *client_data) {
    (void)device; (void)now; (void)input_data; (void)input_time; (void)client_data;
    if (!output_data) return noErr;

    uint32_t output_frames = UINT32_MAX;
    for (UInt32 b = 0; b < output_data->mNumberBuffers; b++) {
        AudioBuffer *buffer = &output_data->mBuffers[b];
        if (buffer->mData && buffer->mDataByteSize && buffer->mNumberChannels) {
            uint32_t frames = buffer->mDataByteSize /
                              (buffer->mNumberChannels * (UInt32)sizeof(float));
            if (frames < output_frames) output_frames = frames;
        }
    }
    if (output_frames == UINT32_MAX) output_frames = 0;

    if (!atomic_load(&g_play_running) || !g_play_playback || output_frames == 0) {
        for (UInt32 b = 0; b < output_data->mNumberBuffers; b++) {
            AudioBuffer *buffer = &output_data->mBuffers[b];
            if (buffer->mData && buffer->mDataByteSize) {
                memset(buffer->mData, 0, buffer->mDataByteSize);
            }
        }
        return noErr;
    }

    if (!atomic_load(&g_play_started)) {
        uint64_t host_time = (output_time && output_time->mHostTime != 0)
                                 ? output_time->mHostTime
                                 : mach_absolute_time();
        atomic_store(&g_play_start_host_time, host_time);
        atomic_store(&g_play_started, true);
    }

    uint32_t play_pos = g_playback_pos;
    uint32_t channels_base = 0;
    for (UInt32 b = 0; b < output_data->mNumberBuffers; b++) {
        AudioBuffer *buffer = &output_data->mBuffers[b];
        uint32_t channels = buffer->mNumberChannels;
        if (channels == 0) continue;
        if (!buffer->mData) {
            channels_base += channels;
            continue;
        }
        if (g_play_looping) {
            NfMeasureLoopArgs loop_args = {
                .playback = g_play_playback,
                .second = g_play_second,
                .total_frames = g_play_total_frames,
                .position = play_pos,
                .output = buffer->mData,
                .frames = output_frames,
                .channels = channels,
                .base = channels_base,
                .mask = (const uint8_t *)g_play_output_route,
                .second_channel = g_play_second_channel,
            };
            nf_measure_render_loop(&loop_args);
        } else {
            nf_measure_render_output(g_play_playback, g_play_total_frames, play_pos, buffer->mData,
                                     output_frames, channels, channels_base, (const uint8_t *)g_play_output_route);
        }
        channels_base += channels;
    }
    play_pos += output_frames;
    if (g_play_looping) {
        // A loop plays until stopped; total_frames is one period.
        play_pos %= g_play_total_frames;
    }
    g_playback_pos = play_pos;
    atomic_fetch_add(&g_play_frames_played, output_frames);
    if (!g_play_looping && play_pos >= g_play_total_frames) {
        atomic_store(&g_play_running, false);
    }
    return noErr;
}

int nf_playback_start(const NFPlaybackRequest *request, char *err, size_t err_len) {
    if (!request || !request->output_uid || !request->playback ||
        request->total_frames == 0) {
        nf_measure_set_error(err, err_len, "invalid playback request");
        return -1;
    }
    if (atomic_load(&g_play_running)) {
        nf_measure_set_error(err, err_len, "sweep playback is already running");
        return -2;
    }
    atomic_store(&g_play_started, false);
    atomic_store(&g_play_start_host_time, 0);
    atomic_store(&g_play_frames_played, 0);

    @autoreleasepool {
        NSString *output_uid = [NSString stringWithUTF8String:request->output_uid];
        if (!output_uid) {
            nf_measure_set_error(err, err_len, "invalid output device UID");
            return -3;
        }
        AudioObjectID output = kAudioObjectUnknown;
        if (nf_measure_device_for_uid(output_uid, &output) != noErr || output == kAudioObjectUnknown) {
            nf_measure_set_error(err, err_len, "output device not found");
            return -4;
        }
        uint32_t output_channels = 0;
        if (nf_measure_get_channel_count(output, kAudioObjectPropertyScopeOutput, &output_channels) != noErr ||
            output_channels == 0) {
            nf_measure_set_error(err, err_len, "output device has no output channels");
            return -5;
        }
        if (!request->route_channels || request->route_count == 0) {
            nf_measure_set_error(err, err_len, "output route is empty");
            return -6;
        }
        bool route[1024] = {false};
        for (uint32_t i = 0; i < request->route_count; i++) {
            uint32_t channel = request->route_channels[i];
            if (channel >= output_channels || channel >= 1024) {
                nf_measure_set_error(err, err_len, "output route channel is out of range for device");
                return -6;
            }
            route[channel] = true;
        }
        if (request->second_playback && request->second_channel >= output_channels) {
            nf_measure_set_error(err, err_len, "second output channel is out of range for device");
            return -6;
        }
        nf_measure_set_nominal_rate(output, request->sample_rate);
        if (!nf_measure_wait_for_rate(output, request->sample_rate)) {
            nf_measure_set_error(err, err_len, "output device did not reach the requested rate");
            return -7;
        }

        g_play_device = output;
        g_play_playback = request->playback;
        g_play_total_frames = request->total_frames;
        g_playback_pos = 0;
        memcpy(g_play_output_route, route, sizeof(route));
        g_play_second = request->second_playback;
        g_play_second_channel = request->second_playback ? request->second_channel : UINT32_MAX;
        g_play_looping = request->looping != 0;

        OSStatus status = AudioDeviceCreateIOProcID(output, playback_io_proc, NULL, &g_play_proc);
        if (status != noErr || !g_play_proc) {
            playback_cleanup();
            nf_measure_set_error(err, err_len, "cannot create playback IOProc");
            return -8;
        }
        atomic_store(&g_play_running, true);
        status = AudioDeviceStart(output, g_play_proc);
        if (status != noErr) {
            playback_cleanup();
            nf_measure_set_error(err, err_len, "cannot start playback IOProc");
            return -9;
        }
    }
    return 0;
}

uint64_t nf_playback_start_host_time_ns(void) {
    uint64_t host_time = atomic_load(&g_play_start_host_time);
    if (host_time == 0) return 0;
    return (uint64_t)AudioConvertHostTimeToNanos(host_time);
}

uint32_t nf_playback_frames_played(void) {
    return atomic_load(&g_play_frames_played);
}

bool nf_playback_is_running(void) {
    return atomic_load(&g_play_running);
}

void nf_playback_stop(void) {
    @autoreleasepool {
        playback_cleanup();
    }
}
