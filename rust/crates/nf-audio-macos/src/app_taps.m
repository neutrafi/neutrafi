// Per-application taps inside the live aggregate.
//
// Each app with its own level gets a private stereo mixdown tap of its
// process objects; the main tap excludes those objects, so the Rust mixer
// re-injects every app exactly once at its own live gain. The IOProc reads
// only g_mix and g_engaged, through nf_app_taps_mixer(); both are atomic
// because nf_live_set_app_taps may rewrite g_mix while an IOProc runs.

#import <CoreAudio/CATapDescription.h>
#import <CoreAudio/AudioHardwareTapping.h>
#include <stdatomic.h>
#include <stdio.h>
#include <unistd.h>
#include "app_taps.h"

#define NF_MAX_INPUT_STREAMS 128

// g_plan and g_layout are read only on the control thread. g_mix and g_engaged
// are also read by the IOProc, and stage() can rewrite g_mix while an IOProc
// runs, so they are atomic. A function pointer and a bool are lock-free on
// arm64 and x86_64; the seq_cst loads compile to plain loads (ldar on arm64),
// with no lock and no allocation on the audio thread.
static NSArray<NSArray<NSNumber *> *> *g_plan = nil;
static NFAppLayoutFn g_layout = NULL;
static _Atomic NFAppMixFn g_mix = NULL;
static AudioObjectID g_app_taps[NF_MAX_APP_TAPS];
static uint32_t g_app_tap_count = 0;
static _Atomic bool g_engaged = false;

static void app_error(char *err, size_t err_len, const char *message) {
    if (err && err_len > 0) {
        snprintf(err, err_len, "%s", message);
    }
}

void nf_live_set_app_taps(const uint32_t *objects, const uint32_t *lengths, uint32_t count,
                          NFAppLayoutFn layout, NFAppMixFn mix) {
    @autoreleasepool {
        NSMutableArray *plan = [NSMutableArray array];
        bool valid = objects && lengths && layout && mix && count <= NF_MAX_APP_TAPS;
        uint32_t cursor = 0;
        for (uint32_t app = 0; valid && app < count; app++) {
            // An app without objects would shift every later slot; refuse the plan.
            if (lengths[app] == 0) { valid = false; break; }
            NSMutableArray *ids = [NSMutableArray arrayWithCapacity:lengths[app]];
            for (uint32_t index = 0; index < lengths[app]; index++) {
                [ids addObject:@(objects[cursor + index])];
            }
            cursor += lengths[app];
            [plan addObject:ids];
        }
        g_plan = valid ? plan : nil;
        g_layout = layout;
        g_mix = mix;
    }
}

void nf_app_taps_clear_plan(void) {
    g_plan = nil;
}

static OSStatus read_tap_uid(AudioObjectID tap, CFStringRef *uid) {
    AudioObjectPropertyAddress address = {
        kAudioTapPropertyUID, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain
    };
    UInt32 size = sizeof(CFStringRef);
    return AudioObjectGetPropertyData(tap, &address, 0, NULL, &size, uid);
}

int nf_app_taps_create(NSMutableArray *tap_list, char *err, size_t err_len) {
    g_app_tap_count = 0;
    g_engaged = false;
    for (NSArray<NSNumber *> *objects in g_plan) {
        CATapDescription *description =
            [[CATapDescription alloc] initStereoMixdownOfProcesses:objects];
        description.name = @"Neutrafi App Tap";
        description.privateTap = YES;
        description.muteBehavior = CATapMutedWhenTapped;
        description.UUID = [NSUUID UUID];
        AudioObjectID tap = kAudioObjectUnknown;
        if (AudioHardwareCreateProcessTap(description, &tap) != noErr || tap == kAudioObjectUnknown) {
            app_error(err, err_len, "cannot create an application tap");
            return -1;
        }
        g_app_taps[g_app_tap_count++] = tap;
        CFStringRef uid = NULL;
        if (read_tap_uid(tap, &uid) != noErr || !uid) {
            app_error(err, err_len, "cannot read an application tap UID");
            return -1;
        }
        [tap_list addObject:@{
            @kAudioSubTapUIDKey: (__bridge_transfer NSString *)uid,
            @kAudioSubTapDriftCompensationKey: @YES,
            @kAudioSubTapDriftCompensationQualityKey: @(kAudioAggregateDriftCompensationHighQuality),
        }];
    }
    return 0;
}

