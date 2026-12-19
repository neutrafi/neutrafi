#import <Foundation/Foundation.h>
#import <CoreAudio/CoreAudio.h>
#import <CoreAudio/AudioHardware.h>
#import <CoreAudio/CATapDescription.h>
#import <CoreAudio/AudioHardwareTapping.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include "app_taps.h"

#define NF_LIVE_BUNDLE_MAX 256
#define NF_LIVE_MAX_FRAMES 8192

// Rust counters (dropouts.rs). Each is a single relaxed atomic increment.
extern void nf_dropout_note_overload(void);
extern void nf_dropout_note_underrun(void);

typedef void (*NFLiveProcessFn)(void *ctx, const float *input, float *output, uint32_t frames);
typedef void (*NFLiveProcessListFn)(void *ctx);

typedef struct {
    double sample_rate;
    uint32_t buffer_frames;
} NFLiveInfo;

typedef struct {
    uint32_t object_id;
    int32_t pid;
    char bundle_id[NF_LIVE_BUNDLE_MAX];
} NFLiveProcess;

static AudioObjectID g_output_device = kAudioObjectUnknown;
static AudioObjectID g_tap = kAudioObjectUnknown;
static AudioObjectID g_aggregate = kAudioObjectUnknown;
static AudioDeviceIOProcID g_proc = NULL;
static NFLiveProcessFn g_process = NULL;
static void *g_ctx = NULL;
static float *g_input = NULL;
static float *g_output = NULL;
static uint32_t g_max_frames = 0;
// Aggregate input buffer of the main tap: the output device's own input
// streams come first, so without app taps the main tap follows them.
static uint32_t g_main_buffer = 0;
static bool g_running = false;

static NFLiveProcessListFn g_process_list_callback = NULL;
static void *g_process_list_context = NULL;
static AudioObjectPropertyAddress g_process_list_address = {
    kAudioHardwarePropertyProcessObjectList,
    kAudioObjectPropertyScopeGlobal,
    kAudioObjectPropertyElementMain
};

static const AudioObjectPropertyAddress g_overload_address = {
    kAudioDeviceProcessorOverload,
    kAudioObjectPropertyScopeGlobal,
    kAudioObjectPropertyElementMain
};

// HAL notification thread, not the IOProc: one atomic increment in Rust.
static OSStatus overload_listener(AudioObjectID object,
                                  UInt32 count,
                                  const AudioObjectPropertyAddress addresses[],
                                  void *client_data) {
    (void)object; (void)count; (void)addresses; (void)client_data;
    nf_dropout_note_overload();
    return noErr;
}

// Count processor overloads of a device Neutrafi drives. Shared with group.m.
// A failed add only loses the count; audio is unaffected.
void nf_dropout_watch_device(AudioObjectID device) {
    if (device == kAudioObjectUnknown) return;
    AudioObjectAddPropertyListener(device, &g_overload_address, overload_listener, NULL);
}

void nf_dropout_unwatch_device(AudioObjectID device) {
    if (device == kAudioObjectUnknown) return;
    AudioObjectRemovePropertyListener(device, &g_overload_address, overload_listener, NULL);
}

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

static OSStatus get_process_bundle(AudioObjectID process, CFStringRef *bundle) {
    AudioObjectPropertyAddress address = {
        kAudioProcessPropertyBundleID,
        kAudioObjectPropertyScopeGlobal,
        kAudioObjectPropertyElementMain
    };
    UInt32 size = sizeof(CFStringRef);
    return AudioObjectGetPropertyData(process, &address, 0, NULL, &size, bundle);
}

