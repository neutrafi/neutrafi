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

extern void nf_measure_render_output(const float *, uint32_t, uint32_t, float *, uint32_t, uint32_t, uint32_t, const uint8_t *);
// Mirrors `MeasureLoopArgs` in measurement/mod.rs: same field order, same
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

static void set_error(char *err, size_t err_len, const char *message) {
    if (err && err_len > 0) {
        snprintf(err, err_len, "%s", message);
    }
}

static OSStatus get_uint32_property(AudioObjectID object, AudioObjectPropertySelector selector,
                                    AudioObjectPropertyScope scope, UInt32 *value) {
    AudioObjectPropertyAddress address = {
        selector, scope, kAudioObjectPropertyElementMain
    };
    UInt32 size = sizeof(UInt32);
    return AudioObjectGetPropertyData(object, &address, 0, NULL, &size, value);
}

static OSStatus get_double_property(AudioObjectID object, AudioObjectPropertySelector selector,
                                    Float64 *value) {
    AudioObjectPropertyAddress address = {
        selector, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain
    };
    UInt32 size = sizeof(Float64);
    return AudioObjectGetPropertyData(object, &address, 0, NULL, &size, value);
}

static OSStatus get_string_property(AudioObjectID object, AudioObjectPropertySelector selector,
                                    CFStringRef *value) {
    AudioObjectPropertyAddress address = {
        selector, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain
    };
    UInt32 size = sizeof(CFStringRef);
    return AudioObjectGetPropertyData(object, &address, 0, NULL, &size, value);
}

static OSStatus get_channel_count(AudioObjectID device, AudioObjectPropertyScope scope,
                                  uint32_t *channels) {
    AudioObjectPropertyAddress address = {
        kAudioDevicePropertyStreamConfiguration, scope, kAudioObjectPropertyElementMain
    };
    UInt32 size = 0;
    OSStatus status = AudioObjectGetPropertyDataSize(device, &address, 0, NULL, &size);
    if (status != noErr || size < sizeof(AudioBufferList)) {
        return status != noErr ? status : kAudioHardwareUnspecifiedError;
    }
    AudioBufferList *list = (AudioBufferList *)malloc(size);
    if (!list) return kAudioHardwareUnspecifiedError;
    status = AudioObjectGetPropertyData(device, &address, 0, NULL, &size, list);
    if (status == noErr) {
        uint32_t total = 0;
        for (UInt32 index = 0; index < list->mNumberBuffers; index++) {
            total += list->mBuffers[index].mNumberChannels;
        }
        *channels = total;
    }
    free(list);
    return status;
}

static bool copy_cfstring(CFStringRef value, char *out, size_t out_len) {
    if (!value || !out || out_len == 0) return false;
    return CFStringGetCString(value, out, (CFIndex)out_len, kCFStringEncodingUTF8);
}

static uint32_t transport_code(uint32_t fourcc) {
    switch (fourcc) {
        case kAudioDeviceTransportTypeBuiltIn: return 0;
        case kAudioDeviceTransportTypeUSB: return 1;
        case kAudioDeviceTransportTypeBluetooth:
        case kAudioDeviceTransportTypeBluetoothLE: return 2;
        case kAudioDeviceTransportTypeVirtual: return 3;
        case kAudioDeviceTransportTypeAggregate: return 4;
        case kAudioDeviceTransportTypeHDMI: return 5;
        case kAudioDeviceTransportTypeDisplayPort: return 6;
        case kAudioDeviceTransportTypeAirPlay: return 7;
        case kAudioDeviceTransportTypeThunderbolt: return 8;
        case kAudioDeviceTransportTypeFireWire: return 9;
        case kAudioDeviceTransportTypePCI: return 10;
        default: return 255;
    }
}

static OSStatus default_input_device(AudioObjectID *device) {
    AudioObjectPropertyAddress address = {
        kAudioHardwarePropertyDefaultInputDevice,
        kAudioObjectPropertyScopeGlobal,
        kAudioObjectPropertyElementMain
    };
    UInt32 size = sizeof(AudioObjectID);
    return AudioObjectGetPropertyData(kAudioObjectSystemObject, &address, 0, NULL, &size, device);
}

