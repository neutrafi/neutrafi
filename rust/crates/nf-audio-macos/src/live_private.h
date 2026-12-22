// Declarations shared by the live tap sources (live.m, live_listeners.m).
#pragma once

#import <CoreAudio/CoreAudio.h>
#include <stddef.h>
#include <stdint.h>

// Property address of the system process list, read by the tap and the listener.
extern AudioObjectPropertyAddress nf_live_process_list_address;

// Copy `message` into the caller's error buffer when there is room.
void nf_live_set_error(char *err, size_t err_len, const char *message);

// Realtime: write `frames` interleaved stereo frames to the first two output
// channels. They share a buffer, or have one each when the device has a stream
// per channel. A mono output, such as a headset during a call, gets the mean of
// both. Returns the frames the output asked for.
uint32_t nf_live_write_output(AudioBufferList *output, const float *stereo, uint32_t frames);

// Count processor overloads of a device Neutrafi drives. Shared with group.m.
void nf_dropout_watch_device(AudioObjectID device);
void nf_dropout_unwatch_device(AudioObjectID device);
