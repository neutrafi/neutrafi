// Declarations shared by the Core Audio device sources (shim.m, shim_volume.m,
// shim_processes.m and shim_monitor.m).
#pragma once

#import <CoreAudio/CoreAudio.h>
#import <Foundation/Foundation.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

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


typedef struct {
    AudioObjectPropertySelector selector;
    AudioObjectPropertyScope scope;
    AudioObjectPropertyElement element;
    const char *path;
} NFVolumeAddress;

#define NF_FORMAT_DEPTH_MAX 8

// Buffer size and bit depth as shim_format.m reads them.
typedef struct {
    uint32_t channels;
    uint8_t has_buffer;
    uint8_t buffer_settable;
    uint32_t buffer_frames;
    uint8_t has_buffer_range;
    uint32_t buffer_min;
    uint32_t buffer_max;
    uint8_t has_bit_depth;
    uint8_t bit_depth_settable;
    uint32_t bit_depth;
    uint32_t depth_count;
    uint32_t depths[NF_FORMAT_DEPTH_MAX];
} NFFormatInfo;

void nf_dev_set_error(char *err, size_t err_len, const char *message);
OSStatus nf_dev_get_uint32(AudioObjectID object, AudioObjectPropertySelector selector, AudioObjectPropertyScope scope, UInt32 *value);
OSStatus nf_dev_get_double(AudioObjectID object, AudioObjectPropertySelector selector, AudioObjectPropertyScope scope, double *value);
OSStatus nf_dev_get_cfstring(AudioObjectID object, AudioObjectPropertySelector selector, AudioObjectPropertyScope scope, CFStringRef *value);
bool nf_dev_device_for_uid(const char *uid, AudioObjectID *device);
uint32_t nf_dev_transport_code(AudioObjectID device);
OSStatus nf_dev_channel_count(AudioObjectID device, AudioObjectPropertyScope scope, uint32_t *channels);
void nf_dev_fill_sample_rates(AudioObjectID device, NFDeviceInfo *info);
bool nf_dev_resolve_volume(AudioObjectID device, NFVolumeAddress *out);
bool nf_dev_volume_settable(AudioObjectID device, const NFVolumeAddress *volume);
bool nf_dev_read_volume(AudioObjectID device, const NFVolumeAddress *volume, float *level);
bool nf_dev_write_volume(AudioObjectID device, const NFVolumeAddress *volume, float level);
void nf_dev_fill_volume(AudioObjectID device, NFDeviceInfo *info);
void nf_dev_fill_mute(AudioObjectID device, NFDeviceInfo *info);

// Whether a stream may leave `current` for the `offered` physical format: both are
// PCM with the same channels, and other apps keep mixing into it. HDMI outputs also
// offer encoded formats (AC-3, DTS), which would play PCM as noise.
bool nf_dev_can_replace_format(const AudioStreamBasicDescription *current,
                               const AudioStreamBasicDescription *offered);

// The monitor event for a changed property of the output in use.
uint32_t nf_dev_output_event(AudioObjectPropertySelector selector);
