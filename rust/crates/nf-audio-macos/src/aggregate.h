// What the private aggregates of this crate share (live.m, group.m, measurement.m).
#pragma once

#import <Foundation/Foundation.h>
#import <CoreAudio/CoreAudio.h>
#include <stdatomic.h>
#include <stdint.h>

// The sub-devices, the main sub-device and the stacking of a private aggregate
// that plays on `device`, under the keys of AudioHardware.h. macOS does not
// play an aggregate inside another one, so a combined output from Audio MIDI
// Setup (an Aggregate or a Multi-Output Device) comes as its own parts.
NSDictionary *nf_aggregate_around(AudioObjectID device, NSString *uid);

// The device UIDs of a list of sub-devices, in the order of their channels.
NSArray<NSString *> *nf_aggregate_uids(NSDictionary *aggregate);

// `excluded` plus this process. Its aggregate is an audio output too: a global
// tap that has it captures or mutes the sound Neutrafi plays.
NSArray<NSNumber *> *nf_tap_exclusions(NSArray<NSNumber *> *excluded);

OSStatus nf_process_pid(AudioObjectID process, UInt32 *pid);

// `objects` without the zeros, as a tap description takes them.
NSArray<NSNumber *> *nf_process_array(const uint32_t *objects, uint32_t count);

// The aggregate keeps a buffer size of its own, so a size chosen for `output`
// reaches the sound only when it is set here too. A refusal leaves the old size.
void nf_copy_buffer_frames(AudioObjectID output, AudioObjectID aggregate);

// Wait until an IOProc set `called`, at most two seconds. A tap mutes its apps
// only while it is read, so a start is over with the first call.
void nf_wait_for_call(const atomic_bool *called);
