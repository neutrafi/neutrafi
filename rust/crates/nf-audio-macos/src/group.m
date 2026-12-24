// Experimental group playback shim: one private aggregate with every group
// destination device plus a global process tap, and one IOProc.
//
// This file only talks to Core Audio. Validation, channel mapping, gains and
// the realtime render live in group.rs; the IOProc hands the raw buffer lists
// straight to Rust. State is separate from live.m so the single-output path is
// untouched; nf-audio-macos keeps the two engines mutually exclusive.

#import <Foundation/Foundation.h>
#import <CoreAudio/CoreAudio.h>
#import <CoreAudio/AudioHardware.h>
#import <CoreAudio/CATapDescription.h>
#import <CoreAudio/AudioHardwareTapping.h>
#include <math.h>
#include <stdatomic.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include "aggregate.h"

// Overload counting, shared with live.m.
extern void nf_dropout_watch_device(AudioObjectID device);
extern void nf_dropout_unwatch_device(AudioObjectID device);

#define NF_GROUP_MAX_STREAMS 64

typedef void (*NFGroupRenderFn)(void *ctx, const AudioBufferList *input, AudioBufferList *output);

typedef struct {
    uint32_t alive;
    uint32_t output_channels;
    uint32_t input_channels;
    double nominal_rate;
} NFGroupDevice;

typedef struct {
    uint32_t channels;
    uint32_t float32;
    double sample_rate;
} NFGroupStream;

typedef struct {
    double sample_rate;
    uint32_t buffer_frames;
    uint32_t output_count;
    uint32_t input_count;
    NFGroupStream tap;
    NFGroupStream outputs[NF_GROUP_MAX_STREAMS];
    NFGroupStream inputs[NF_GROUP_MAX_STREAMS];
} NFGroupLayout;

static AudioObjectID g_tap = kAudioObjectUnknown;
static AudioObjectID g_aggregate = kAudioObjectUnknown;
// The device of the first destination, the clock master.
static AudioObjectID g_main = kAudioObjectUnknown;
static AudioDeviceIOProcID g_proc = NULL;
static NFGroupRenderFn g_render = NULL;
static void *g_ctx = NULL;
static atomic_bool g_running = false;
static atomic_bool g_called = false;

static void set_error(char *err, size_t err_len, const char *message) {
    if (err && err_len > 0) {
        snprintf(err, err_len, "%s", message);
    }
}

static AudioObjectPropertyAddress global_address(AudioObjectPropertySelector selector) {
    AudioObjectPropertyAddress address = {
        selector, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain
    };
    return address;
}

static AudioObjectID device_for_uid(const char *uid) {
    NSString *string = [NSString stringWithUTF8String:uid];
    if (!string) return kAudioObjectUnknown;
    CFStringRef ref = (__bridge CFStringRef)string;
    AudioObjectPropertyAddress address = global_address(kAudioHardwarePropertyTranslateUIDToDevice);
    AudioObjectID device = kAudioObjectUnknown;
    UInt32 size = sizeof(AudioObjectID);
    OSStatus status = AudioObjectGetPropertyData(kAudioObjectSystemObject, &address,
                                                 sizeof(CFStringRef), &ref, &size, &device);
    return status == noErr ? device : kAudioObjectUnknown;
}

static uint32_t channel_count(AudioObjectID device, AudioObjectPropertyScope scope) {
    AudioObjectPropertyAddress address = {
        kAudioDevicePropertyStreamConfiguration, scope, kAudioObjectPropertyElementMain
    };
    UInt32 size = 0;
    if (AudioObjectGetPropertyDataSize(device, &address, 0, NULL, &size) != noErr ||
        size < offsetof(AudioBufferList, mBuffers)) {
        return 0;
    }
    AudioBufferList *list = (AudioBufferList *)malloc(size);
    if (!list) return 0;
    uint32_t total = 0;
    if (AudioObjectGetPropertyData(device, &address, 0, NULL, &size, list) == noErr) {
        for (UInt32 index = 0; index < list->mNumberBuffers; index++) {
            total += list->mBuffers[index].mNumberChannels;
        }
    }
    free(list);
    return total;
}

static Float64 nominal_rate(AudioObjectID device) {
    AudioObjectPropertyAddress address = global_address(kAudioDevicePropertyNominalSampleRate);
    Float64 rate = 0;
    UInt32 size = sizeof(Float64);
    if (AudioObjectGetPropertyData(device, &address, 0, NULL, &size, &rate) != noErr) return 0;
    return rate;
}

