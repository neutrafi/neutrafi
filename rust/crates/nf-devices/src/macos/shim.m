// Core Audio device and process-object properties for Neutrafi.
//
// This is deliberately a plain-C boundary: Rust owns the model, this file owns
// AudioObject property calls and Core Foundation lifetime. Realtime audio is
// not touched here; the live tap stays in nf-audio-macos.

#import <AppKit/AppKit.h>
#import <AudioToolbox/AudioHardwareService.h>
#import <CoreAudio/AudioHardware.h>
#import <CoreAudio/CoreAudio.h>
#import <Foundation/Foundation.h>

#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#define NF_DEVICE_UID_MAX 256
#define NF_DEVICE_NAME_MAX 256
#define NF_DEVICE_PATH_MAX 32
#define NF_DEVICE_RATE_MAX 32

typedef struct {
    char uid[NF_DEVICE_UID_MAX];
    char name[NF_DEVICE_NAME_MAX];
    uint32_t transport;
    uint32_t output_channels;
    uint32_t input_channels;
    double nominal_sample_rate;
    double sample_rates[NF_DEVICE_RATE_MAX];
    uint32_t sample_rate_count;
    uint8_t is_default_output;
    uint8_t is_default_input;
    uint8_t alive;
    uint8_t has_volume;
    uint8_t volume_settable;
    float volume;
    char volume_path[NF_DEVICE_PATH_MAX];
    uint8_t has_mute;
    uint8_t mute_settable;
    uint8_t muted;
} NFDeviceInfo;

typedef struct {
    int32_t pid;
    char bundle_id[NF_DEVICE_NAME_MAX];
    char name[NF_DEVICE_NAME_MAX];
    uint8_t running_output;
    uint8_t running_input;
    uint32_t object_id;
} NFProcessInfo;

typedef void (*NFDeviceEventFn)(uint32_t kind, void *context);

static NFDeviceEventFn g_device_event = NULL;
static void *g_device_event_context = NULL;
static AudioObjectPropertyAddress g_listener_addresses[3];
static uint32_t g_listener_count = 0;

static void set_error(char *err, size_t err_len, const char *message) {
    if (err && err_len > 0) {
        snprintf(err, err_len, "%s", message);
    }
}

static OSStatus get_uint32(AudioObjectID object, AudioObjectPropertySelector selector,
                           AudioObjectPropertyScope scope, UInt32 *value) {
    AudioObjectPropertyAddress address = {selector, scope, kAudioObjectPropertyElementMain};
    UInt32 size = sizeof(UInt32);
    return AudioObjectGetPropertyData(object, &address, 0, NULL, &size, value);
}

static OSStatus get_double(AudioObjectID object, AudioObjectPropertySelector selector,
                           AudioObjectPropertyScope scope, double *value) {
    AudioObjectPropertyAddress address = {selector, scope, kAudioObjectPropertyElementMain};
    UInt32 size = sizeof(double);
    return AudioObjectGetPropertyData(object, &address, 0, NULL, &size, value);
}

static OSStatus get_cfstring(AudioObjectID object, AudioObjectPropertySelector selector,
                             AudioObjectPropertyScope scope, CFStringRef *value) {
    AudioObjectPropertyAddress address = {selector, scope, kAudioObjectPropertyElementMain};
    UInt32 size = sizeof(CFStringRef);
    return AudioObjectGetPropertyData(object, &address, 0, NULL, &size, value);
}

static bool device_for_uid(const char *uid, AudioObjectID *device) {
    if (!uid || !device) {
        return false;
    }
    CFStringRef value = CFStringCreateWithCString(NULL, uid, kCFStringEncodingUTF8);
    if (!value) {
        return false;
    }
    AudioObjectPropertyAddress address = {
        kAudioHardwarePropertyTranslateUIDToDevice,
        kAudioObjectPropertyScopeGlobal,
        kAudioObjectPropertyElementMain,
    };
    AudioObjectID resolved = kAudioObjectUnknown;
    UInt32 size = sizeof(AudioObjectID);
    OSStatus status = AudioObjectGetPropertyData(kAudioObjectSystemObject, &address,
                                                 sizeof(CFStringRef), &value, &size, &resolved);
    CFRelease(value);
    if (status != noErr) {
        return false;
    }
    *device = resolved;
    return resolved != kAudioObjectUnknown;
}

