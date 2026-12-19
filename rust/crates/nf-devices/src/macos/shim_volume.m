// Volume and mute properties of Core Audio output devices.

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


bool nf_dev_resolve_volume(AudioObjectID device, NFVolumeAddress *out) {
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

bool nf_dev_volume_settable(AudioObjectID device, const NFVolumeAddress *volume) {
    AudioObjectPropertyAddress address = {volume->selector, volume->scope, volume->element};
    Boolean settable = false;
    return AudioObjectIsPropertySettable(device, &address, &settable) == noErr && settable;
}

bool nf_dev_read_volume(AudioObjectID device, const NFVolumeAddress *volume, float *level) {
    AudioObjectPropertyAddress address = {volume->selector, volume->scope, volume->element};
    UInt32 size = sizeof(float);
    return AudioObjectGetPropertyData(device, &address, 0, NULL, &size, level) == noErr;
}

bool nf_dev_write_volume(AudioObjectID device, const NFVolumeAddress *volume, float level) {
    AudioObjectPropertyAddress address = {volume->selector, volume->scope, volume->element};
    return AudioObjectSetPropertyData(device, &address, 0, NULL, sizeof(float), &level) == noErr;
}

void nf_dev_fill_volume(AudioObjectID device, NFDeviceInfo *info) {
    NFVolumeAddress volume;
    if (!nf_dev_resolve_volume(device, &volume)) {
        info->has_volume = 0;
        info->volume_settable = 0;
        return;
    }
    float level = 0.0f;
    if (!nf_dev_read_volume(device, &volume, &level) || !isfinite(level)) {
        info->has_volume = 0;
        info->volume_settable = 0;
        return;
    }
    info->has_volume = 1;
    info->volume = level;
    info->volume_settable = nf_dev_volume_settable(device, &volume) ? 1 : 0;
    strlcpy(info->volume_path, volume.path, sizeof(info->volume_path));
}

void nf_dev_fill_mute(AudioObjectID device, NFDeviceInfo *info) {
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


int nf_devices_get_volume(const char *uid, float *out_level, uint8_t *out_present,
                          uint8_t *out_settable, char *out_path, size_t path_len, char *err,
                          size_t err_len) {
    if (!out_level || !out_present || !out_settable) {
        nf_dev_set_error(err, err_len, "null output buffer");
        return 5;
    }
    @autoreleasepool {
        AudioObjectID device = kAudioObjectUnknown;
        if (!nf_dev_device_for_uid(uid, &device)) {
            nf_dev_set_error(err, err_len, "audio device not found");
            return 3;
        }
        NFVolumeAddress volume;
        if (!nf_dev_resolve_volume(device, &volume)) {
            *out_present = 0;
            *out_settable = 0;
            return 0;
        }
        float level = 0.0f;
        if (!nf_dev_read_volume(device, &volume, &level) || !isfinite(level)) {
            *out_present = 0;
            *out_settable = 0;
            return 0;
        }
        *out_present = 1;
        *out_level = level;
        *out_settable = nf_dev_volume_settable(device, &volume) ? 1 : 0;
        if (out_path && path_len > 0) {
            strlcpy(out_path, volume.path, path_len);
        }
        return 0;
    }
}

int nf_devices_set_volume(const char *uid, float level, char *err, size_t err_len) {
    if (!(level >= 0.0f && level <= 1.0f)) {
        nf_dev_set_error(err, err_len, "volume must be between 0 and 1");
        return 5;
    }
    @autoreleasepool {
        AudioObjectID device = kAudioObjectUnknown;
        if (!nf_dev_device_for_uid(uid, &device)) {
            nf_dev_set_error(err, err_len, "audio device not found");
            return 3;
        }
        NFVolumeAddress volume;
        if (!nf_dev_resolve_volume(device, &volume)) {
            nf_dev_set_error(err, err_len, "this device exposes no volume control");
            return 4;
        }
        if (!nf_dev_volume_settable(device, &volume)) {
            nf_dev_set_error(err, err_len, "this device reports volume read-only");
            return 4;
        }
        if (!nf_dev_write_volume(device, &volume, level)) {
            nf_dev_set_error(err, err_len, "Core Audio rejected the volume write");
            return 1;
        }
        float observed = 0.0f;
        if (!nf_dev_read_volume(device, &volume, &observed) || !isfinite(observed) ||
            fabsf(observed - level) > 0.005f) {
            nf_dev_set_error(err, err_len, "volume read-back did not match the requested level");
            return 1;
        }
        return 0;
    }
}

int nf_devices_get_mute(const char *uid, uint8_t *out_muted, uint8_t *out_present,
                        uint8_t *out_settable, char *err, size_t err_len) {
    if (!out_muted || !out_present || !out_settable) {
        nf_dev_set_error(err, err_len, "null output buffer");
        return 5;
    }
    @autoreleasepool {
        AudioObjectID device = kAudioObjectUnknown;
        if (!nf_dev_device_for_uid(uid, &device)) {
            nf_dev_set_error(err, err_len, "audio device not found");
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
        if (!nf_dev_device_for_uid(uid, &device)) {
            nf_dev_set_error(err, err_len, "audio device not found");
            return 3;
        }
        AudioObjectPropertyAddress address = {
            kAudioDevicePropertyMute,
            kAudioObjectPropertyScopeOutput,
            kAudioObjectPropertyElementMain,
        };
        if (!AudioObjectHasProperty(device, &address)) {
            nf_dev_set_error(err, err_len, "this device exposes no output mute");
            return 4;
        }
        Boolean settable = false;
        OSStatus status = AudioObjectIsPropertySettable(device, &address, &settable);
        if (status != noErr || !settable) {
            nf_dev_set_error(err, err_len, "this device reports mute read-only");
            return 4;
        }
        UInt32 value = muted ? 1 : 0;
        status = AudioObjectSetPropertyData(device, &address, 0, NULL, sizeof(UInt32), &value);
        if (status != noErr) {
            nf_dev_set_error(err, err_len, "Core Audio rejected the mute write");
            return 1;
        }
        UInt32 observed = 2;
        UInt32 size = sizeof(UInt32);
        if (AudioObjectGetPropertyData(device, &address, 0, NULL, &size, &observed) != noErr ||
            observed != value) {
            nf_dev_set_error(err, err_len, "mute read-back did not match the requested state");
            return 1;
        }
        return 0;
    }
}