static OSStatus device_for_uid(NSString *uid, AudioObjectID *device) {
    CFStringRef ref = (__bridge CFStringRef)uid;
    AudioObjectPropertyAddress address = {
        kAudioHardwarePropertyTranslateUIDToDevice,
        kAudioObjectPropertyScopeGlobal,
        kAudioObjectPropertyElementMain
    };
    UInt32 size = sizeof(AudioObjectID);
    return AudioObjectGetPropertyData(kAudioObjectSystemObject, &address,
                                      sizeof(CFStringRef), &ref, &size, device);
}

static void fill_sample_rates(AudioObjectID device, NFMeasureDeviceInfo *info) {
    info->sample_rate_count = 0;
    AudioObjectPropertyAddress address = {
        kAudioDevicePropertyAvailableNominalSampleRates,
        kAudioObjectPropertyScopeGlobal,
        kAudioObjectPropertyElementMain
    };
    UInt32 size = 0;
    if (AudioObjectGetPropertyDataSize(device, &address, 0, NULL, &size) != noErr ||
        size < sizeof(AudioValueRange)) {
        return;
    }
    AudioValueRange *ranges = (AudioValueRange *)malloc(size);
    if (!ranges) return;
    if (AudioObjectGetPropertyData(device, &address, 0, NULL, &size, ranges) == noErr) {
        uint32_t count = size / (UInt32)sizeof(AudioValueRange);
        for (uint32_t index = 0; index < count && info->sample_rate_count < NF_MEASURE_RATE_MAX;
             index++) {
            double candidates[2] = {ranges[index].mMinimum, ranges[index].mMaximum};
            for (int candidate = 0; candidate < 2; candidate++) {
                double rate = candidates[candidate];
                if (rate < 8000.0 || rate > 768000.0) continue;
                bool duplicate = false;
                for (uint32_t seen = 0; seen < info->sample_rate_count; seen++) {
                    if (fabs(info->sample_rates[seen] - rate) < 0.5) {
                        duplicate = true;
                        break;
                    }
                }
                if (!duplicate) {
                    info->sample_rates[info->sample_rate_count++] = rate;
                }
            }
        }
    }
    free(ranges);
}

