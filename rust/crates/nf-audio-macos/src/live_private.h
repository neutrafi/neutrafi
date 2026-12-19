// Declarations shared by the live tap sources (live.m, live_listeners.m).
#pragma once

#import <CoreAudio/CoreAudio.h>
#include <stddef.h>

// Property address of the system process list, read by the tap and the listener.
extern AudioObjectPropertyAddress nf_live_process_list_address;

// Copy `message` into the caller's error buffer when there is room.
void nf_live_set_error(char *err, size_t err_len, const char *message);

// Count processor overloads of a device Neutrafi drives. Shared with group.m.
void nf_dropout_watch_device(AudioObjectID device);
void nf_dropout_unwatch_device(AudioObjectID device);
