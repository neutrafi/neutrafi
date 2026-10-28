#import <Foundation/Foundation.h>
#import <CoreAudio/CoreAudio.h>
#import <CoreAudio/AudioHardware.h>
#import <CoreAudio/CATapDescription.h>
#import <CoreAudio/AudioHardwareTapping.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

typedef void (*NFLiveProcessFn)(void *ctx, const float *input, float *output, uint32_t frames);

typedef struct {
    double sample_rate;
    uint32_t buffer_frames;
} NFLiveInfo;

static AudioObjectID g_output_device = kAudioObjectUnknown;
static AudioObjectID g_tap = kAudioObjectUnknown;
static AudioObjectID g_aggregate = kAudioObjectUnknown;
static AudioDeviceIOProcID g_proc = NULL;
static NFLiveProcessFn g_process = NULL;
static void *g_ctx = NULL;
static float *g_input = NULL;
static float *g_output = NULL;
static uint32_t g_max_frames = 0;
static bool g_running = false;

static void set_error(char *err, size_t err_len, const char *message) {
    if (err && err_len > 0) {
        snprintf(err, err_len, "%s", message);
    }
}

static OSStatus get_default_output(AudioObjectID *device) {
    AudioObjectPropertyAddress address = {
        kAudioHardwarePropertyDefaultOutputDevice,
        kAudioObjectPropertyScopeGlobal,
        kAudioObjectPropertyElementMain
    };
    UInt32 size = sizeof(AudioObjectID);
    return AudioObjectGetPropertyData(kAudioObjectSystemObject, &address, 0, NULL, &size, device);
}

static OSStatus get_device_uid(AudioObjectID device, CFStringRef *uid) {
    AudioObjectPropertyAddress address = {
        kAudioDevicePropertyDeviceUID,
        kAudioObjectPropertyScopeGlobal,
        kAudioObjectPropertyElementMain
    };
    UInt32 size = sizeof(CFStringRef);
    return AudioObjectGetPropertyData(device, &address, 0, NULL, &size, uid);
}

static OSStatus get_nominal_rate(AudioObjectID device, Float64 *rate) {
    AudioObjectPropertyAddress address = {
        kAudioDevicePropertyNominalSampleRate,
        kAudioObjectPropertyScopeGlobal,
        kAudioObjectPropertyElementMain
    };
    UInt32 size = sizeof(Float64);
    return AudioObjectGetPropertyData(device, &address, 0, NULL, &size, rate);
}

static OSStatus get_buffer_frames(AudioObjectID device, UInt32 *frames) {
    AudioObjectPropertyAddress address = {
        kAudioDevicePropertyBufferFrameSize,
        kAudioObjectPropertyScopeGlobal,
        kAudioObjectPropertyElementMain
    };
    UInt32 size = sizeof(UInt32);
    return AudioObjectGetPropertyData(device, &address, 0, NULL, &size, frames);
}

static OSStatus get_tap_uid(AudioObjectID tap, CFStringRef *uid) {
    AudioObjectPropertyAddress address = {
        kAudioTapPropertyUID,
        kAudioObjectPropertyScopeGlobal,
        kAudioObjectPropertyElementMain
    };
    UInt32 size = sizeof(CFStringRef);
    return AudioObjectGetPropertyData(tap, &address, 0, NULL, &size, uid);
}

static bool wait_for_rate(AudioObjectID device, Float64 expected, Float64 *actual, uint32_t *frames) {
    for (int attempt = 0; attempt < 100; attempt++) {
        Float64 rate = 0;
        UInt32 buffer = 0;
        OSStatus rate_status = get_nominal_rate(device, &rate);
        OSStatus buffer_status = get_buffer_frames(device, &buffer);
        if (rate_status == noErr && buffer_status == noErr) {
            if (rate > 0 && fabs(rate - expected) < 0.5) {
                *actual = rate;
                *frames = buffer;
                return true;
            }
        }
        usleep(50 * 1000);
    }
    return false;
}