int nf_measure_list_inputs(NFMeasureDeviceInfo *out, uint32_t capacity, uint32_t *count,
                           char *err, size_t err_len) {
    if (!count) { set_error(err, err_len, "null count"); return -1; }
    *count = 0;
    @autoreleasepool {
        AudioObjectPropertyAddress address = {
            kAudioHardwarePropertyDevices,
            kAudioObjectPropertyScopeGlobal,
            kAudioObjectPropertyElementMain
        };
        UInt32 size = 0;
        OSStatus status = AudioObjectGetPropertyDataSize(kAudioObjectSystemObject, &address, 0,
                                                         NULL, &size);
        if (status != noErr || size < sizeof(AudioObjectID)) {
            set_error(err, err_len, "cannot enumerate audio devices");
            return -2;
        }
        UInt32 device_count = size / (UInt32)sizeof(AudioObjectID);
        AudioObjectID *devices = (AudioObjectID *)malloc(size);
        if (!devices) { set_error(err, err_len, "out of memory"); return -3; }
        status = AudioObjectGetPropertyData(kAudioObjectSystemObject, &address, 0, NULL, &size,
                                            devices);
        if (status != noErr) {
            free(devices);
            set_error(err, err_len, "cannot read audio device list");
            return -4;
        }

        AudioObjectID default_input = kAudioObjectUnknown;
        default_input_device(&default_input);

        uint32_t found = 0;
        bool too_many = false;
        for (UInt32 index = 0; index < device_count; index++) {
            AudioObjectID device = devices[index];
            uint32_t input_channels = 0;
            if (get_channel_count(device, kAudioObjectPropertyScopeInput, &input_channels) != noErr ||
                input_channels == 0) {
                continue;
            }
            if (found >= capacity) {
                too_many = true;
                continue;
            }
            NFMeasureDeviceInfo *info = &out[found];
            memset(info, 0, sizeof(*info));
            CFStringRef uid = NULL;
            CFStringRef name = NULL;
            if (get_string_property(device, kAudioDevicePropertyDeviceUID, &uid) != noErr ||
                !uid) {
                continue;
            }
            if (get_string_property(device, kAudioObjectPropertyName, &name) != noErr || !name) {
                CFRelease(uid);
                continue;
            }
            bool ok = copy_cfstring(uid, info->uid, sizeof(info->uid)) &&
                      copy_cfstring(name, info->name, sizeof(info->name));
            CFRelease(uid);
            CFRelease(name);
            if (!ok) continue;

            uint32_t output_channels = 0;
            if (get_channel_count(device, kAudioObjectPropertyScopeOutput, &output_channels) !=
                noErr) {
                output_channels = 0;
            }
            info->input_channels = input_channels;
            info->output_channels = output_channels;
            UInt32 transport = 0;
            if (get_uint32_property(device, kAudioDevicePropertyTransportType,
                                    kAudioObjectPropertyScopeGlobal, &transport) == noErr) {
                info->transport = transport_code(transport);
            } else {
                info->transport = 255;
            }
            Float64 rate = 0;
            if (get_double_property(device, kAudioDevicePropertyNominalSampleRate, &rate) == noErr) {
                info->nominal_sample_rate = rate;
            }
            fill_sample_rates(device, info);
            info->is_default_input = (device == default_input);
            found++;
        }
        free(devices);
        *count = too_many ? capacity + 1 : found;
    }
    return 0;
}

int nf_measure_default_output_uid(char *out, size_t out_len, char *err, size_t err_len) {
    if (!out || out_len == 0) { set_error(err, err_len, "null output buffer"); return -1; }
    @autoreleasepool {
        AudioObjectPropertyAddress default_address = {
            kAudioHardwarePropertyDefaultOutputDevice,
            kAudioObjectPropertyScopeGlobal,
            kAudioObjectPropertyElementMain
        };
        AudioObjectID device = kAudioObjectUnknown;
        UInt32 size = sizeof(AudioObjectID);
        OSStatus status = AudioObjectGetPropertyData(kAudioObjectSystemObject, &default_address, 0,
                                                     NULL, &size, &device);
        if (status != noErr || device == kAudioObjectUnknown) {
            set_error(err, err_len, "no default output device");
            return -2;
        }
        CFStringRef uid = NULL;
        if (get_string_property(device, kAudioDevicePropertyDeviceUID, &uid) != noErr || !uid) {
            set_error(err, err_len, "cannot read default output UID");
            return -3;
        }
        bool ok = copy_cfstring(uid, out, out_len);
        CFRelease(uid);
        if (!ok) {
            set_error(err, err_len, "default output UID is too long");
            return -4;
        }
    }
    return 0;
}

int nf_measure_output_channels(const char *uid, uint32_t *count, char *err, size_t err_len) {
    @autoreleasepool {
        AudioObjectID device = kAudioObjectUnknown;
        NSString *name = uid ? [NSString stringWithUTF8String:uid] : nil;
        if (!name || !count || device_for_uid(name, &device) != noErr ||
            device == kAudioObjectUnknown ||
            get_channel_count(device, kAudioObjectPropertyScopeOutput, count) != noErr) {
            set_error(err, err_len, "cannot read output channel count");
            return -1;
        }
        return 0;
    }
}

int nf_measure_permission_status(void) {
    switch ([AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeAudio]) {
        case AVAuthorizationStatusNotDetermined: return 0;
        case AVAuthorizationStatusRestricted: return 1;
        case AVAuthorizationStatusDenied: return 2;
        case AVAuthorizationStatusAuthorized: return 3;
        default: return -1;
    }
}