static OSStatus get_process_pid(AudioObjectID process, UInt32 *pid) {
    AudioObjectPropertyAddress address = {
        kAudioProcessPropertyPID,
        kAudioObjectPropertyScopeGlobal,
        kAudioObjectPropertyElementMain
    };
    UInt32 size = sizeof(UInt32);
    return AudioObjectGetPropertyData(process, &address, 0, NULL, &size, pid);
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

    if (!g_running || !g_process) return noErr;
    // No input frames at all: the output stays silent, which is an underrun.
    if (!input_data || input_data->mNumberBuffers == 0) {
        nf_dropout_note_underrun();
        return noErr;
    }
    uint32_t frames = 0;
    NFAppMixFn app_mix = nf_app_taps_mixer();
    if (app_mix) {
        // Per-app taps: Rust sums the main tap and every app pair into g_input.
        frames = app_mix(g_ctx, input_data, g_input, g_max_frames);
        if (frames == 0) {
            nf_dropout_note_underrun();
            return noErr;
        }
        if (frames > g_max_frames) return noErr;
    } else {
        // Any other buffer count means the tap stream is missing; play
        // silence rather than the output device's own input.
        if (input_data->mNumberBuffers != g_main_buffer + 1) return noErr;
        const AudioBuffer *source = &input_data->mBuffers[g_main_buffer];
        if (!source->mData || source->mNumberChannels != 2) return noErr;

        frames = (uint32_t)(source->mDataByteSize / (2 * sizeof(float)));
        if (frames == 0) {
            nf_dropout_note_underrun();
            return noErr;
        }
        if (frames > g_max_frames) return noErr;

        const float *input = (const float *)source->mData;
        for (uint32_t i = 0; i < frames * 2; i++) g_input[i] = input[i];
    }
    memset(g_output, 0, frames * 2 * sizeof(float));
    g_process(g_ctx, g_input, g_output, frames);

    AudioBuffer *destination = &output_data->mBuffers[0];
    if (!destination->mData || destination->mNumberChannels < 2) return noErr;
    float *output = (float *)destination->mData;
    const uint32_t channels = destination->mNumberChannels;
    // The output asked for more frames than the tap delivered: the tail stays
    // the silence written above, which is an underrun.
    if (destination->mDataByteSize / (channels * sizeof(float)) > frames) {
        nf_dropout_note_underrun();
    }
    for (uint32_t i = 0; i < frames; i++) {
        output[i * channels + 0] = g_output[i * 2 + 0];
        output[i * channels + 1] = g_output[i * 2 + 1];
    }
    return noErr;
}

// Tear down the IOProc, aggregate and tap, but keep the processor context and
// scratch buffers. Used both for a clean stop and for a tap rebuild when the
// excluded-process set changes.
static void cleanup_pipeline(void) {
    g_running = false;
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
    nf_app_taps_destroy();
    if (g_tap != kAudioObjectUnknown) {
        AudioHardwareDestroyProcessTap(g_tap);
        g_tap = kAudioObjectUnknown;
    }
    g_output_device = kAudioObjectUnknown;
}

static void cleanup(void) {
    cleanup_pipeline();
    if (g_input) { free(g_input); g_input = NULL; }
    if (g_output) { free(g_output); g_output = NULL; }
    g_max_frames = 0;
    g_process = NULL;
    g_ctx = NULL;
}

static NSArray<NSNumber *> *excluded_process_array(const uint32_t *objects, uint32_t count) {
    NSMutableArray<NSNumber *> *excluded = [NSMutableArray arrayWithCapacity:count];
    if (objects) {
        for (uint32_t index = 0; index < count; index++) {
            if (objects[index] != 0) {
                [excluded addObject:@(objects[index])];
            }
        }
    }
    return excluded;
}

// The live aggregate is itself an audio output owned by this process. Leave
// this process out of the global tap so its processed output is not captured
// again or muted by the tap.
static NSArray<NSNumber *> *tap_exclusions(NSArray<NSNumber *> *excluded) {
    NSMutableArray<NSNumber *> *all = [NSMutableArray arrayWithArray:excluded];
    UInt32 size = 0;
    if (AudioObjectGetPropertyDataSize(kAudioObjectSystemObject, &g_process_list_address, 0, NULL,
                                       &size) != noErr ||
        size == 0 || size % sizeof(AudioObjectID) != 0) {
        return all;
    }
    AudioObjectID *processes = (AudioObjectID *)malloc(size);
    if (!processes) return all;
    UInt32 count = size / (UInt32)sizeof(AudioObjectID);
    if (AudioObjectGetPropertyData(kAudioObjectSystemObject, &g_process_list_address, 0, NULL, &size,
                                   processes) == noErr) {
        pid_t self = getpid();
        for (UInt32 index = 0; index < count; index++) {
            AudioObjectID process = processes[index];
            UInt32 pid = 0;
            if (get_process_pid(process, &pid) == noErr && (pid_t)pid == self) {
                NSNumber *object = @(process);
                if (![all containsObject:object]) {
                    [all addObject:object];
                }
            }
        }
    }
    free(processes);
    return all;
}