static UInt32 buffer_frames(AudioObjectID device) {
    AudioObjectPropertyAddress address = global_address(kAudioDevicePropertyBufferFrameSize);
    UInt32 frames = 0;
    UInt32 size = sizeof(UInt32);
    if (AudioObjectGetPropertyData(device, &address, 0, NULL, &size, &frames) != noErr) return 0;
    return frames;
}

static void describe_format(const AudioStreamBasicDescription *format, NFGroupStream *out) {
    out->channels = format->mChannelsPerFrame;
    out->sample_rate = format->mSampleRate;
    out->float32 = format->mFormatID == kAudioFormatLinearPCM &&
                   (format->mFormatFlags & kAudioFormatFlagIsFloat) != 0 &&
                   format->mBitsPerChannel == 32;
}

// Fill `out` with one entry per stream of `device` in `scope`, in buffer-list
// order. Returns the stream count, or -1 when the streams cannot be read.
static int read_streams(AudioObjectID device, AudioObjectPropertyScope scope, NFGroupStream *out) {
    AudioObjectPropertyAddress address = {
        kAudioDevicePropertyStreams, scope, kAudioObjectPropertyElementMain
    };
    UInt32 size = 0;
    if (AudioObjectGetPropertyDataSize(device, &address, 0, NULL, &size) != noErr) return -1;
    UInt32 count = size / (UInt32)sizeof(AudioStreamID);
    if (count == 0) return 0;
    if (count > NF_GROUP_MAX_STREAMS) return -1;
    AudioStreamID streams[NF_GROUP_MAX_STREAMS];
    if (AudioObjectGetPropertyData(device, &address, 0, NULL, &size, streams) != noErr) return -1;
    count = size / (UInt32)sizeof(AudioStreamID);
    for (UInt32 index = 0; index < count; index++) {
        AudioObjectPropertyAddress format_address = global_address(kAudioStreamPropertyVirtualFormat);
        AudioStreamBasicDescription format;
        memset(&format, 0, sizeof(format));
        UInt32 format_size = sizeof(format);
        if (AudioObjectGetPropertyData(streams[index], &format_address, 0, NULL, &format_size,
                                       &format) != noErr) {
            return -1;
        }
        describe_format(&format, &out[index]);
    }
    return (int)count;
}

static void cleanup(void) {
    atomic_store(&g_running, false);
    if (g_aggregate != kAudioObjectUnknown) {
        nf_dropout_unwatch_device(g_aggregate);
        if (g_proc) {
            AudioDeviceStop(g_aggregate, g_proc);
            AudioDeviceDestroyIOProcID(g_aggregate, g_proc);
            g_proc = NULL;
        }
        AudioHardwareDestroyAggregateDevice(g_aggregate);
        g_aggregate = kAudioObjectUnknown;
    }
    if (g_tap != kAudioObjectUnknown) {
        AudioHardwareDestroyProcessTap(g_tap);
        g_tap = kAudioObjectUnknown;
    }
    g_render = NULL;
    g_ctx = NULL;
}

static OSStatus group_io_proc(AudioObjectID device,
                              const AudioTimeStamp *now,
                              const AudioBufferList *input_data,
                              const AudioTimeStamp *input_time,
                              AudioBufferList *output_data,
                              const AudioTimeStamp *output_time,
                              void *client_data) {
    (void)device; (void)now; (void)input_time; (void)output_time; (void)client_data;
    if (!output_data) return noErr;
    NFGroupRenderFn render = g_render;
    if (!atomic_load_explicit(&g_running, memory_order_acquire) || !render || !g_ctx) {
        for (UInt32 b = 0; b < output_data->mNumberBuffers; b++) {
            AudioBuffer *buffer = &output_data->mBuffers[b];
            if (buffer->mData && buffer->mDataByteSize) memset(buffer->mData, 0, buffer->mDataByteSize);
        }
        return noErr;
    }
    atomic_store_explicit(&g_called, true, memory_order_relaxed);
    // Rust zeroes every output buffer itself before writing destinations.
    render(g_ctx, input_data, output_data);
    return noErr;
}

int nf_group_probe_device(const char *uid, NFGroupDevice *out) {
    if (!uid || !out) return -1;
    memset(out, 0, sizeof(*out));
    @autoreleasepool {
        AudioObjectID device = device_for_uid(uid);
        if (device == kAudioObjectUnknown) return 1;
        AudioObjectPropertyAddress address = global_address(kAudioDevicePropertyDeviceIsAlive);
        UInt32 alive = 0;
        UInt32 size = sizeof(UInt32);
        if (AudioObjectGetPropertyData(device, &address, 0, NULL, &size, &alive) != noErr) alive = 0;
        out->alive = alive ? 1 : 0;
        out->output_channels = channel_count(device, kAudioObjectPropertyScopeOutput);
        out->input_channels = channel_count(device, kAudioObjectPropertyScopeInput);
        out->nominal_rate = nominal_rate(device);
    }
    return 0;
}