static OSStatus live_io_proc(AudioObjectID device,
                             const AudioTimeStamp *now,
                             const AudioBufferList *input_data,
                             const AudioTimeStamp *input_time,
                             AudioBufferList *output_data,
                             const AudioTimeStamp *output_time,
                             void *client_data) {
    (void)device; (void)now; (void)input_time; (void)output_time; (void)client_data;
    if (!output_data) return noErr;

    // Always zero the output first; this also handles an invalid input layout.
    for (UInt32 b = 0; b < output_data->mNumberBuffers; b++) {
        AudioBuffer *buffer = &output_data->mBuffers[b];
        if (buffer->mData && buffer->mDataByteSize) {
            memset(buffer->mData, 0, buffer->mDataByteSize);
        }
    }

    if (!g_running || !g_process || !input_data || input_data->mNumberBuffers == 0) return noErr;
    const AudioBuffer *source = &input_data->mBuffers[0];
    if (!source->mData || source->mNumberChannels != 2) return noErr;

    const uint32_t frames = (uint32_t)(source->mDataByteSize / (2 * sizeof(float)));
    if (frames == 0 || frames > g_max_frames) return noErr;

    const float *input = (const float *)source->mData;
    for (uint32_t i = 0; i < frames * 2; i++) g_input[i] = input[i];
    memset(g_output, 0, frames * 2 * sizeof(float));
    g_process(g_ctx, g_input, g_output, frames);

    AudioBuffer *destination = &output_data->mBuffers[0];
    if (!destination->mData || destination->mNumberChannels < 2) return noErr;
    float *output = (float *)destination->mData;
    const uint32_t channels = destination->mNumberChannels;
    for (uint32_t i = 0; i < frames; i++) {
        output[i * channels + 0] = g_output[i * 2 + 0];
        output[i * channels + 1] = g_output[i * 2 + 1];
    }
    return noErr;
}