// Build the tap description and start the IOProc. On failure the pipeline is
// torn down; the caller decides whether to free the scratch buffers.
static int start_pipeline(NSArray<NSNumber *> *excluded,
                          NFLiveInfo *info,
                          char *err,
                          size_t err_len) {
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

    // initStereoGlobalTapButExcludeProcesses takes the HAL process object IDs
    // to leave out of the tap. An empty array taps every process, which is the
    // pre-exclusion behaviour.
    NSArray<NSNumber *> *tap_excluded = tap_exclusions(excluded);
    CATapDescription *description =
        [[CATapDescription alloc] initStereoGlobalTapButExcludeProcesses:tap_excluded];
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
        cleanup_pipeline();
        set_error(err, err_len, "cannot read tap UID");
        return -5;
    }
    NSString *tap_uid = (__bridge NSString *)tap_uid_ref;

    NSString *aggregate_uid = [NSString stringWithFormat:@"com.neutrafi.live.%@", [[NSUUID UUID] UUIDString]];
    NSDictionary *subdevice = @{
        @kAudioSubDeviceUIDKey: output_uid,
        @kAudioSubDeviceOutputChannelsKey: @2,
    };
    NSDictionary *tap_entry = @{
        @kAudioSubTapUIDKey: tap_uid,
        @kAudioSubTapDriftCompensationKey: @YES,
        @kAudioSubTapDriftCompensationQualityKey: @(kAudioAggregateDriftCompensationHighQuality),
    };
    NSMutableArray *tap_list = [NSMutableArray arrayWithObject:tap_entry];
    if (nf_app_taps_create(tap_list, err, err_len) != 0) {
        CFRelease(tap_uid_ref);
        CFRelease(output_uid_ref);
        cleanup_pipeline();
        return -13;
    }
    NSDictionary *aggregate_description = @{
        @kAudioAggregateDeviceNameKey: @"Neutrafi Live Aggregate",
        @kAudioAggregateDeviceUIDKey: aggregate_uid,
        @kAudioAggregateDeviceIsPrivateKey: @YES,
        @kAudioAggregateDeviceMainSubDeviceKey: output_uid,
        @kAudioAggregateDeviceSubDeviceListKey: @[subdevice],
        @kAudioAggregateDeviceTapListKey: tap_list,
        @kAudioAggregateDeviceTapAutoStartKey: @YES,
        @kAudioAggregateDeviceIsStackedKey: @NO,
    };

    AudioObjectID aggregate = kAudioObjectUnknown;
    status = AudioHardwareCreateAggregateDevice((__bridge CFDictionaryRef)aggregate_description, &aggregate);
    CFRelease(tap_uid_ref);
    CFRelease(output_uid_ref);
    if (status != noErr || aggregate == kAudioObjectUnknown) {
        cleanup_pipeline();
        set_error(err, err_len, "cannot create private aggregate");
        return -6;
    }
    g_aggregate = aggregate;
    g_output_device = output;
    nf_dropout_watch_device(aggregate);

    Float64 actual_rate = 0;
    UInt32 actual_frames = 0;
    if (!wait_for_rate(aggregate, rate, &actual_rate, &actual_frames)) {
        cleanup_pipeline();
        set_error(err, err_len, "aggregate did not become ready");
        return -7;
    }
    if (actual_frames == 0 || actual_frames > NF_LIVE_MAX_FRAMES) {
        cleanup_pipeline();
        set_error(err, err_len, "unsupported aggregate buffer size");
        return -8;
    }
    uint32_t device_streams = 0;
    if (nf_device_input_stream_count(output, &device_streams) != 0) {
        cleanup_pipeline();
        set_error(err, err_len, "cannot read output device input streams");
        return -15;
    }
    g_main_buffer = device_streams;
    // Published once, before the IOProc exists; rejected layouts fail the start.
    if (nf_app_taps_publish(aggregate, output, actual_rate, err, err_len) != 0) {
        cleanup_pipeline();
        return -14;
    }

    // Allocate the maximum buffer once. A rebuild can change the aggregate
    // frame size, and avoiding a reallocation keeps the rebuild path simple.
    if (!g_input) {
        g_input = calloc((size_t)NF_LIVE_MAX_FRAMES * 2, sizeof(float));
    }
    if (!g_output) {
        g_output = calloc((size_t)NF_LIVE_MAX_FRAMES * 2, sizeof(float));
    }
    if (!g_input || !g_output) {
        cleanup();
        set_error(err, err_len, "out of memory");
        return -9;
    }
    g_max_frames = actual_frames;
    if (!g_process || !g_ctx) {
        cleanup();
        set_error(err, err_len, "no processor");
        return -12;
    }

    status = AudioDeviceCreateIOProcID(aggregate, live_io_proc, NULL, &g_proc);
    if (status != noErr || !g_proc) {
        cleanup_pipeline();
        set_error(err, err_len, "cannot create IOProc");
        return -10;
    }
    status = AudioDeviceStart(aggregate, g_proc);
    if (status != noErr) {
        char message[128];
        snprintf(message, sizeof(message), "cannot start IOProc (status %d)", (int)status);
        cleanup_pipeline();
        set_error(err, err_len, message);
        return -11;
    }

    g_running = true;
    info->sample_rate = actual_rate;
    info->buffer_frames = actual_frames;
    return 0;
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

