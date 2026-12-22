// Buffer size and bit depth for one output device.
//
// Plain-C boundary like shim.m: Rust owns the model, this file owns the
// AudioObject calls. The bit depth is the output stream's physical format,
// which is what the device receives. Realtime audio is not touched here.

#import <CoreAudio/CoreAudio.h>
#import <Foundation/Foundation.h>

#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include "shim_private.h"

static AudioObjectPropertyAddress nf_fmt_address(AudioObjectPropertySelector selector,
                                                 AudioObjectPropertyScope scope) {
    AudioObjectPropertyAddress address = {selector, scope, kAudioObjectPropertyElementMain};
    return address;
}

// The first output stream of the device; false when it has none.
static bool nf_fmt_first_stream(AudioObjectID device, AudioStreamID *stream) {
    AudioObjectPropertyAddress address =
        nf_fmt_address(kAudioDevicePropertyStreams, kAudioObjectPropertyScopeOutput);
    UInt32 size = 0;
    if (AudioObjectGetPropertyDataSize(device, &address, 0, NULL, &size) != noErr ||
        size < sizeof(AudioStreamID)) {
        return false;
    }
    AudioStreamID *streams = malloc(size);
    bool found = streams != NULL &&
                 AudioObjectGetPropertyData(device, &address, 0, NULL, &size, streams) == noErr &&
                 size >= sizeof(AudioStreamID);
    if (found) {
        *stream = streams[0];
    }
    free(streams);
    return found;
}

// Returns the entry count and sets `*list`; the caller frees the list.
static UInt32 nf_fmt_available(AudioStreamID stream, AudioStreamRangedDescription **list) {
    AudioObjectPropertyAddress address = nf_fmt_address(
        kAudioStreamPropertyAvailablePhysicalFormats, kAudioObjectPropertyScopeGlobal);
    UInt32 size = 0;
    *list = NULL;
    if (AudioObjectGetPropertyDataSize(stream, &address, 0, NULL, &size) != noErr ||
        size < sizeof(AudioStreamRangedDescription)) {
        return 0;
    }
    AudioStreamRangedDescription *items = malloc(size);
    if (!items) {
        return 0;
    }
    if (AudioObjectGetPropertyData(stream, &address, 0, NULL, &size, items) != noErr) {
        free(items);
        return 0;
    }
    *list = items;
    return size / (UInt32)sizeof(AudioStreamRangedDescription);
}

bool nf_dev_can_replace_format(const AudioStreamBasicDescription *current,
                               const AudioStreamBasicDescription *offered) {
    return current->mFormatID == kAudioFormatLinearPCM &&
           offered->mFormatID == kAudioFormatLinearPCM &&
           offered->mChannelsPerFrame == current->mChannelsPerFrame &&
           (offered->mFormatFlags & kAudioFormatFlagIsNonMixable) ==
               (current->mFormatFlags & kAudioFormatFlagIsNonMixable);
}

// The physical format the stream runs in, when it is PCM. While an app plays an
// encoded stream (AC-3, DTS) the output has no bit depth to show or change.
static bool nf_fmt_current_pcm(AudioStreamID stream, AudioStreamBasicDescription *current) {
    AudioObjectPropertyAddress physical = nf_fmt_address(kAudioStreamPropertyPhysicalFormat,
                                                         kAudioObjectPropertyScopeGlobal);
    UInt32 size = sizeof(*current);
    return AudioObjectGetPropertyData(stream, &physical, 0, NULL, &size, current) == noErr &&
           current->mFormatID == kAudioFormatLinearPCM;
}

static uint32_t nf_fmt_frames(Float64 value) {
    if (value <= 0.0) {
        return 0;
    }
    if (value >= 4294967295.0) {
        return UINT32_MAX;
    }
    return (uint32_t)value;
}

static bool nf_fmt_settable(AudioObjectID object, AudioObjectPropertySelector selector,
                            AudioObjectPropertyScope scope) {
    AudioObjectPropertyAddress address = nf_fmt_address(selector, scope);
    Boolean settable = false;
    return AudioObjectHasProperty(object, &address) &&
           AudioObjectIsPropertySettable(object, &address, &settable) == noErr && settable;
}