static void cleanup(void) {
    if (g_aggregate != kAudioObjectUnknown) {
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
    if (g_input) { free(g_input); g_input = NULL; }
    if (g_output) { free(g_output); g_output = NULL; }
    g_max_frames = 0;
    g_output_device = kAudioObjectUnknown;
    g_process = NULL;
    g_ctx = NULL;
    g_running = false;
}

int nf_live_probe(NFLiveInfo *info, char *err, size_t err_len) {
    if (!info) { set_error(err, err_len, "null info"); return -1; }
    @autoreleasepool {
        AudioObjectID device = kAudioObjectUnknown;
        OSStatus status = get_default_output(&device);
        if (status != noErr || device == kAudioObjectUnknown) {
            set_error(err, err_len, "no default output device");
            return -2;
        }
        Float64 rate = 0;
        UInt32 frames = 0;
        if (get_nominal_rate(device, &rate) != noErr || get_buffer_frames(device, &frames) != noErr) {
            set_error(err, err_len, "cannot read output format");
            return -3;
        }
        info->sample_rate = rate;
        info->buffer_frames = frames;
    }
    return 0;
}

int nf_live_start(NFLiveProcessFn process, void *ctx, NFLiveInfo *info, char *err, size_t err_len) {
    if (g_running) { set_error(err, err_len, "already running"); return -1; }
    if (!process || !info) { set_error(err, err_len, "invalid arguments"); return -1; }

    @autoreleasepool {
        AudioObjectID output = kAudioObjectUnknown;
        OSStatus status = get_default_output(&output);
        if (status != noErr || output == kAudioObjectUnknown) {
            set_error(err, err_len, "no default output device");
            return -2;
        }

        CFStringRef output_uid_ref = NULL;
        if (get_device_uid(output, &output_uid_ref) != noErr || !output_uid_ref) {
            set_error(err, err_len, "cannot read output UID");
            return -3;
        }
        NSString *output_uid = (__bridge NSString *)output_uid_ref;

        Float64 rate = 0;
        UInt32 buffer_frames = 0;
        if (get_nominal_rate(output, &rate) != noErr || get_buffer_frames(output, &buffer_frames) != noErr) {
            CFRelease(output_uid_ref);
            set_error(err, err_len, "cannot read output format");
            return -3;
        }

        CATapDescription *description = [[CATapDescription alloc] initStereoGlobalTapButExcludeProcesses:@[]];
        description.name = @"Neutrafi Live Tap";
        description.privateTap = YES;
        description.muteBehavior = CATapMutedWhenTapped;
        description.UUID = [NSUUID UUID];

        AudioObjectID tap = kAudioObjectUnknown;
        status = AudioHardwareCreateProcessTap(description, &tap);
        if (status != noErr || tap == kAudioObjectUnknown) {
            CFRelease(output_uid_ref);
            set_error(err, err_len, "cannot create system audio tap");
            return -4;
        }
        g_tap = tap;

        CFStringRef tap_uid_ref = NULL;
        if (get_tap_uid(tap, &tap_uid_ref) != noErr || !tap_uid_ref) {
            CFRelease(output_uid_ref);
            cleanup();
            set_error(err, err_len, "cannot read tap UID");
            return -5;
        }
        NSString *tap_uid = (__bridge NSString *)tap_uid_ref;

        NSString *aggregate_uid = [NSString stringWithFormat:@"org.neutrafi.live.%@", [[NSUUID UUID] UUIDString]];
        NSDictionary *subdevice = @{
            @kAudioSubDeviceUIDKey: output_uid,
            @kAudioSubDeviceOutputChannelsKey: @2,
        };
        NSDictionary *tap_entry = @{
            @kAudioSubTapUIDKey: tap_uid,
            @kAudioSubTapDriftCompensationKey: @YES,
            @kAudioSubTapDriftCompensationQualityKey: @(kAudioAggregateDriftCompensationHighQuality),
        };
        NSDictionary *aggregate_description = @{
            @kAudioAggregateDeviceNameKey: @"Neutrafi Live Aggregate",
            @kAudioAggregateDeviceUIDKey: aggregate_uid,
            @kAudioAggregateDeviceIsPrivateKey: @YES,
            @kAudioAggregateDeviceMainSubDeviceKey: output_uid,
            @kAudioAggregateDeviceSubDeviceListKey: @[subdevice],
            @kAudioAggregateDeviceTapListKey: @[tap_entry],
            @kAudioAggregateDeviceTapAutoStartKey: @YES,
            @kAudioAggregateDeviceIsStackedKey: @NO,
        };

        AudioObjectID aggregate = kAudioObjectUnknown;
        status = AudioHardwareCreateAggregateDevice((__bridge CFDictionaryRef)aggregate_description, &aggregate);
        CFRelease(tap_uid_ref);
        CFRelease(output_uid_ref);
        if (status != noErr || aggregate == kAudioObjectUnknown) {
            cleanup();
            set_error(err, err_len, "cannot create private aggregate");
            return -6;
        }
        g_aggregate = aggregate;

        Float64 actual_rate = 0;
        UInt32 actual_frames = 0;
        if (!wait_for_rate(aggregate, rate, &actual_rate, &actual_frames)) {
            cleanup();
            set_error(err, err_len, "aggregate did not become ready");
            return -7;
        }
        if (actual_frames == 0 || actual_frames > 8192) {
            cleanup();
            set_error(err, err_len, "unsupported aggregate buffer size");
            return -8;
        }

        g_input = calloc((size_t)actual_frames * 2, sizeof(float));
        g_output = calloc((size_t)actual_frames * 2, sizeof(float));
        if (!g_input || !g_output) {
            cleanup();
            set_error(err, err_len, "out of memory");
            return -9;
        }
        g_max_frames = actual_frames;
        g_process = process;
        g_ctx = ctx;

        status = AudioDeviceCreateIOProcID(aggregate, live_io_proc, NULL, &g_proc);
        if (status != noErr || !g_proc) {
            cleanup();
            set_error(err, err_len, "cannot create IOProc");
            return -10;
        }
        status = AudioDeviceStart(aggregate, g_proc);
        if (status != noErr) {
            char message[128];
            snprintf(message, sizeof(message), "cannot start IOProc (status %d)", (int)status);
            cleanup();
            set_error(err, err_len, message);
            return -11;
        }

            g_running = true;
        info->sample_rate = actual_rate;
        info->buffer_frames = actual_frames;
        return 0;
    }
}

void nf_live_stop(void) {
    @autoreleasepool {
        cleanup();
    }
}

bool nf_live_is_running(void) {
    return g_running;
}