// Input streams in aggregate order, or 0 when the list cannot be read.
static uint32_t read_input_streams(AudioObjectID device, NFInputStream *out, uint32_t capacity) {
    AudioObjectPropertyAddress address = {
        kAudioDevicePropertyStreams, kAudioObjectPropertyScopeInput, kAudioObjectPropertyElementMain
    };
    UInt32 size = 0;
    if (AudioObjectGetPropertyDataSize(device, &address, 0, NULL, &size) != noErr) return 0;
    const uint32_t count = size / (UInt32)sizeof(AudioObjectID);
    if (count == 0 || count > capacity) return 0;
    AudioObjectID streams[NF_MAX_INPUT_STREAMS];
    if (AudioObjectGetPropertyData(device, &address, 0, NULL, &size, streams) != noErr) return 0;
    for (uint32_t index = 0; index < count; index++) {
        AudioObjectPropertyAddress format_address = {
            kAudioStreamPropertyVirtualFormat, kAudioObjectPropertyScopeGlobal,
            kAudioObjectPropertyElementMain
        };
        AudioStreamBasicDescription format = {0};
        UInt32 format_size = sizeof(format);
        if (AudioObjectGetPropertyData(streams[index], &format_address, 0, NULL, &format_size,
                                       &format) != noErr) {
            return 0;
        }
        out[index].channels = format.mChannelsPerFrame;
        out[index].sample_rate = format.mSampleRate;
        out[index].float32 = format.mFormatID == kAudioFormatLinearPCM
            && (format.mFormatFlags & kAudioFormatFlagIsFloat) != 0
            && (format.mFormatFlags & kAudioFormatFlagIsBigEndian) == 0
            && format.mBitsPerChannel == 32;
    }
    return count;
}

// Input stream count of the output device itself. Its streams come first in
// the aggregate before the tap streams, and a loopback device such as
// BlackHole may carry stereo float input streams that look like taps.
int nf_device_input_stream_count(AudioObjectID device, uint32_t *out) {
    AudioObjectPropertyAddress address = {
        kAudioDevicePropertyStreams, kAudioObjectPropertyScopeInput, kAudioObjectPropertyElementMain
    };
    UInt32 size = 0;
    if (AudioObjectGetPropertyDataSize(device, &address, 0, NULL, &size) != noErr) return -1;
    if (size % sizeof(AudioObjectID) != 0) return -1;
    *out = (uint32_t)(size / sizeof(AudioObjectID));
    return 0;
}

int nf_app_taps_publish(AudioObjectID aggregate, AudioObjectID output, double sample_rate,
                        char *err, size_t err_len) {
    if (g_app_tap_count == 0) return 0;
    if (!g_layout || !g_mix) {
        app_error(err, err_len, "no application tap mixer");
        return -1;
    }
    uint32_t device_streams = 0;
    if (nf_device_input_stream_count(output, &device_streams) != 0 ||
        device_streams > NF_MAX_INPUT_STREAMS) {
        app_error(err, err_len, "cannot read output device input streams");
        return -1;
    }
    // The aggregate can report alive before its tap streams appear, so poll
    // for up to two seconds; an ambiguous layout never becomes acceptable.
    NFInputStream streams[NF_MAX_INPUT_STREAMS];
    for (int attempt = 0; attempt < 200; attempt++) {
        const uint32_t count = read_input_streams(aggregate, streams, NF_MAX_INPUT_STREAMS);
        if (count > 0 &&
            g_layout(streams, count, device_streams, g_app_tap_count, sample_rate) == 0) {
            g_engaged = true;
            return 0;
        }
        usleep(10 * 1000);
    }
    app_error(err, err_len, "application tap input layout is ambiguous or incomplete");
    return -1;
}

void nf_app_taps_destroy(void) {
    g_engaged = false;
    for (uint32_t index = 0; index < g_app_tap_count; index++) {
        AudioHardwareDestroyProcessTap(g_app_taps[index]);
    }
    g_app_tap_count = 0;
    if (g_layout) {
        g_layout(NULL, 0, 0, 0, 0);
    }
}

NFAppMixFn nf_app_taps_mixer(void) {
    return g_engaged ? g_mix : NULL;
}