static uint32_t transport_code(AudioObjectID device) {
    UInt32 transport = 0;
    if (get_uint32(device, kAudioDevicePropertyTransportType,
                   kAudioObjectPropertyScopeGlobal, &transport) != noErr) {
        return 255;
    }
    if (transport == kAudioDeviceTransportTypeBuiltIn) return 0;
    if (transport == kAudioDeviceTransportTypeUSB) return 1;
    if (transport == kAudioDeviceTransportTypeBluetooth) return 2;
    if (transport == kAudioDeviceTransportTypeVirtual) return 3;
    if (transport == kAudioDeviceTransportTypeAggregate) return 4;
    if (transport == kAudioDeviceTransportTypeHDMI) return 5;
    if (transport == kAudioDeviceTransportTypeDisplayPort) return 6;
    if (transport == kAudioDeviceTransportTypeAirPlay) return 7;
    if (transport == kAudioDeviceTransportTypeThunderbolt) return 8;
    if (transport == kAudioDeviceTransportTypeFireWire) return 9;
    if (transport == kAudioDeviceTransportTypePCI) return 10;
    return 255;
}

static OSStatus channel_count(AudioObjectID device, AudioObjectPropertyScope scope,
                              uint32_t *channels) {
    *channels = 0;
    AudioObjectPropertyAddress address = {
        kAudioDevicePropertyStreamConfiguration,
        scope,
        kAudioObjectPropertyElementMain,
    };
    UInt32 size = 0;
    OSStatus status = AudioObjectGetPropertyDataSize(device, &address, 0, NULL, &size);
    if (status != noErr) {
        return status;
    }
    if (size == 0) {
        return noErr;
    }
    AudioBufferList *list = (AudioBufferList *)malloc(size);
    if (!list) {
        return memFullErr;
    }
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

static void fill_sample_rates(AudioObjectID device, NFDeviceInfo *info) {
    info->sample_rate_count = 0;
    AudioObjectPropertyAddress address = {
        kAudioDevicePropertyAvailableNominalSampleRates,
        kAudioObjectPropertyScopeGlobal,
        kAudioObjectPropertyElementMain,
    };
    UInt32 size = 0;
    if (AudioObjectGetPropertyDataSize(device, &address, 0, NULL, &size) != noErr || size == 0) {
        return;
    }
    const uint32_t count = size / (UInt32)sizeof(AudioValueRange);
    if (count == 0) {
        return;
    }
    AudioValueRange *ranges = (AudioValueRange *)malloc(size);
    if (!ranges) {
        return;
    }
    if (AudioObjectGetPropertyData(device, &address, 0, NULL, &size, ranges) != noErr) {
        free(ranges);
        return;
    }
    for (uint32_t index = 0; index < count; index++) {
        double candidates[2] = {ranges[index].mMinimum, ranges[index].mMaximum};
        for (int candidate = 0; candidate < 2; candidate++) {
            double rate = candidates[candidate];
            if (!(rate > 0.0) || info->sample_rate_count >= NF_DEVICE_RATE_MAX) {
                continue;
            }
            bool duplicate = false;
            for (uint32_t existing = 0; existing < info->sample_rate_count; existing++) {
                if (fabs(info->sample_rates[existing] - rate) < 0.5) {
                    duplicate = true;
                    break;
                }
            }
            if (!duplicate) {
                info->sample_rates[info->sample_rate_count++] = rate;
            }
        }
    }
    free(ranges);
    for (uint32_t left = 0; left < info->sample_rate_count; left++) {
        for (uint32_t right = left + 1; right < info->sample_rate_count; right++) {
            if (info->sample_rates[right] < info->sample_rates[left]) {
                double swap = info->sample_rates[left];
                info->sample_rates[left] = info->sample_rates[right];
                info->sample_rates[right] = swap;
            }
        }
    }
}

typedef struct {
    AudioObjectPropertySelector selector;
    AudioObjectPropertyScope scope;
    AudioObjectPropertyElement element;
    const char *path;
} NFVolumeAddress;

static bool resolve_volume(AudioObjectID device, NFVolumeAddress *out) {
    AudioObjectPropertyAddress device_address = {
        kAudioDevicePropertyVolumeScalar,
        kAudioObjectPropertyScopeOutput,
        kAudioObjectPropertyElementMain,
    };
    if (AudioObjectHasProperty(device, &device_address)) {
        out->selector = kAudioDevicePropertyVolumeScalar;
        out->scope = kAudioObjectPropertyScopeOutput;
        out->element = kAudioObjectPropertyElementMain;
        out->path = "hardware";
        return true;
    }
    AudioObjectPropertyAddress virtual_address = {
        kAudioHardwareServiceDeviceProperty_VirtualMainVolume,
        kAudioObjectPropertyScopeGlobal,
        kAudioObjectPropertyElementMain,
    };
    if (AudioObjectHasProperty(device, &virtual_address)) {
        out->selector = kAudioHardwareServiceDeviceProperty_VirtualMainVolume;
        out->scope = kAudioObjectPropertyScopeGlobal;
        out->element = kAudioObjectPropertyElementMain;
        out->path = "virtualMain";
        return true;
    }
    return false;
}

static bool volume_settable(AudioObjectID device, const NFVolumeAddress *volume) {
    AudioObjectPropertyAddress address = {volume->selector, volume->scope, volume->element};
    Boolean settable = false;
    return AudioObjectIsPropertySettable(device, &address, &settable) == noErr && settable;
}

static bool read_volume(AudioObjectID device, const NFVolumeAddress *volume, float *level) {
    AudioObjectPropertyAddress address = {volume->selector, volume->scope, volume->element};
    UInt32 size = sizeof(float);
    return AudioObjectGetPropertyData(device, &address, 0, NULL, &size, level) == noErr;
}

static bool write_volume(AudioObjectID device, const NFVolumeAddress *volume, float level) {
    AudioObjectPropertyAddress address = {volume->selector, volume->scope, volume->element};
    return AudioObjectSetPropertyData(device, &address, 0, NULL, sizeof(float), &level) == noErr;
}

static void fill_volume(AudioObjectID device, NFDeviceInfo *info) {
    NFVolumeAddress volume;
    if (!resolve_volume(device, &volume)) {
        info->has_volume = 0;
        info->volume_settable = 0;
        return;
    }
    float level = 0.0f;
    if (!read_volume(device, &volume, &level) || !isfinite(level)) {
        info->has_volume = 0;
        info->volume_settable = 0;
        return;
    }
    info->has_volume = 1;
    info->volume = level;
    info->volume_settable = volume_settable(device, &volume) ? 1 : 0;
    strlcpy(info->volume_path, volume.path, sizeof(info->volume_path));
}

static void fill_mute(AudioObjectID device, NFDeviceInfo *info) {
    AudioObjectPropertyAddress address = {
        kAudioDevicePropertyMute,
        kAudioObjectPropertyScopeOutput,
        kAudioObjectPropertyElementMain,
    };
    if (!AudioObjectHasProperty(device, &address)) {
        info->has_mute = 0;
        info->mute_settable = 0;
        return;
    }
    UInt32 muted = 2;
    UInt32 size = sizeof(UInt32);
    if (AudioObjectGetPropertyData(device, &address, 0, NULL, &size, &muted) != noErr || muted > 1) {
        info->has_mute = 0;
        info->mute_settable = 0;
        return;
    }
    Boolean settable = false;
    OSStatus status = AudioObjectIsPropertySettable(device, &address, &settable);
    info->has_mute = 1;
    info->muted = (uint8_t)muted;
    info->mute_settable = (status == noErr && settable) ? 1 : 0;
}

static OSStatus fill_device(AudioObjectID device, AudioObjectID default_output,
                            AudioObjectID default_input, NFDeviceInfo *info) {
    CFStringRef uid = NULL;
    OSStatus status = get_cfstring(device, kAudioDevicePropertyDeviceUID,
                                   kAudioObjectPropertyScopeGlobal, &uid);
    if (status != noErr || !uid) {
        return status == noErr ? paramErr : status;
    }
    NSString *uid_string = (__bridge_transfer NSString *)uid;
    strlcpy(info->uid, uid_string.UTF8String ?: "", sizeof(info->uid));

    CFStringRef name = NULL;
    status = get_cfstring(device, kAudioObjectPropertyName, kAudioObjectPropertyScopeGlobal, &name);
    if (status == noErr && name) {
        NSString *name_string = (__bridge_transfer NSString *)name;
        strlcpy(info->name, name_string.UTF8String ?: info->uid, sizeof(info->name));
    } else {
        strlcpy(info->name, info->uid, sizeof(info->name));
    }

    info->transport = transport_code(device);
    channel_count(device, kAudioObjectPropertyScopeOutput, &info->output_channels);
    channel_count(device, kAudioObjectPropertyScopeInput, &info->input_channels);

    double rate = 0.0;
    if (get_double(device, kAudioDevicePropertyNominalSampleRate,
                   kAudioObjectPropertyScopeGlobal, &rate) == noErr) {
        info->nominal_sample_rate = rate;
    }
    fill_sample_rates(device, info);

    UInt32 alive = 0;
    info->alive = (get_uint32(device, kAudioDevicePropertyDeviceIsAlive,
                              kAudioObjectPropertyScopeGlobal, &alive) == noErr && alive != 0)
                      ? 1
                      : 0;
    info->is_default_output = device == default_output ? 1 : 0;
    info->is_default_input = device == default_input ? 1 : 0;
    fill_volume(device, info);
    fill_mute(device, info);
    return noErr;
}

static OSStatus current_default(AudioObjectPropertySelector selector, AudioObjectID *device) {
    AudioObjectPropertyAddress address = {
        selector,
        kAudioObjectPropertyScopeGlobal,
        kAudioObjectPropertyElementMain,
    };
    UInt32 size = sizeof(AudioObjectID);
    return AudioObjectGetPropertyData(kAudioObjectSystemObject, &address, 0, NULL, &size, device);
}

int nf_devices_list(NFDeviceInfo *out, uint32_t capacity, uint32_t *count, char *err,
                    size_t err_len) {
    if (!out || !count) {
        set_error(err, err_len, "null output buffer");
        return 5;
    }
    @autoreleasepool {
        AudioObjectPropertyAddress address = {
            kAudioHardwarePropertyDevices,
            kAudioObjectPropertyScopeGlobal,
            kAudioObjectPropertyElementMain,
        };
        UInt32 size = 0;
        OSStatus status = AudioObjectGetPropertyDataSize(kAudioObjectSystemObject, &address, 0,
                                                         NULL, &size);
        if (status != noErr) {
            set_error(err, err_len, "cannot read the Core Audio device list");
            return 1;
        }
        const uint32_t total = size / (UInt32)sizeof(AudioObjectID);
        *count = total;
        if (total > capacity) {
            return 0;
        }
        if (total == 0) {
            return 0;
        }
        AudioObjectID *devices = (AudioObjectID *)malloc(size);
        if (!devices) {
            set_error(err, err_len, "out of memory");
            return 1;
        }
        status = AudioObjectGetPropertyData(kAudioObjectSystemObject, &address, 0, NULL, &size,
                                            devices);
        if (status != noErr) {
            free(devices);
            set_error(err, err_len, "cannot read the Core Audio device list");
            return 1;
        }
        AudioObjectID default_output = kAudioObjectUnknown;
        AudioObjectID default_input = kAudioObjectUnknown;
        current_default(kAudioHardwarePropertyDefaultOutputDevice, &default_output);
        current_default(kAudioHardwarePropertyDefaultInputDevice, &default_input);

        uint32_t written = 0;
        for (uint32_t index = 0; index < total; index++) {
            NFDeviceInfo info;
            memset(&info, 0, sizeof(info));
            if (fill_device(devices[index], default_output, default_input, &info) == noErr) {
                out[written++] = info;
            }
        }
        free(devices);
        *count = written;
        return 0;
    }
}

int nf_devices_default_output_uid(char *out, size_t out_len, char *err, size_t err_len) {
    if (!out || out_len == 0) {
        set_error(err, err_len, "null output buffer");
        return 5;
    }
    @autoreleasepool {
        AudioObjectID device = kAudioObjectUnknown;
        if (current_default(kAudioHardwarePropertyDefaultOutputDevice, &device) != noErr ||
            device == kAudioObjectUnknown) {
            out[0] = '\0';
            return 0;
        }
        CFStringRef uid = NULL;
        if (get_cfstring(device, kAudioDevicePropertyDeviceUID, kAudioObjectPropertyScopeGlobal,
                         &uid) != noErr ||
            !uid) {
            set_error(err, err_len, "cannot read the default output UID");
            return 1;
        }
        NSString *value = (__bridge_transfer NSString *)uid;
        strlcpy(out, value.UTF8String ?: "", out_len);
        return 0;
    }
}

int nf_devices_set_default_output(const char *uid, char *err, size_t err_len) {
    if (!uid || uid[0] == '\0') {
        set_error(err, err_len, "device UID is empty");
        return 5;
    }
    @autoreleasepool {
        AudioObjectID device = kAudioObjectUnknown;
        if (!device_for_uid(uid, &device)) {
            set_error(err, err_len, "audio device not found");
            return 3;
        }
        AudioObjectPropertyAddress address = {
            kAudioHardwarePropertyDefaultOutputDevice,
            kAudioObjectPropertyScopeGlobal,
            kAudioObjectPropertyElementMain,
        };
        OSStatus status = AudioObjectSetPropertyData(kAudioObjectSystemObject, &address, 0, NULL,
                                                     sizeof(AudioObjectID), &device);
        if (status != noErr) {
            set_error(err, err_len, "Core Audio rejected the default output change");
            return 1;
        }
        return 0;
    }
}

int nf_devices_get_volume(const char *uid, float *out_level, uint8_t *out_present,
                          uint8_t *out_settable, char *out_path, size_t path_len, char *err,
                          size_t err_len) {
    if (!out_level || !out_present || !out_settable) {
        set_error(err, err_len, "null output buffer");
        return 5;
    }
    @autoreleasepool {
        AudioObjectID device = kAudioObjectUnknown;
        if (!device_for_uid(uid, &device)) {
            set_error(err, err_len, "audio device not found");
            return 3;
        }
        NFVolumeAddress volume;
        if (!resolve_volume(device, &volume)) {
            *out_present = 0;
            *out_settable = 0;
            return 0;
        }
        float level = 0.0f;
        if (!read_volume(device, &volume, &level) || !isfinite(level)) {
            *out_present = 0;
            *out_settable = 0;
            return 0;
        }
        *out_present = 1;
        *out_level = level;
        *out_settable = volume_settable(device, &volume) ? 1 : 0;
        if (out_path && path_len > 0) {
            strlcpy(out_path, volume.path, path_len);
        }
        return 0;
    }
}

int nf_devices_set_volume(const char *uid, float level, char *err, size_t err_len) {
    if (!(level >= 0.0f && level <= 1.0f)) {
        set_error(err, err_len, "volume must be between 0 and 1");
        return 5;
    }
    @autoreleasepool {
        AudioObjectID device = kAudioObjectUnknown;
        if (!device_for_uid(uid, &device)) {
            set_error(err, err_len, "audio device not found");
            return 3;
        }
        NFVolumeAddress volume;
        if (!resolve_volume(device, &volume)) {
            set_error(err, err_len, "this device exposes no volume control");
            return 4;
        }
        if (!volume_settable(device, &volume)) {
            set_error(err, err_len, "this device reports volume read-only");
            return 4;
        }
        if (!write_volume(device, &volume, level)) {
            set_error(err, err_len, "Core Audio rejected the volume write");
            return 1;
        }
        float observed = 0.0f;
        if (!read_volume(device, &volume, &observed) || !isfinite(observed) ||
            fabsf(observed - level) > 0.005f) {
            set_error(err, err_len, "volume read-back did not match the requested level");
            return 1;
        }
        return 0;
    }
}

int nf_devices_get_mute(const char *uid, uint8_t *out_muted, uint8_t *out_present,
                        uint8_t *out_settable, char *err, size_t err_len) {
    if (!out_muted || !out_present || !out_settable) {
        set_error(err, err_len, "null output buffer");
        return 5;
    }
    @autoreleasepool {
        AudioObjectID device = kAudioObjectUnknown;
        if (!device_for_uid(uid, &device)) {
            set_error(err, err_len, "audio device not found");
            return 3;
        }
        AudioObjectPropertyAddress address = {
            kAudioDevicePropertyMute,
            kAudioObjectPropertyScopeOutput,
            kAudioObjectPropertyElementMain,
        };
        if (!AudioObjectHasProperty(device, &address)) {
            *out_present = 0;
            *out_settable = 0;
            return 0;
        }
        UInt32 muted = 2;
        UInt32 size = sizeof(UInt32);
        if (AudioObjectGetPropertyData(device, &address, 0, NULL, &size, &muted) != noErr ||
            muted > 1) {
            *out_present = 0;
            *out_settable = 0;
            return 0;
        }
        Boolean settable = false;
        OSStatus status = AudioObjectIsPropertySettable(device, &address, &settable);
        *out_present = 1;
        *out_muted = (uint8_t)muted;
        *out_settable = (status == noErr && settable) ? 1 : 0;
        return 0;
    }
}

int nf_devices_set_mute(const char *uid, uint8_t muted, char *err, size_t err_len) {
    @autoreleasepool {
        AudioObjectID device = kAudioObjectUnknown;
        if (!device_for_uid(uid, &device)) {
            set_error(err, err_len, "audio device not found");
            return 3;
        }
        AudioObjectPropertyAddress address = {
            kAudioDevicePropertyMute,
            kAudioObjectPropertyScopeOutput,
            kAudioObjectPropertyElementMain,
        };
        if (!AudioObjectHasProperty(device, &address)) {
            set_error(err, err_len, "this device exposes no output mute");
            return 4;
        }
        Boolean settable = false;
        OSStatus status = AudioObjectIsPropertySettable(device, &address, &settable);
        if (status != noErr || !settable) {
            set_error(err, err_len, "this device reports mute read-only");
            return 4;
        }
        UInt32 value = muted ? 1 : 0;
        status = AudioObjectSetPropertyData(device, &address, 0, NULL, sizeof(UInt32), &value);
        if (status != noErr) {
            set_error(err, err_len, "Core Audio rejected the mute write");
            return 1;
        }
        UInt32 observed = 2;
        UInt32 size = sizeof(UInt32);
        if (AudioObjectGetPropertyData(device, &address, 0, NULL, &size, &observed) != noErr ||
            observed != value) {
            set_error(err, err_len, "mute read-back did not match the requested state");
            return 1;
        }
        return 0;
    }
}

int nf_devices_set_sample_rate(const char *uid, double rate, char *err, size_t err_len) {
    if (!(rate > 0.0)) {
        set_error(err, err_len, "sample rate must be positive");
        return 5;
    }
    @autoreleasepool {
        AudioObjectID device = kAudioObjectUnknown;
        if (!device_for_uid(uid, &device)) {
            set_error(err, err_len, "audio device not found");
            return 3;
        }
        AudioObjectPropertyAddress address = {
            kAudioDevicePropertyNominalSampleRate,
            kAudioObjectPropertyScopeGlobal,
            kAudioObjectPropertyElementMain,
        };
        if (!AudioObjectHasProperty(device, &address)) {
            set_error(err, err_len, "this device exposes no nominal sample rate");
            return 4;
        }
        Boolean settable = false;
        OSStatus status = AudioObjectIsPropertySettable(device, &address, &settable);
        if (status != noErr || !settable) {
            set_error(err, err_len, "this device reports its sample rate read-only");
            return 4;
        }

        AudioObjectPropertyAddress rates_address = {
            kAudioDevicePropertyAvailableNominalSampleRates,
            kAudioObjectPropertyScopeGlobal,
            kAudioObjectPropertyElementMain,
        };
        UInt32 size = 0;
        bool supported = false;
        if (AudioObjectGetPropertyDataSize(device, &rates_address, 0, NULL, &size) == noErr &&
            size >= sizeof(AudioValueRange)) {
            const uint32_t count = size / (UInt32)sizeof(AudioValueRange);
            AudioValueRange *ranges = (AudioValueRange *)malloc(size);
            if (ranges &&
                AudioObjectGetPropertyData(device, &rates_address, 0, NULL, &size, ranges) ==
                    noErr) {
                for (uint32_t index = 0; index < count; index++) {
                    if (rate >= ranges[index].mMinimum - 0.5 &&
                        rate <= ranges[index].mMaximum + 0.5) {
                        supported = true;
                        break;
                    }
                }
            }
            free(ranges);
        }
        if (!supported) {
            set_error(err, err_len, "the requested sample rate is not offered by this device");
            return 4;
        }

        status = AudioObjectSetPropertyData(device, &address, 0, NULL, sizeof(double), &rate);
        if (status != noErr) {
            set_error(err, err_len, "Core Audio rejected the sample-rate write");
            return 1;
        }

        for (int attempt = 0; attempt < 100; attempt++) {
            double observed = 0.0;
            if (get_double(device, kAudioDevicePropertyNominalSampleRate,
                           kAudioObjectPropertyScopeGlobal, &observed) == noErr &&
                fabs(observed - rate) < 0.5) {
                return 0;
            }
            usleep(20 * 1000);
        }
        set_error(err, err_len, "the device did not settle on the requested sample rate");
        return 1;
    }
}

bool nf_devices_process_listing_supported(void) {
    if (@available(macOS 14.4, *)) {
        return true;
    }
    return false;
}

bool nf_devices_exclusion_supported(void) {
    // Excluding a process needs both the process object list and a process
    // tap description, so it shares the same floor as listing. The Rust side
    // only advertises exclusions when this is true.
    if (@available(macOS 14.4, *)) {
        return true;
    }
    return false;
}

int nf_devices_list_processes(NFProcessInfo *out, uint32_t capacity, uint32_t *count, char *err,
                              size_t err_len) {
    if (!out || !count) {
        set_error(err, err_len, "null output buffer");
        return 5;
    }
    if (@available(macOS 14.4, *)) {
        @autoreleasepool {
            AudioObjectPropertyAddress address = {
                kAudioHardwarePropertyProcessObjectList,
                kAudioObjectPropertyScopeGlobal,
                kAudioObjectPropertyElementMain,
            };
            UInt32 size = 0;
            OSStatus status = AudioObjectGetPropertyDataSize(kAudioObjectSystemObject, &address, 0,
                                                             NULL, &size);
            if (status != noErr) {
                set_error(err, err_len, "cannot read the Core Audio process list");
                return 1;
            }
            const uint32_t total = size / (UInt32)sizeof(AudioObjectID);
            *count = total;
            if (total > capacity) {
                return 0;
            }
            if (total == 0) {
                return 0;
            }
            AudioObjectID *processes = (AudioObjectID *)malloc(size);
            if (!processes) {
                set_error(err, err_len, "out of memory");
                return 1;
            }
            status = AudioObjectGetPropertyData(kAudioObjectSystemObject, &address, 0, NULL, &size,
                                                processes);
            if (status != noErr) {
                free(processes);
                set_error(err, err_len, "cannot read the Core Audio process list");
                return 1;
            }
            uint32_t written = 0;
            for (uint32_t index = 0; index < total; index++) {
                AudioObjectID process = processes[index];
                CFStringRef bundle = NULL;
                if (get_cfstring(process, kAudioProcessPropertyBundleID,
                                 kAudioObjectPropertyScopeGlobal, &bundle) != noErr ||
                    !bundle) {
                    continue;
                }
                NSString *bundle_string = (__bridge_transfer NSString *)bundle;
                const char *bundle_id = bundle_string.UTF8String;
                if (!bundle_id || bundle_id[0] == '\0') {
                    continue;
                }

                NFProcessInfo info;
                memset(&info, 0, sizeof(info));
                info.object_id = (uint32_t)process;
                strlcpy(info.bundle_id, bundle_id, sizeof(info.bundle_id));

                UInt32 pid = 0;
                if (get_uint32(process, kAudioProcessPropertyPID, kAudioObjectPropertyScopeGlobal,
                               &pid) == noErr) {
                    info.pid = (int32_t)pid;
                }
                UInt32 running_output = 0;
                UInt32 running_input = 0;
                get_uint32(process, kAudioProcessPropertyIsRunningOutput,
                           kAudioObjectPropertyScopeGlobal, &running_output);
                get_uint32(process, kAudioProcessPropertyIsRunningInput,
                           kAudioObjectPropertyScopeGlobal, &running_input);
                info.running_output = running_output ? 1 : 0;
                info.running_input = running_input ? 1 : 0;

                NSRunningApplication *application =
                    [NSRunningApplication runningApplicationWithProcessIdentifier:(pid_t)pid];
                NSString *localized = application.localizedName;
                if (localized.length > 0) {
                    strlcpy(info.name, localized.UTF8String, sizeof(info.name));
                } else {
                    strlcpy(info.name, bundle_id, sizeof(info.name));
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

static OSStatus device_listener(AudioObjectID object, UInt32 count,
                                const AudioObjectPropertyAddress addresses[], void *client_data) {
    (void)object;
    (void)client_data;
    bool seen[3] = {false, false, false};
    for (UInt32 index = 0; index < count; index++) {
        uint32_t kind = 0;
        if (addresses[index].mSelector == kAudioHardwarePropertyDefaultOutputDevice) {
            kind = 1;
        } else if (addresses[index].mSelector == kAudioHardwarePropertyDefaultInputDevice) {
            kind = 2;
        } else {
            kind = 0;
        }
        if (!seen[kind]) {
            seen[kind] = true;
            if (g_device_event) {
                g_device_event(kind, g_device_event_context);
            }
        }
    }
    return noErr;
}

int nf_devices_monitor_start(NFDeviceEventFn callback, void *context, char *err, size_t err_len) {
    if (!callback) {
        set_error(err, err_len, "null callback");
        return 5;
    }
    if (g_device_event) {
        set_error(err, err_len, "a device monitor is already running");
        return 1;
    }
    g_device_event = callback;
    g_device_event_context = context;
    g_listener_count = 0;

    g_listener_addresses[0] = (AudioObjectPropertyAddress){
        kAudioHardwarePropertyDevices,
        kAudioObjectPropertyScopeGlobal,
        kAudioObjectPropertyElementMain,
    };
    g_listener_addresses[1] = (AudioObjectPropertyAddress){
        kAudioHardwarePropertyDefaultOutputDevice,
        kAudioObjectPropertyScopeGlobal,
        kAudioObjectPropertyElementMain,
    };
    g_listener_addresses[2] = (AudioObjectPropertyAddress){
        kAudioHardwarePropertyDefaultInputDevice,
        kAudioObjectPropertyScopeGlobal,
        kAudioObjectPropertyElementMain,
    };

    for (uint32_t index = 0; index < 3; index++) {
        OSStatus status = AudioObjectAddPropertyListener(
            kAudioObjectSystemObject, &g_listener_addresses[index], device_listener, NULL);
        if (status != noErr) {
            for (uint32_t remove = 0; remove < g_listener_count; remove++) {
                AudioObjectRemovePropertyListener(kAudioObjectSystemObject,
                                                  &g_listener_addresses[remove], device_listener,
                                                  NULL);
            }
            g_listener_count = 0;
            g_device_event = NULL;
            g_device_event_context = NULL;
            set_error(err, err_len, "cannot register Core Audio device listeners");
            return 1;
        }
        g_listener_count++;
    }
    return 0;
}

void nf_devices_monitor_stop(void) {
    for (uint32_t index = 0; index < g_listener_count; index++) {
        AudioObjectRemovePropertyListener(kAudioObjectSystemObject, &g_listener_addresses[index],
                                          device_listener, NULL);
    }
    g_listener_count = 0;
    g_device_event = NULL;
    g_device_event_context = NULL;
}
