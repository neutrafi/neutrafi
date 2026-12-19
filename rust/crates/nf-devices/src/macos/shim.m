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

#include "shim_private.h"


void nf_dev_set_error(char *err, size_t err_len, const char *message) {
    if (err && err_len > 0) {
        snprintf(err, err_len, "%s", message);
    }
}

OSStatus nf_dev_get_uint32(AudioObjectID object, AudioObjectPropertySelector selector,
                           AudioObjectPropertyScope scope, UInt32 *value) {
    AudioObjectPropertyAddress address = {selector, scope, kAudioObjectPropertyElementMain};
    UInt32 size = sizeof(UInt32);
    return AudioObjectGetPropertyData(object, &address, 0, NULL, &size, value);
}

OSStatus nf_dev_get_double(AudioObjectID object, AudioObjectPropertySelector selector,
                           AudioObjectPropertyScope scope, double *value) {
    AudioObjectPropertyAddress address = {selector, scope, kAudioObjectPropertyElementMain};
    UInt32 size = sizeof(double);
    return AudioObjectGetPropertyData(object, &address, 0, NULL, &size, value);
}

OSStatus nf_dev_get_cfstring(AudioObjectID object, AudioObjectPropertySelector selector,
                             AudioObjectPropertyScope scope, CFStringRef *value) {
    AudioObjectPropertyAddress address = {selector, scope, kAudioObjectPropertyElementMain};
    UInt32 size = sizeof(CFStringRef);
    return AudioObjectGetPropertyData(object, &address, 0, NULL, &size, value);
}

bool nf_dev_device_for_uid(const char *uid, AudioObjectID *device) {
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

uint32_t nf_dev_transport_code(AudioObjectID device) {
    UInt32 transport = 0;
    if (nf_dev_get_uint32(device, kAudioDevicePropertyTransportType,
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

OSStatus nf_dev_channel_count(AudioObjectID device, AudioObjectPropertyScope scope,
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

void nf_dev_fill_sample_rates(AudioObjectID device, NFDeviceInfo *info) {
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


static OSStatus fill_device(AudioObjectID device, AudioObjectID default_output,
                            AudioObjectID default_input, NFDeviceInfo *info) {
    CFStringRef uid = NULL;
    OSStatus status = nf_dev_get_cfstring(device, kAudioDevicePropertyDeviceUID,
                                   kAudioObjectPropertyScopeGlobal, &uid);
    if (status != noErr || !uid) {
        return status == noErr ? paramErr : status;
    }
    NSString *uid_string = (__bridge_transfer NSString *)uid;
    strlcpy(info->uid, uid_string.UTF8String ?: "", sizeof(info->uid));

    CFStringRef name = NULL;
    status = nf_dev_get_cfstring(device, kAudioObjectPropertyName, kAudioObjectPropertyScopeGlobal, &name);
    if (status == noErr && name) {
        NSString *name_string = (__bridge_transfer NSString *)name;
        strlcpy(info->name, name_string.UTF8String ?: info->uid, sizeof(info->name));
    } else {
        strlcpy(info->name, info->uid, sizeof(info->name));
    }

    info->transport = nf_dev_transport_code(device);
    nf_dev_channel_count(device, kAudioObjectPropertyScopeOutput, &info->output_channels);
    nf_dev_channel_count(device, kAudioObjectPropertyScopeInput, &info->input_channels);

    double rate = 0.0;
    if (nf_dev_get_double(device, kAudioDevicePropertyNominalSampleRate,
                   kAudioObjectPropertyScopeGlobal, &rate) == noErr) {
        info->nominal_sample_rate = rate;
    }
    nf_dev_fill_sample_rates(device, info);

    UInt32 alive = 0;
    info->alive = (nf_dev_get_uint32(device, kAudioDevicePropertyDeviceIsAlive,
                              kAudioObjectPropertyScopeGlobal, &alive) == noErr && alive != 0)
                      ? 1
                      : 0;
    info->is_default_output = device == default_output ? 1 : 0;
    info->is_default_input = device == default_input ? 1 : 0;
    nf_dev_fill_volume(device, info);
    nf_dev_fill_mute(device, info);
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
        nf_dev_set_error(err, err_len, "null output buffer");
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
            nf_dev_set_error(err, err_len, "cannot read the Core Audio device list");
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
            nf_dev_set_error(err, err_len, "out of memory");
            return 1;
        }
        status = AudioObjectGetPropertyData(kAudioObjectSystemObject, &address, 0, NULL, &size,
                                            devices);
        if (status != noErr) {
            free(devices);
            nf_dev_set_error(err, err_len, "cannot read the Core Audio device list");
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
        nf_dev_set_error(err, err_len, "null output buffer");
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
        if (nf_dev_get_cfstring(device, kAudioDevicePropertyDeviceUID, kAudioObjectPropertyScopeGlobal,
                         &uid) != noErr ||
            !uid) {
            nf_dev_set_error(err, err_len, "cannot read the default output UID");
            return 1;
        }
        NSString *value = (__bridge_transfer NSString *)uid;
        strlcpy(out, value.UTF8String ?: "", out_len);
        return 0;
    }
}

int nf_devices_set_default_output(const char *uid, char *err, size_t err_len) {
    if (!uid || uid[0] == '\0') {
        nf_dev_set_error(err, err_len, "device UID is empty");
        return 5;
    }
    @autoreleasepool {
        AudioObjectID device = kAudioObjectUnknown;
        if (!nf_dev_device_for_uid(uid, &device)) {
            nf_dev_set_error(err, err_len, "audio device not found");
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
            nf_dev_set_error(err, err_len, "Core Audio rejected the default output change");
            return 1;
        }
        return 0;
    }
}


int nf_devices_set_sample_rate(const char *uid, double rate, char *err, size_t err_len) {
    if (!(rate > 0.0)) {
        nf_dev_set_error(err, err_len, "sample rate must be positive");
        return 5;
    }
    @autoreleasepool {
        AudioObjectID device = kAudioObjectUnknown;
        if (!nf_dev_device_for_uid(uid, &device)) {
            nf_dev_set_error(err, err_len, "audio device not found");
            return 3;
        }
        AudioObjectPropertyAddress address = {
            kAudioDevicePropertyNominalSampleRate,
            kAudioObjectPropertyScopeGlobal,
            kAudioObjectPropertyElementMain,
        };
        if (!AudioObjectHasProperty(device, &address)) {
            nf_dev_set_error(err, err_len, "this device exposes no nominal sample rate");
            return 4;
        }
        Boolean settable = false;
        OSStatus status = AudioObjectIsPropertySettable(device, &address, &settable);
        if (status != noErr || !settable) {
            nf_dev_set_error(err, err_len, "this device reports its sample rate read-only");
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
            nf_dev_set_error(err, err_len, "the requested sample rate is not offered by this device");
            return 4;
        }

        status = AudioObjectSetPropertyData(device, &address, 0, NULL, sizeof(double), &rate);
        if (status != noErr) {
            nf_dev_set_error(err, err_len, "Core Audio rejected the sample-rate write");
            return 1;
        }

        for (int attempt = 0; attempt < 100; attempt++) {
            double observed = 0.0;
            if (nf_dev_get_double(device, kAudioDevicePropertyNominalSampleRate,
                           kAudioObjectPropertyScopeGlobal, &observed) == noErr &&
                fabs(observed - rate) < 0.5) {
                return 0;
            }
            usleep(20 * 1000);
        }
        nf_dev_set_error(err, err_len, "the device did not settle on the requested sample rate");
        return 1;
    }
}