int nf_measure_request_permission(int timeout_ms) {
    AVAuthorizationStatus status = [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeAudio];
    if (status == AVAuthorizationStatusAuthorized) return 3;
    if (status == AVAuthorizationStatusDenied) return 2;
    if (status == AVAuthorizationStatusRestricted) return 1;
    dispatch_semaphore_t semaphore = dispatch_semaphore_create(0);
    [AVCaptureDevice requestAccessForMediaType:AVMediaTypeAudio
                            completionHandler:^(BOOL granted) {
                                (void)granted;
                                dispatch_semaphore_signal(semaphore);
                            }];
    dispatch_time_t deadline = dispatch_time(DISPATCH_TIME_NOW,
                                              (int64_t)timeout_ms * NSEC_PER_MSEC);
    dispatch_semaphore_wait(semaphore, deadline);
    return nf_measure_permission_status();
}

static OSStatus set_nominal_rate(AudioObjectID device, double rate) {
    AudioObjectPropertyAddress address = {
        kAudioDevicePropertyNominalSampleRate,
        kAudioObjectPropertyScopeGlobal,
        kAudioObjectPropertyElementMain
    };
    Float64 value = rate;
    return AudioObjectSetPropertyData(device, &address, 0, NULL, sizeof(Float64), &value);
}

static bool wait_for_rate(AudioObjectID device, double expected) {
    for (int attempt = 0; attempt < 100; attempt++) {
        Float64 rate = 0;
        if (get_double_property(device, kAudioDevicePropertyNominalSampleRate, &rate) == noErr &&
            fabs(rate - expected) < 0.5) {
            return true;
        }
        usleep(50 * 1000);
    }
    return false;
}

