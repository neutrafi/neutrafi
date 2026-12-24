// Device enumeration, permission and rate helpers for room measurement.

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

void nf_measure_set_error(char *err, size_t err_len, const char *message) {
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

OSStatus nf_measure_get_channel_count(AudioObjectID device, AudioObjectPropertyScope scope,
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

OSStatus nf_measure_device_for_uid(NSString *uid, AudioObjectID *device) {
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

// Add both ends of each range to the rates of `info`, each rate once. A device
// can offer more than fit. Not static, so that a test in Rust can call it.
void nf_measure_add_rates(const AudioValueRange *ranges, uint32_t count, NFMeasureDeviceInfo *info) {
    for (uint32_t index = 0; index < count; index++) {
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
            if (!duplicate && info->sample_rate_count < NF_MEASURE_RATE_MAX) {
                info->sample_rates[info->sample_rate_count++] = rate;
            }
        }
    }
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
        nf_measure_add_rates(ranges, size / (UInt32)sizeof(AudioValueRange), info);
    }
    free(ranges);
}

int nf_measure_list_inputs(NFMeasureDeviceInfo *out, uint32_t capacity, uint32_t *count,
                           char *err, size_t err_len) {
    if (!count) { nf_measure_set_error(err, err_len, "null count"); return -1; }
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
            nf_measure_set_error(err, err_len, "cannot enumerate audio devices");
            return -2;
        }
        UInt32 device_count = size / (UInt32)sizeof(AudioObjectID);
        AudioObjectID *devices = (AudioObjectID *)malloc(size);
        if (!devices) { nf_measure_set_error(err, err_len, "out of memory"); return -3; }
        status = AudioObjectGetPropertyData(kAudioObjectSystemObject, &address, 0, NULL, &size,
                                            devices);
        if (status != noErr) {
            free(devices);
            nf_measure_set_error(err, err_len, "cannot read audio device list");
            return -4;
        }

        AudioObjectID default_input = kAudioObjectUnknown;
        default_input_device(&default_input);

        uint32_t found = 0;
        bool too_many = false;
        for (UInt32 index = 0; index < device_count; index++) {
            AudioObjectID device = devices[index];
            uint32_t input_channels = 0;
            if (nf_measure_get_channel_count(device, kAudioObjectPropertyScopeInput, &input_channels) != noErr ||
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
            if (nf_measure_get_channel_count(device, kAudioObjectPropertyScopeOutput, &output_channels) !=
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
    if (!out || out_len == 0) { nf_measure_set_error(err, err_len, "null output buffer"); return -1; }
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
            nf_measure_set_error(err, err_len, "no default output device");
            return -2;
        }
        CFStringRef uid = NULL;
        if (get_string_property(device, kAudioDevicePropertyDeviceUID, &uid) != noErr || !uid) {
            nf_measure_set_error(err, err_len, "cannot read default output UID");
            return -3;
        }
        bool ok = copy_cfstring(uid, out, out_len);
        CFRelease(uid);
        if (!ok) {
            nf_measure_set_error(err, err_len, "default output UID is too long");
            return -4;
        }
    }
    return 0;
}

int nf_measure_output_channels(const char *uid, uint32_t *count, char *err, size_t err_len) {
    @autoreleasepool {
        AudioObjectID device = kAudioObjectUnknown;
        NSString *name = uid ? [NSString stringWithUTF8String:uid] : nil;
        if (!name || !count || nf_measure_device_for_uid(name, &device) != noErr ||
            device == kAudioObjectUnknown ||
            nf_measure_get_channel_count(device, kAudioObjectPropertyScopeOutput, count) != noErr) {
            nf_measure_set_error(err, err_len, "cannot read output channel count");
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

OSStatus nf_measure_set_nominal_rate(AudioObjectID device, double rate) {
    AudioObjectPropertyAddress address = {
        kAudioDevicePropertyNominalSampleRate,
        kAudioObjectPropertyScopeGlobal,
        kAudioObjectPropertyElementMain
    };
    Float64 value = rate;
    return AudioObjectSetPropertyData(device, &address, 0, NULL, sizeof(Float64), &value);
}

bool nf_measure_wait_for_rate(AudioObjectID device, double expected) {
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

uint32_t nf_measure_buffer_frame_size(AudioObjectID device) {
    UInt32 frames = 0;
    if (get_uint32_property(device, kAudioDevicePropertyBufferFrameSize,
                            kAudioObjectPropertyScopeGlobal, &frames) != noErr) {
        return 0;
    }
    return frames;
}