int nf_devices_format(const char *uid, NFFormatInfo *out, char *err, size_t err_len) {
    memset(out, 0, sizeof(*out));
    @autoreleasepool {
        AudioObjectID device = kAudioObjectUnknown;
        if (!nf_dev_device_for_uid(uid, &device)) {
            nf_dev_set_error(err, err_len, "audio device not found");
            return 3;
        }
        nf_dev_channel_count(device, kAudioObjectPropertyScopeOutput, &out->channels);

        AudioObjectPropertyAddress buffer =
            nf_fmt_address(kAudioDevicePropertyBufferFrameSize, kAudioObjectPropertyScopeOutput);
        if (AudioObjectHasProperty(device, &buffer)) {
            if (nf_dev_get_uint32(device, kAudioDevicePropertyBufferFrameSize,
                                  kAudioObjectPropertyScopeOutput, &out->buffer_frames) == noErr) {
                out->has_buffer = 1;
            }
            out->buffer_settable =
                nf_fmt_settable(device, kAudioDevicePropertyBufferFrameSize,
                                kAudioObjectPropertyScopeOutput);
            AudioObjectPropertyAddress range = nf_fmt_address(
                kAudioDevicePropertyBufferFrameSizeRange, kAudioObjectPropertyScopeOutput);
            AudioValueRange bounds = {0.0, 0.0};
            UInt32 size = sizeof(bounds);
            if (AudioObjectGetPropertyData(device, &range, 0, NULL, &size, &bounds) == noErr) {
                out->has_buffer_range = 1;
                out->buffer_min = nf_fmt_frames(bounds.mMinimum);
                out->buffer_max = nf_fmt_frames(bounds.mMaximum);
            }
        }

        AudioStreamID stream = kAudioObjectUnknown;
        AudioStreamBasicDescription current;
        if (nf_fmt_first_stream(device, &stream) && nf_fmt_current_pcm(stream, &current)) {
            out->has_bit_depth = 1;
            out->bit_depth = current.mBitsPerChannel;
            out->bit_depth_settable = nf_fmt_settable(stream, kAudioStreamPropertyPhysicalFormat,
                                                      kAudioObjectPropertyScopeGlobal);
            AudioStreamRangedDescription *list = NULL;
            UInt32 count = nf_fmt_available(stream, &list);
            for (UInt32 index = 0; index < count; index++) {
                UInt32 bits = list[index].mFormat.mBitsPerChannel;
                bool seen = bits == 0 || !nf_dev_can_replace_format(&current, &list[index].mFormat);
                for (uint32_t known = 0; known < out->depth_count && !seen; known++) {
                    seen = out->depths[known] == bits;
                }
                if (!seen && out->depth_count < NF_FORMAT_DEPTH_MAX) {
                    out->depths[out->depth_count++] = bits;
                }
            }
            free(list);
        }
        return 0;
    }
}

int nf_devices_set_buffer_frames(const char *uid, uint32_t frames, char *err, size_t err_len) {
    if (frames == 0) {
        nf_dev_set_error(err, err_len, "buffer size must be positive");
        return 5;
    }
    @autoreleasepool {
        AudioObjectID device = kAudioObjectUnknown;
        if (!nf_dev_device_for_uid(uid, &device)) {
            nf_dev_set_error(err, err_len, "audio device not found");
            return 3;
        }
        if (!nf_fmt_settable(device, kAudioDevicePropertyBufferFrameSize,
                             kAudioObjectPropertyScopeOutput)) {
            nf_dev_set_error(err, err_len, "this device reports its buffer size read-only");
            return 4;
        }
        AudioObjectPropertyAddress address =
            nf_fmt_address(kAudioDevicePropertyBufferFrameSize, kAudioObjectPropertyScopeOutput);
        AudioObjectPropertyAddress range =
            nf_fmt_address(kAudioDevicePropertyBufferFrameSizeRange, kAudioObjectPropertyScopeOutput);
        AudioValueRange bounds = {0.0, 0.0};
        UInt32 size = sizeof(bounds);
        if (AudioObjectGetPropertyData(device, &range, 0, NULL, &size, &bounds) == noErr &&
            ((Float64)frames < bounds.mMinimum || (Float64)frames > bounds.mMaximum)) {
            nf_dev_set_error(err, err_len, "the buffer size is outside this device's range");
            return 5;
        }
        if (AudioObjectSetPropertyData(device, &address, 0, NULL, sizeof(UInt32), &frames) !=
            noErr) {
            nf_dev_set_error(err, err_len, "Core Audio rejected the buffer size change");
            return 1;
        }
        for (int attempt = 0; attempt < 100; attempt++) {
            uint32_t observed = 0;
            if (nf_dev_get_uint32(device, kAudioDevicePropertyBufferFrameSize,
                                  kAudioObjectPropertyScopeOutput, &observed) == noErr &&
                observed == frames) {
                return 0;
            }
            usleep(20 * 1000);
        }
        nf_dev_set_error(err, err_len, "the device did not settle on the requested buffer size");
        return 1;
    }
}