// Create the tap and the private aggregate. The first UID is the clock master;
// every other device and the tap are drift compensated. Nothing here writes a
// device property: rates and the default output stay as they are.
int nf_group_create(const char *const *uids,
                    uint32_t count,
                    const uint32_t *excluded,
                    uint32_t excluded_count,
                    char *err,
                    size_t err_len) {
    if (g_aggregate != kAudioObjectUnknown || g_tap != kAudioObjectUnknown) {
        set_error(err, err_len, "a group aggregate already exists");
        return -1;
    }
    if (!uids || count == 0) {
        set_error(err, err_len, "no destination devices");
        return -1;
    }
    @autoreleasepool {
        NSMutableArray<NSDictionary *> *subdevices = [NSMutableArray arrayWithCapacity:count];
        NSString *master = nil;
        for (uint32_t index = 0; index < count; index++) {
            NSString *uid = uids[index] ? [NSString stringWithUTF8String:uids[index]] : nil;
            AudioObjectID device = uids[index] ? device_for_uid(uids[index]) : kAudioObjectUnknown;
            if (!uid || device == kAudioObjectUnknown) {
                set_error(err, err_len, "a destination device is missing");
                return -3;
            }
            NSMutableDictionary *entry = [@{
                @kAudioSubDeviceUIDKey: uid,
                @kAudioSubDeviceOutputChannelsKey: @(channel_count(device, kAudioObjectPropertyScopeOutput)),
            } mutableCopy];
            if (index == 0) {
                master = uid;
                g_main = device;
            } else {
                entry[@kAudioSubDeviceDriftCompensationKey] = @YES;
                entry[@kAudioSubDeviceDriftCompensationQualityKey] =
                    @(kAudioAggregateDriftCompensationHighQuality);
            }
            [subdevices addObject:entry];
        }

        CATapDescription *description = [[CATapDescription alloc]
            initStereoGlobalTapButExcludeProcesses:nf_tap_exclusions(
                                                       nf_process_array(excluded, excluded_count))];
        description.name = @"Neutrafi Group Tap";
        description.privateTap = YES;
        description.muteBehavior = CATapMutedWhenTapped;
        description.UUID = [NSUUID UUID];

        AudioObjectID tap = kAudioObjectUnknown;
        OSStatus status = AudioHardwareCreateProcessTap(description, &tap);
        if (status != noErr || tap == kAudioObjectUnknown) {
            set_error(err, err_len, "cannot create system audio tap: macOS may be blocking System Audio Recording. Check System Settings > Privacy & Security.");
            return -4;
        }
        g_tap = tap;

        AudioObjectPropertyAddress tap_uid_address = global_address(kAudioTapPropertyUID);
        CFStringRef tap_uid_ref = NULL;
        UInt32 size = sizeof(CFStringRef);
        if (AudioObjectGetPropertyData(tap, &tap_uid_address, 0, NULL, &size, &tap_uid_ref) != noErr ||
            !tap_uid_ref) {
            cleanup();
            set_error(err, err_len, "cannot read tap UID");
            return -5;
        }
        NSString *tap_uid = (__bridge_transfer NSString *)tap_uid_ref;

        NSString *aggregate_uid =
            [NSString stringWithFormat:@"com.neutrafi.group.%@", [[NSUUID UUID] UUIDString]];
        NSDictionary *aggregate_description = @{
            @kAudioAggregateDeviceNameKey: @"Neutrafi Group Aggregate",
            @kAudioAggregateDeviceUIDKey: aggregate_uid,
            @kAudioAggregateDeviceIsPrivateKey: @YES,
            @kAudioAggregateDeviceMainSubDeviceKey: master,
            @kAudioAggregateDeviceSubDeviceListKey: subdevices,
            @kAudioAggregateDeviceTapListKey: @[@{
                @kAudioSubTapUIDKey: tap_uid,
                @kAudioSubTapDriftCompensationKey: @YES,
                @kAudioSubTapDriftCompensationQualityKey: @(kAudioAggregateDriftCompensationHighQuality),
            }],
            @kAudioAggregateDeviceIsStackedKey: @NO,
        };
        AudioObjectID aggregate = kAudioObjectUnknown;
        status = AudioHardwareCreateAggregateDevice((__bridge CFDictionaryRef)aggregate_description,
                                                    &aggregate);
        if (status != noErr || aggregate == kAudioObjectUnknown) {
            cleanup();
            set_error(err, err_len, "cannot create private group aggregate");
            return -6;
        }
        g_aggregate = aggregate;
        nf_dropout_watch_device(aggregate);
    }
    return 0;
}