static uint32_t buffer_frame_size(AudioObjectID device) {
    UInt32 frames = 0;
    if (get_uint32_property(device, kAudioDevicePropertyBufferFrameSize,
                            kAudioObjectPropertyScopeGlobal, &frames) != noErr) {
        return 0;
    }
    return frames;
}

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
        set_error(err, err_len, "invalid measurement request");
        return -1;
    }
    if (atomic_load(&g_running)) {
        set_error(err, err_len, "a measurement capture is already running");
        return -2;
    }
    atomic_store(&g_overrun, false);
    atomic_store(&g_frames_seen, 0);

    @autoreleasepool {
        if (nf_measure_permission_status() != 3) {
            set_error(err, err_len, "microphone permission is not granted");
            return -3;
        }

        NSString *output_uid = [NSString stringWithUTF8String:request->output_uid];
        NSString *input_uid = [NSString stringWithUTF8String:request->input_uid];
        if (!output_uid || !input_uid) {
            set_error(err, err_len, "invalid device UID");
            return -4;
        }

        AudioObjectID output = kAudioObjectUnknown;
        AudioObjectID input = kAudioObjectUnknown;
        if (device_for_uid(output_uid, &output) != noErr || output == kAudioObjectUnknown) {
            set_error(err, err_len, "output device not found");
            return -5;
        }
        if (device_for_uid(input_uid, &input) != noErr || input == kAudioObjectUnknown) {
            set_error(err, err_len, "input device not found");
            return -6;
        }

        uint32_t input_channels = 0;
        uint32_t output_channels = 0;
        if (get_channel_count(input, kAudioObjectPropertyScopeInput, &input_channels) != noErr ||
            input_channels == 0) {
            set_error(err, err_len, "input device has no input channels");
            return -7;
        }
        if (get_channel_count(output, kAudioObjectPropertyScopeOutput, &output_channels) != noErr ||
            output_channels == 0) {
            set_error(err, err_len, "output device has no output channels");
            return -8;
        }
        bool same_device = output == input;
        uint32_t aggregate_input_channels = input_channels;
        if (request->input_channel >= aggregate_input_channels) {
            set_error(err, err_len, "input channel is out of range");
            return -9;
        }
        if (request->loopback_channel >= 0 &&
            (uint32_t)request->loopback_channel >= aggregate_input_channels) {
            set_error(err, err_len, "loopback channel is out of range");
            return -10;
        }
        if (!request->route_channels || request->route_count == 0) {
            set_error(err, err_len, "output route is empty");
            return -11;
        }
        bool route[1024] = {false};
        for (uint32_t i = 0; i < request->route_count; i++) {
            uint32_t channel = request->route_channels[i];
            if (channel >= output_channels || channel >= 1024) {
                set_error(err, err_len, "output route channel is out of range for device");
                return -11;
            }
            route[channel] = true;
        }
        if (request->record_channels != 1 && request->record_channels != 2) {
            set_error(err, err_len, "record channel count must be one or two");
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
            set_error(err, err_len, "cannot create measurement aggregate device");
            return -13;
        }
        g_aggregate = aggregate;

        set_nominal_rate(aggregate, request->sample_rate);
        if (!wait_for_rate(aggregate, request->sample_rate)) {
            cleanup();
            set_error(err, err_len, "measurement aggregate did not reach the requested rate");
            return -14;
        }

        UInt32 buffer_frames = buffer_frame_size(aggregate);
        if (buffer_frames == 0 || buffer_frames > NF_MEASURE_MAX_FRAMES) {
            cleanup();
            set_error(err, err_len, "unsupported aggregate buffer size");
            return -15;
        }
        g_max_frames = buffer_frames;
        g_scratch = (float *)calloc((size_t)buffer_frames * request->record_channels,
                                    sizeof(float));
        if (!g_scratch) {
            cleanup();
            set_error(err, err_len, "out of memory");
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
            set_error(err, err_len, "cannot create measurement IOProc");
            return -17;
        }

        atomic_store(&g_running, true);
        status = AudioDeviceStart(aggregate, g_proc);
        if (status != noErr) {
            atomic_store(&g_running, false);
            cleanup();
            set_error(err, err_len, "cannot start measurement IOProc");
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
        set_error(err, err_len, "invalid playback request");
        return -1;
    }
    if (atomic_load(&g_play_running)) {
        set_error(err, err_len, "sweep playback is already running");
        return -2;
    }
    atomic_store(&g_play_started, false);
    atomic_store(&g_play_start_host_time, 0);
    atomic_store(&g_play_frames_played, 0);

    @autoreleasepool {
        NSString *output_uid = [NSString stringWithUTF8String:request->output_uid];
        if (!output_uid) {
            set_error(err, err_len, "invalid output device UID");
            return -3;
        }
        AudioObjectID output = kAudioObjectUnknown;
        if (device_for_uid(output_uid, &output) != noErr || output == kAudioObjectUnknown) {
            set_error(err, err_len, "output device not found");
            return -4;
        }
        uint32_t output_channels = 0;
        if (get_channel_count(output, kAudioObjectPropertyScopeOutput, &output_channels) != noErr ||
            output_channels == 0) {
            set_error(err, err_len, "output device has no output channels");
            return -5;
        }
        if (!request->route_channels || request->route_count == 0) {
            set_error(err, err_len, "output route is empty");
            return -6;
        }
        bool route[1024] = {false};
        for (uint32_t i = 0; i < request->route_count; i++) {
            uint32_t channel = request->route_channels[i];
            if (channel >= output_channels || channel >= 1024) {
                set_error(err, err_len, "output route channel is out of range for device");
                return -6;
            }
            route[channel] = true;
        }
        if (request->second_playback && request->second_channel >= output_channels) {
            set_error(err, err_len, "second output channel is out of range for device");
            return -6;
        }
        set_nominal_rate(output, request->sample_rate);
        if (!wait_for_rate(output, request->sample_rate)) {
            set_error(err, err_len, "output device did not reach the requested rate");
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
            set_error(err, err_len, "cannot create playback IOProc");
            return -8;
        }
        atomic_store(&g_play_running, true);
        status = AudioDeviceStart(output, g_play_proc);
        if (status != noErr) {
            playback_cleanup();
            set_error(err, err_len, "cannot start playback IOProc");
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
