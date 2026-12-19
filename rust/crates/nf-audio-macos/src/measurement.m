// Core Audio duplex measurement backend.
//
// The realtime IOProc only copies samples between Core Audio buffers and a
// preallocated scratch block, writes the playback timeline, and calls a Rust
// sink. It does not allocate, lock, log or call Objective-C.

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

typedef struct {
    const char *output_uid;
    const char *input_uid;
    uint32_t output_channel;
    const uint16_t *route_channels;
    uint32_t route_count;
    uint32_t input_channel;
    int32_t loopback_channel;
    double sample_rate;
    const float *playback;
    uint32_t total_frames;
    uint32_t record_channels;
} NFMeasureRequest;

typedef void (*NFMeasureSinkFn)(void *ctx, const float *frames, uint32_t frame_count);

static AudioObjectID g_aggregate = kAudioObjectUnknown;
static AudioDeviceIOProcID g_proc = NULL;
static NFMeasureSinkFn g_sink = NULL;
static void *g_sink_ctx = NULL;
static const float *g_playback = NULL;
static uint32_t g_total_frames = 0;
static uint32_t g_play_pos = 0;
static uint32_t g_record_channels = 1;
static uint32_t g_input_channel = 0;
static int32_t g_loopback_channel = -1;
static bool g_output_route[1024];
static uint32_t g_max_frames = 0;
static float *g_scratch = NULL;
static atomic_bool g_running = false;
static atomic_uint g_frames_seen = 0;
static atomic_bool g_overrun = false;

static void cleanup(void) {
    atomic_store(&g_running, false);
    if (g_aggregate != kAudioObjectUnknown) {
        if (g_proc) {
            AudioDeviceStop(g_aggregate, g_proc);
            AudioDeviceDestroyIOProcID(g_aggregate, g_proc);
            g_proc = NULL;
        }
        AudioHardwareDestroyAggregateDevice(g_aggregate);
        g_aggregate = kAudioObjectUnknown;
    }
    free(g_scratch);
    g_scratch = NULL;
    g_sink = NULL;
    g_sink_ctx = NULL;
    g_playback = NULL;
    g_total_frames = 0;
    g_play_pos = 0;
    g_max_frames = 0;
    atomic_store(&g_frames_seen, 0);
    atomic_store(&g_overrun, false);
}

static OSStatus measure_io_proc(AudioObjectID device,
                                const AudioTimeStamp *now,
                                const AudioBufferList *input_data,
                                const AudioTimeStamp *input_time,
                                AudioBufferList *output_data,
                                const AudioTimeStamp *output_time,
                                void *client_data) {
    (void)device; (void)now; (void)input_time; (void)output_time; (void)client_data;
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

    // Fast path while not running or if the callback is already stopped.
    if (!atomic_load(&g_running) || !g_playback || output_frames == 0) {
        for (UInt32 b = 0; b < output_data->mNumberBuffers; b++) {
            AudioBuffer *buffer = &output_data->mBuffers[b];
            if (buffer->mData && buffer->mDataByteSize) {
                memset(buffer->mData, 0, buffer->mDataByteSize);
            }
        }
        return noErr;
    }

    uint32_t play_pos = g_play_pos;
    uint32_t channels_base = 0;
    for (UInt32 b = 0; b < output_data->mNumberBuffers; b++) {
        AudioBuffer *buffer = &output_data->mBuffers[b];
        uint32_t channels = buffer->mNumberChannels;
        if (channels == 0) continue;
        if (!buffer->mData) {
            channels_base += channels;
            continue;
        }
        nf_measure_render_output(g_playback, g_total_frames, play_pos, buffer->mData,
                                 output_frames, channels, channels_base, (const uint8_t *)g_output_route);
        channels_base += channels;
    }
    play_pos += output_frames;
    g_play_pos = play_pos;

    if (!input_data || input_data->mNumberBuffers == 0 || !g_sink) {
        return noErr;
    }

    uint32_t input_frames = output_frames;
    for (UInt32 b = 0; b < input_data->mNumberBuffers; b++) {
        const AudioBuffer *buffer = &input_data->mBuffers[b];
        if (!buffer->mData || buffer->mNumberChannels == 0) continue;
        uint32_t frames = buffer->mDataByteSize /
                          (buffer->mNumberChannels * (UInt32)sizeof(float));
        if (frames < input_frames) input_frames = frames;
    }
    if (input_frames == 0) return noErr;
    if (input_frames > g_max_frames) {
        atomic_store(&g_overrun, true);
        return noErr;
    }

    uint32_t selected_channels = 0;
    uint32_t input_base = 0;
    for (UInt32 b = 0; b < input_data->mNumberBuffers; b++) {
        const AudioBuffer *buffer = &input_data->mBuffers[b];
        uint32_t channels = buffer->mNumberChannels;
        if (channels == 0) continue;
        if (!buffer->mData) {
            input_base += channels;
            continue;
        }
        const float *samples = (const float *)buffer->mData;
        for (uint32_t c = 0; c < channels; c++) {
            uint32_t global_channel = input_base + c;
            int destination = -1;
            if (global_channel == g_input_channel) destination = 0;
            else if (g_loopback_channel >= 0 &&
                     global_channel == (uint32_t)g_loopback_channel) destination = 1;
            if (destination >= 0 && (uint32_t)destination < g_record_channels) {
                for (uint32_t i = 0; i < input_frames; i++) {
                    g_scratch[(size_t)i * g_record_channels + destination] =
                        samples[(size_t)i * channels + c];
                }
                selected_channels++;
            }
        }
        input_base += channels;
    }
    if (selected_channels == 0) return noErr;

    atomic_fetch_add(&g_frames_seen, input_frames);
    g_sink(g_sink_ctx, g_scratch, input_frames);
    return noErr;
}