int nf_devices_set_bit_depth(const char *uid, uint32_t bits, char *err, size_t err_len) {
    if (bits == 0) {
        nf_dev_set_error(err, err_len, "bit depth must be positive");
        return 5;
    }
    @autoreleasepool {
        AudioObjectID device = kAudioObjectUnknown;
        if (!nf_dev_device_for_uid(uid, &device)) {
            nf_dev_set_error(err, err_len, "audio device not found");
            return 3;
        }
        AudioStreamID stream = kAudioObjectUnknown;
        if (!nf_fmt_first_stream(device, &stream)) {
            nf_dev_set_error(err, err_len, "this device has no output stream");
            return 4;
        }
        if (!nf_fmt_settable(stream, kAudioStreamPropertyPhysicalFormat,
                             kAudioObjectPropertyScopeGlobal)) {
            nf_dev_set_error(err, err_len, "this device reports its bit depth read-only");
            return 4;
        }
        AudioStreamBasicDescription current;
        if (!nf_fmt_current_pcm(stream, &current)) {
            nf_dev_set_error(err, err_len, "an app is sending encoded sound to this device");
            return 4;
        }
        double rate = 0.0;
        if (nf_dev_get_double(device, kAudioDevicePropertyNominalSampleRate,
                              kAudioObjectPropertyScopeGlobal, &rate) != noErr ||
            !(rate > 0.0)) {
            nf_dev_set_error(err, err_len, "cannot read the sample rate");
            return 1;
        }
        // Copy the offered description that matches the bit depth at the current rate.
        AudioStreamRangedDescription *list = NULL;
        UInt32 count = nf_fmt_available(stream, &list);
        AudioStreamBasicDescription chosen;
        bool found = false;
        for (UInt32 index = 0; index < count && !found; index++) {
            AudioStreamRangedDescription entry = list[index];
            if (entry.mFormat.mBitsPerChannel != bits ||
                !nf_dev_can_replace_format(&current, &entry.mFormat)) {
                continue;
            }
            if (rate < entry.mSampleRateRange.mMinimum - 0.5 ||
                rate > entry.mSampleRateRange.mMaximum + 0.5) {
                continue;
            }
            chosen = entry.mFormat;
            found = true;
        }
        free(list);
        if (!found) {
            nf_dev_set_error(err, err_len,
                             "the device does not offer that bit depth at this sample rate");
            return 4;
        }
        chosen.mSampleRate = rate;
        AudioObjectPropertyAddress physical = nf_fmt_address(kAudioStreamPropertyPhysicalFormat,
                                                             kAudioObjectPropertyScopeGlobal);
        if (AudioObjectSetPropertyData(stream, &physical, 0, NULL, sizeof(chosen), &chosen) !=
            noErr) {
            nf_dev_set_error(err, err_len, "Core Audio rejected the bit-depth change");
            return 1;
        }
        for (int attempt = 0; attempt < 100; attempt++) {
            AudioStreamBasicDescription observed;
            UInt32 size = sizeof(observed);
            if (AudioObjectGetPropertyData(stream, &physical, 0, NULL, &size, &observed) == noErr &&
                observed.mBitsPerChannel == bits) {
                return 0;
            }
            usleep(20 * 1000);
        }
        nf_dev_set_error(err, err_len, "the device did not settle on the requested bit depth");
        return 1;
    }
}