// Snapshot the aggregate's rate, buffer size, tap format and stream layout.
// Rust polls this until the layout settles, then validates it.
int nf_group_read_layout(NFGroupLayout *layout) {
    if (!layout || g_aggregate == kAudioObjectUnknown || g_tap == kAudioObjectUnknown) return -1;
    memset(layout, 0, sizeof(*layout));
    @autoreleasepool {
        layout->sample_rate = nominal_rate(g_aggregate);
        layout->buffer_frames = buffer_frames(g_aggregate);
        AudioObjectPropertyAddress tap_format_address = global_address(kAudioTapPropertyFormat);
        AudioStreamBasicDescription format;
        memset(&format, 0, sizeof(format));
        UInt32 size = sizeof(format);
        if (AudioObjectGetPropertyData(g_tap, &tap_format_address, 0, NULL, &size, &format) == noErr) {
            describe_format(&format, &layout->tap);
        }
        int outputs = read_streams(g_aggregate, kAudioObjectPropertyScopeOutput, layout->outputs);
        int inputs = read_streams(g_aggregate, kAudioObjectPropertyScopeInput, layout->inputs);
        if (outputs < 0 || inputs < 0) return -2;
        layout->output_count = (uint32_t)outputs;
        layout->input_count = (uint32_t)inputs;
    }
    return 0;
}

// Play with the buffer size now set on the main device. Returns the size in use,
// or 0 without a group. Call it with no start or stop in progress.
uint32_t nf_group_follow_buffer(void) {
    if (g_aggregate == kAudioObjectUnknown) return 0;
    nf_copy_buffer_frames(g_main, g_aggregate);
    return buffer_frames(g_aggregate);
}

// Create and start the IOProc. Only the tap's input stream is enabled, so a
// destination with its own inputs never opens them.
int nf_group_start(NFGroupRenderFn render,
                   void *ctx,
                   uint32_t input_streams,
                   uint32_t tap_stream,
                   char *err,
                   size_t err_len) {
    if (!render || !ctx || g_aggregate == kAudioObjectUnknown || g_proc) {
        set_error(err, err_len, "invalid group start");
        return -1;
    }
    if (input_streams == 0 || tap_stream >= input_streams) {
        set_error(err, err_len, "tap input stream not found");
        return -1;
    }
    g_render = render;
    g_ctx = ctx;
    OSStatus status = AudioDeviceCreateIOProcID(g_aggregate, group_io_proc, NULL, &g_proc);
    if (status != noErr || !g_proc) {
        g_proc = NULL;
        set_error(err, err_len, "cannot create group IOProc");
        return -10;
    }

    size_t usage_size = offsetof(AudioHardwareIOProcStreamUsage, mStreamIsOn) +
                        (size_t)input_streams * sizeof(UInt32);
    AudioHardwareIOProcStreamUsage *usage = (AudioHardwareIOProcStreamUsage *)calloc(1, usage_size);
    if (!usage) {
        set_error(err, err_len, "out of memory");
        return -9;
    }
    usage->mIOProc = (void *)g_proc;
    usage->mNumberStreams = input_streams;
    for (uint32_t index = 0; index < input_streams; index++) {
        usage->mStreamIsOn[index] = index == tap_stream ? 1 : 0;
    }
    AudioObjectPropertyAddress usage_address = {
        kAudioDevicePropertyIOProcStreamUsage, kAudioObjectPropertyScopeInput,
        kAudioObjectPropertyElementMain
    };
    status = AudioObjectSetPropertyData(g_aggregate, &usage_address, 0, NULL, (UInt32)usage_size, usage);
    free(usage);
    if (status != noErr) {
        set_error(err, err_len, "cannot limit the group IOProc to the tap input");
        return -12;
    }

    atomic_store(&g_called, false);
    atomic_store_explicit(&g_running, true, memory_order_release);
    status = AudioDeviceStart(g_aggregate, g_proc);
    if (status != noErr) {
        atomic_store(&g_running, false);
        char message[128];
        snprintf(message, sizeof(message), "cannot start group IOProc (status %d)", (int)status);
        set_error(err, err_len, message);
        return -11;
    }
    nf_wait_for_call(&g_called);
    return 0;
}

// Stop the IOProc and destroy the aggregate and tap. After this returns the
// render callback is never called again, so Rust may free its context.
void nf_group_stop(void) {
    @autoreleasepool {
        cleanup();
    }
}