int nf_measure_start(const NFMeasureRequest *request, NFMeasureSinkFn sink, void *sink_ctx,
                     char *err, size_t err_len) {
    if (!request || !request->output_uid || !request->input_uid || !request->playback ||
        request->total_frames == 0 || !sink) {
        nf_measure_set_error(err, err_len, "invalid measurement request");
        return -1;
    }
    if (atomic_load(&g_running)) {
        nf_measure_set_error(err, err_len, "a measurement capture is already running");
        return -2;
    }
    atomic_store(&g_overrun, false);
    atomic_store(&g_frames_seen, 0);

    @autoreleasepool {
        if (nf_measure_permission_status() != 3) {
            nf_measure_set_error(err, err_len, "microphone permission is not granted");
            return -3;
        }

        NSString *output_uid = [NSString stringWithUTF8String:request->output_uid];
        NSString *input_uid = [NSString stringWithUTF8String:request->input_uid];
        if (!output_uid || !input_uid) {
            nf_measure_set_error(err, err_len, "invalid device UID");
            return -4;
        }

        AudioObjectID output = kAudioObjectUnknown;
        AudioObjectID input = kAudioObjectUnknown;
        if (nf_measure_device_for_uid(output_uid, &output) != noErr || output == kAudioObjectUnknown) {
            nf_measure_set_error(err, err_len, "output device not found");
            return -5;
        }
        if (nf_measure_device_for_uid(input_uid, &input) != noErr || input == kAudioObjectUnknown) {
            nf_measure_set_error(err, err_len, "input device not found");
            return -6;
        }

        uint32_t input_channels = 0;
        uint32_t output_channels = 0;
        if (nf_measure_get_channel_count(input, kAudioObjectPropertyScopeInput, &input_channels) != noErr ||
            input_channels == 0) {
            nf_measure_set_error(err, err_len, "input device has no input channels");
            return -7;
        }
        if (nf_measure_get_channel_count(output, kAudioObjectPropertyScopeOutput, &output_channels) != noErr ||
            output_channels == 0) {
            nf_measure_set_error(err, err_len, "output device has no output channels");
            return -8;
        }
        bool same_device = output == input;
        uint32_t aggregate_input_channels = input_channels;
        if (request->input_channel >= aggregate_input_channels) {
            nf_measure_set_error(err, err_len, "input channel is out of range");
            return -9;
        }
        if (request->loopback_channel >= 0 &&
            (uint32_t)request->loopback_channel >= aggregate_input_channels) {
            nf_measure_set_error(err, err_len, "loopback channel is out of range");
            return -10;
        }
        if (!request->route_channels || request->route_count == 0) {
            nf_measure_set_error(err, err_len, "output route is empty");
            return -11;
        }
        bool route[1024] = {false};
        for (uint32_t i = 0; i < request->route_count; i++) {
            uint32_t channel = request->route_channels[i];
            if (channel >= output_channels || channel >= 1024) {
                nf_measure_set_error(err, err_len, "output route channel is out of range for device");
                return -11;
            }
            route[channel] = true;
        }
        if (request->record_channels != 1 && request->record_channels != 2) {
            nf_measure_set_error(err, err_len, "record channel count must be one or two");
            return -12;
        }

        NSString *aggregate_uid =
            [NSString stringWithFormat:@"com.neutrafi.measure.%@", [[NSUUID UUID] UUIDString]];
        NSMutableDictionary *subdevice = [@{
            @kAudioSubDeviceUIDKey : input_uid,
            @kAudioSubDeviceInputChannelsKey : @(input_channels),
            @kAudioSubDeviceOutputChannelsKey : @0,
        } mutableCopy];
        if (!same_device) {
            subdevice[@kAudioSubDeviceDriftCompensationKey] = @YES;
            subdevice[@kAudioSubDeviceDriftCompensationQualityKey] =
                @(kAudioAggregateDriftCompensationHighQuality);
        }

        NSDictionary *output_subdevice = @{
            @kAudioSubDeviceUIDKey : output_uid,
            @kAudioSubDeviceInputChannelsKey : @0,
            @kAudioSubDeviceOutputChannelsKey : @(output_channels),
        };
        NSArray *subdevices = same_device
                                  ? @[ @{
                                        @kAudioSubDeviceUIDKey : output_uid,
                                        @kAudioSubDeviceInputChannelsKey : @(input_channels),
                                        @kAudioSubDeviceOutputChannelsKey : @(output_channels),
                                    } ]
                                  : @[ output_subdevice, subdevice ];
        NSDictionary *description = @{
            @kAudioAggregateDeviceNameKey : @"Neutrafi Measurement",
            @kAudioAggregateDeviceUIDKey : aggregate_uid,
            @kAudioAggregateDeviceIsPrivateKey : @YES,
            @kAudioAggregateDeviceIsStackedKey : @NO,
            @kAudioAggregateDeviceMainSubDeviceKey : output_uid,
            @kAudioAggregateDeviceSubDeviceListKey : subdevices,
        };

        AudioObjectID aggregate = kAudioObjectUnknown;
        OSStatus status =
            AudioHardwareCreateAggregateDevice((__bridge CFDictionaryRef)description, &aggregate);
        if (status != noErr || aggregate == kAudioObjectUnknown) {
            cleanup();
            nf_measure_set_error(err, err_len, "cannot create measurement aggregate device");
            return -13;
        }
        g_aggregate = aggregate;

        nf_measure_set_nominal_rate(aggregate, request->sample_rate);
        if (!nf_measure_wait_for_rate(aggregate, request->sample_rate)) {
            cleanup();
            nf_measure_set_error(err, err_len, "measurement aggregate did not reach the requested rate");
            return -14;
        }

        UInt32 buffer_frames = nf_measure_buffer_frame_size(aggregate);
        if (buffer_frames == 0 || buffer_frames > NF_MEASURE_MAX_FRAMES) {
            cleanup();
            nf_measure_set_error(err, err_len, "unsupported aggregate buffer size");
            return -15;
        }
        g_max_frames = buffer_frames;
        g_scratch = (float *)calloc((size_t)buffer_frames * request->record_channels,
                                    sizeof(float));
        if (!g_scratch) {
            cleanup();
            nf_measure_set_error(err, err_len, "out of memory");
            return -16;
        }

        g_playback = request->playback;
        g_total_frames = request->total_frames;
        g_play_pos = 0;
        g_record_channels = request->record_channels;
        g_input_channel = request->input_channel;
        g_loopback_channel = request->loopback_channel;
        memcpy(g_output_route, route, sizeof(route));
        g_sink = sink;
        g_sink_ctx = sink_ctx;

        status = AudioDeviceCreateIOProcID(aggregate, measure_io_proc, NULL, &g_proc);
        if (status != noErr || !g_proc) {
            cleanup();
            nf_measure_set_error(err, err_len, "cannot create measurement IOProc");
            return -17;
        }

        atomic_store(&g_running, true);
        status = AudioDeviceStart(aggregate, g_proc);
        if (status != noErr) {
            atomic_store(&g_running, false);
            cleanup();
            nf_measure_set_error(err, err_len, "cannot start measurement IOProc");
            return -18;
        }
    }
    return 0;
}

void nf_measure_stop(void) {
    @autoreleasepool {
        cleanup();
    }
}

bool nf_measure_is_running(void) {
    return atomic_load(&g_running);
}

uint32_t nf_measure_frames_seen(void) {
    return atomic_load(&g_frames_seen);
}

bool nf_measure_overran(void) {
    return atomic_load(&g_overrun);
}