int nf_live_start_excluding(const uint32_t *objects,
                            uint32_t count,
                            NFLiveProcessFn process,
                            void *ctx,
                            NFLiveInfo *info,
                            char *err,
                            size_t err_len) {
    if (g_running) { set_error(err, err_len, "already running"); return -1; }
    if (!process || !info) { set_error(err, err_len, "invalid arguments"); return -1; }

    @autoreleasepool {
        g_process = process;
        g_ctx = ctx;
        NSArray<NSNumber *> *excluded = excluded_process_array(objects, count);
        int code = start_pipeline(excluded, info, err, err_len);
        if (code != 0) {
            cleanup();
        }
        return code;
    }
}

int nf_live_start(NFLiveProcessFn process, void *ctx, NFLiveInfo *info, char *err, size_t err_len) {
    return nf_live_start_excluding(NULL, 0, process, ctx, info, err, err_len);
}

// Rebuild the tap with a new excluded-process set. The processor context and
// scratch buffers are preserved; only the tap/aggregate are recreated. This
// necessarily leaves a short silent gap (tens of milliseconds) while the old
// IOProc stops and the new one starts. Callers rebuild only when the resolved
// process set actually changed, and fall back to an unfiltered tap if the new
// description is rejected so processing never stays down.
int nf_live_rebuild(const uint32_t *objects,
                    uint32_t count,
                    NFLiveInfo *info,
                    char *err,
                    size_t err_len) {
    if (!g_running) { set_error(err, err_len, "not running"); return -1; }
    if (!info) { set_error(err, err_len, "invalid arguments"); return -1; }

    @autoreleasepool {
        cleanup_pipeline();
        NSArray<NSNumber *> *excluded = excluded_process_array(objects, count);
        int code = start_pipeline(excluded, info, err, err_len);
        if (code != 0) {
            char ignored[256] = {0};
            // Fail open: the unfiltered tap carries every app, so no app taps.
            nf_app_taps_clear_plan();
            int fallback = start_pipeline(@[], info, ignored, sizeof(ignored));
            if (fallback == 0) {
                // Tell the caller the exclusions were not applied so it can
                // retry the next time the process set or saved list changes.
                return 1;
            }
            cleanup();
            set_error(err, err_len, "rebuild failed; live audio stopped");
            return code;
        }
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

bool nf_live_exclusions_supported(void) {
    if (@available(macOS 14.4, *)) {
        return true;
    }
    return false;
}

// Build (but do not create) a tap description. Used by tests and by the UI
// capability probe; this never asks for TCC because it does not create a tap.
int nf_live_tap_description_probe(const uint32_t *objects,
                                  uint32_t count,
                                  char *err,
                                  size_t err_len) {
    if (@available(macOS 14.2, *)) {
        @autoreleasepool {
            NSArray<NSNumber *> *excluded = excluded_process_array(objects, count);
            CATapDescription *description =
                [[CATapDescription alloc] initStereoGlobalTapButExcludeProcesses:excluded];
            if (!description) {
                set_error(err, err_len, "cannot build an excluded-process tap description");
                return -1;
            }
            description.name = @"Neutrafi Probe Tap";
            description.privateTap = YES;
            description.muteBehavior = CATapMutedWhenTapped;
            description.UUID = [NSUUID UUID];
        }
        return 0;
    }
    set_error(err, err_len, "process taps require macOS 14.2 or newer");
    return -2;
}

int nf_live_list_processes(NFLiveProcess *out,
                           uint32_t capacity,
                           uint32_t *count,
                           char *err,
                           size_t err_len) {
    if (!out || !count) { set_error(err, err_len, "null output buffer"); return 5; }
    if (@available(macOS 14.4, *)) {
        @autoreleasepool {
            UInt32 size = 0;
            OSStatus status = AudioObjectGetPropertyDataSize(
                kAudioObjectSystemObject, &g_process_list_address, 0, NULL, &size);
            if (status != noErr) {
                set_error(err, err_len, "cannot read the Core Audio process list");
                return 1;
            }
            const uint32_t total = size / (UInt32)sizeof(AudioObjectID);
            *count = total;
            if (total > capacity || total == 0) {
                return 0;
            }
            AudioObjectID *processes = (AudioObjectID *)malloc(size);
            if (!processes) {
                set_error(err, err_len, "out of memory");
                return 1;
            }
            status = AudioObjectGetPropertyData(kAudioObjectSystemObject, &g_process_list_address, 0,
                                                NULL, &size, processes);
            if (status != noErr) {
                free(processes);
                set_error(err, err_len, "cannot read the Core Audio process list");
                return 1;
            }

            uint32_t written = 0;
            for (uint32_t index = 0; index < total; index++) {
                AudioObjectID process = processes[index];
                CFStringRef bundle = NULL;
                if (get_process_bundle(process, &bundle) != noErr || !bundle) {
                    continue;
                }
                NSString *bundle_string = (__bridge_transfer NSString *)bundle;
                const char *bundle_id = bundle_string.UTF8String;
                if (!bundle_id || bundle_id[0] == '\0') {
                    continue;
                }
                NFLiveProcess info;
                memset(&info, 0, sizeof(info));
                info.object_id = (uint32_t)process;
                strlcpy(info.bundle_id, bundle_id, sizeof(info.bundle_id));
                UInt32 pid = 0;
                if (get_process_pid(process, &pid) == noErr) {
                    info.pid = (int32_t)pid;
                }
                out[written++] = info;
            }
            free(processes);
            *count = written;
            return 0;
        }
    }
    set_error(err, err_len, "process audio objects require macOS 14.4 or newer");
    return 2;
}

static OSStatus process_list_listener(AudioObjectID object,
                                      UInt32 count,
                                      const AudioObjectPropertyAddress addresses[],
                                      void *client_data) {
    (void)object; (void)count; (void)addresses; (void)client_data;
    NFLiveProcessListFn callback = g_process_list_callback;
    if (callback) {
        callback(g_process_list_context);
    }
    return noErr;
}

int nf_live_process_listener_start(NFLiveProcessListFn callback,
                                   void *ctx,
                                   char *err,
                                   size_t err_len) {
    if (@available(macOS 14.4, *)) {
        if (g_process_list_callback) {
            set_error(err, err_len, "a process listener is already running");
            return -1;
        }
        // The callback context is intentionally a plain pointer owned by the
        // caller; the Rust watcher leaks it if a HAL callback may still be in
        // flight, exactly like the device monitor.
        OSStatus status = AudioObjectAddPropertyListener(
            kAudioObjectSystemObject, &g_process_list_address, process_list_listener, NULL);
        if (status != noErr) {
            set_error(err, err_len, "cannot listen for process changes");
            return -2;
        }
        g_process_list_context = ctx;
        g_process_list_callback = callback;
        return 0;
    }
    set_error(err, err_len, "process changes require macOS 14.4 or newer");
    return -2;
}

void nf_live_process_listener_stop(void) {
    if (!g_process_list_callback) {
        return;
    }
    AudioObjectRemovePropertyListener(
        kAudioObjectSystemObject, &g_process_list_address, process_list_listener, NULL);
    g_process_list_callback = NULL;
    g_process_list_context = NULL;
}
