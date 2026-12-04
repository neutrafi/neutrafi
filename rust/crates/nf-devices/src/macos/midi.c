/*
 * midi.c - CoreMIDI transport for MIDI-controlled hardware volume.
 *
 * Plain C over CoreMIDI and IOKit. It enumerates endpoints, sends one
 * complete message to a destination chosen by the Rust side, and forwards
 * raw bytes from connected sources to a Rust callback. It decides nothing:
 * which device may be sent what lives in midi_volume.rs.
 *
 * MIDIInputPortCreate and MIDISend are deprecated in favour of the
 * MIDI 2.0 event-list API but remain functional; the byte-stream (MIDI 1.0)
 * form is what these devices speak.
 */

#include <CoreFoundation/CoreFoundation.h>
#include <CoreMIDI/CoreMIDI.h>
#include <IOKit/IOKitLib.h>

#include <pthread.h>
#include <stdint.h>
#include <string.h>

#define NF_MIDI_NAME_MAX 128
#define NF_MIDI_PARAM_ERR (-50) /* paramErr, without pulling in CarbonCore */

/* kMIDIPropertyUSBLocationID / kMIDIPropertyUSBVendorProduct, set on the
 * device by USB MIDI drivers. The current SDK no longer declares them, so
 * the keys are spelled out. Not yet verified against Apple's class driver on
 * real hardware: if a driver omits them, matching fails closed (no send). */
#define NF_MIDI_USB_LOCATION CFSTR("USBLocationID")
#define NF_MIDI_USB_VENDOR_PRODUCT CFSTR("USBVendorProduct")

typedef struct {
    int32_t unique_id;
    uint32_t device;
    uint32_t entity;
    uint32_t index;
    uint32_t location;
    uint32_t vendor_product;
    uint8_t is_source;
    uint8_t has_location;
    uint8_t has_vendor_product;
    char name[NF_MIDI_NAME_MAX];
} NFMidiEndpoint;

typedef void (*NFMidiCallback)(int32_t source_id, const uint8_t *bytes, size_t length);

static pthread_once_t setup_once = PTHREAD_ONCE_INIT;
static OSStatus setup_status = noErr;
static MIDIClientRef client = 0;
static MIDIPortRef output_port = 0;
static MIDIPortRef input_port = 0;
static NFMidiCallback volatile callback = NULL;

static void read_proc(const MIDIPacketList *list, void *port_ref, void *connection_ref) {
    (void)port_ref;
    NFMidiCallback target = callback;
    if (target == NULL || list == NULL) {
        return;
    }
    const MIDIPacket *packet = &list->packet[0];
    for (UInt32 i = 0; i < list->numPackets; i++) {
        target((int32_t)(intptr_t)connection_ref, packet->data, packet->length);
        packet = MIDIPacketNext(packet);
    }
}

/* One client for the process. No notify proc, so no run loop is needed. */
static void setup(void) {
    setup_status = MIDIClientCreate(CFSTR("Neutrafi"), NULL, NULL, &client);
    if (setup_status == noErr) {
        setup_status = MIDIOutputPortCreate(client, CFSTR("Neutrafi volume out"), &output_port);
    }
    if (setup_status == noErr) {
        setup_status = MIDIInputPortCreate(client, CFSTR("Neutrafi volume in"), read_proc, NULL,
                                           &input_port);
    }
}

static OSStatus ensure_setup(void) {
    pthread_once(&setup_once, setup);
    return setup_status;
}

/* Integer property from the endpoint's device, else its entity. */
static int read_int(MIDIObjectRef device, MIDIObjectRef entity, CFStringRef key, uint32_t *out) {
    SInt32 value = 0;
    if (MIDIObjectGetIntegerProperty(device, key, &value) == noErr
            || MIDIObjectGetIntegerProperty(entity, key, &value) == noErr) {
        *out = (uint32_t)value;
        return 1;
    }
    return 0;
}

static void fill(NFMidiEndpoint *out, MIDIEndpointRef endpoint, MIDIObjectRef device,
                 MIDIEntityRef entity, uint32_t device_index, uint32_t entity_index,
                 uint32_t index, uint8_t is_source) {
    memset(out, 0, sizeof(*out));
    SInt32 unique_id = 0;
    MIDIObjectGetIntegerProperty(endpoint, kMIDIPropertyUniqueID, &unique_id);
    out->unique_id = unique_id;
    out->device = device_index;
    out->entity = entity_index;
    out->index = index;
    out->is_source = is_source;
    out->has_location = (uint8_t)read_int(device, entity, NF_MIDI_USB_LOCATION, &out->location);
    out->has_vendor_product =
        (uint8_t)read_int(device, entity, NF_MIDI_USB_VENDOR_PRODUCT, &out->vendor_product);
    CFStringRef name = NULL;
    if (MIDIObjectGetStringProperty(endpoint, kMIDIPropertyName, &name) == noErr && name != NULL) {
        CFStringGetCString(name, out->name, sizeof(out->name), kCFStringEncodingUTF8);
        CFRelease(name);
    }
}

static int offline(MIDIObjectRef object) {
    SInt32 value = 0;
    return MIDIObjectGetIntegerProperty(object, kMIDIPropertyOffline, &value) == noErr && value != 0;
}

/* Lists online endpoints of every MIDI device. Writes at most `capacity`;
 * `*count` is the total found. Read-only. */
int32_t nf_midi_list(NFMidiEndpoint *out, size_t capacity, size_t *count) {
    if (count == NULL) {
        return NF_MIDI_PARAM_ERR;
    }
    *count = 0;
    OSStatus status = ensure_setup();
    if (status != noErr) {
        return status;
    }
    ItemCount devices = MIDIGetNumberOfDevices();
    for (ItemCount d = 0; d < devices; d++) {
        MIDIDeviceRef device = MIDIGetDevice(d);
        if (device == 0 || offline(device)) {
            continue;
        }
        ItemCount entities = MIDIDeviceGetNumberOfEntities(device);
        for (ItemCount e = 0; e < entities; e++) {
            MIDIEntityRef entity = MIDIDeviceGetEntity(device, e);
            if (entity == 0 || offline(entity)) {
                continue;
            }
            for (int source = 0; source < 2; source++) {
                ItemCount n = source ? MIDIEntityGetNumberOfSources(entity)
                                     : MIDIEntityGetNumberOfDestinations(entity);
                for (ItemCount i = 0; i < n; i++) {
                    MIDIEndpointRef endpoint = source ? MIDIEntityGetSource(entity, i)
                                                      : MIDIEntityGetDestination(entity, i);
                    if (endpoint == 0 || offline(endpoint)) {
                        continue;
                    }
                    if (out != NULL && *count < capacity) {
                        fill(&out[*count], endpoint, device, entity, (uint32_t)d, (uint32_t)e,
                             (uint32_t)i, (uint8_t)source);
                    }
                    (*count)++;
                }
            }
        }
    }
    return noErr;
}

static OSStatus find(int32_t unique_id, MIDIObjectType want, MIDIEndpointRef *out) {
    MIDIObjectRef object = 0;
    MIDIObjectType type = 0;
    OSStatus status = MIDIObjectFindByUniqueID(unique_id, &object, &type);
    if (status != noErr) {
        return status;
    }
    if (type != want) {
        return kMIDIObjectNotFound;
    }
    *out = (MIDIEndpointRef)object;
    return noErr;
}

/* Sends one complete message (a short message or a whole SysEx frame) to
 * the destination with this unique ID. */
int32_t nf_midi_send(int32_t unique_id, const uint8_t *bytes, size_t length) {
    if (bytes == NULL || length == 0 || length > 256) {
        return NF_MIDI_PARAM_ERR;
    }
    OSStatus status = ensure_setup();
    if (status != noErr) {
        return status;
    }
    MIDIEndpointRef destination = 0;
    status = find(unique_id, kMIDIObjectType_Destination, &destination);
    if (status != noErr) {
        return status;
    }
    Byte buffer[512];
    MIDIPacketList *list = (MIDIPacketList *)buffer;
    MIDIPacket *packet = MIDIPacketListInit(list);
    packet = MIDIPacketListAdd(list, sizeof(buffer), packet, 0, length, bytes);
    if (packet == NULL) {
        return NF_MIDI_PARAM_ERR;
    }
    return MIDISend(output_port, destination, list);
}

/* Connects the source with this unique ID; its bytes go to `target`. */
int32_t nf_midi_listen(int32_t unique_id, NFMidiCallback target) {
    if (target == NULL) {
        return NF_MIDI_PARAM_ERR;
    }
    OSStatus status = ensure_setup();
    if (status != noErr) {
        return status;
    }
    MIDIEndpointRef source = 0;
    status = find(unique_id, kMIDIObjectType_Source, &source);
    if (status != noErr) {
        return status;
    }
    callback = target;
    /* A reconnect after an error must not leave a duplicate connection. */
    MIDIPortDisconnectSource(input_port, source);
    return MIDIPortConnectSource(input_port, source, (void *)(intptr_t)unique_id);
}

static int read_uint(io_service_t service, CFStringRef key, uint32_t *out) {
    CFTypeRef value = IORegistryEntryCreateCFProperty(service, key, kCFAllocatorDefault, 0);
    if (value == NULL) {
        return 0;
    }
    int ok = 0;
    int64_t number = 0;
    if (CFGetTypeID(value) == CFNumberGetTypeID()
            && CFNumberGetValue((CFNumberRef)value, kCFNumberSInt64Type, &number)) {
        *out = (uint32_t)(number & 0xFFFFFFFFLL);
        ok = 1;
    }
    CFRelease(value);
    return ok;
}

/* USB vendor/product of the device at `location`. 0 found, 1 not found. */
int32_t nf_midi_usb_ids(uint32_t location, uint16_t *vendor, uint16_t *product) {
    static const char *classes[] = { "IOUSBHostDevice", "IOUSBDevice" };
    for (size_t c = 0; c < sizeof(classes) / sizeof(classes[0]); c++) {
        io_iterator_t iterator = IO_OBJECT_NULL;
        if (IOServiceGetMatchingServices(kIOMainPortDefault, IOServiceMatching(classes[c]), &iterator)
                != KERN_SUCCESS) {
            continue;
        }
        io_service_t service;
        int found = 0;
        while (!found && (service = IOIteratorNext(iterator)) != IO_OBJECT_NULL) {
            uint32_t candidate = 0, v = 0, p = 0;
            if (read_uint(service, CFSTR("locationID"), &candidate) && candidate == location
                    && read_uint(service, CFSTR("idVendor"), &v)
                    && read_uint(service, CFSTR("idProduct"), &p)) {
                *vendor = (uint16_t)v;
                *product = (uint16_t)p;
                found = 1;
            }
            IOObjectRelease(service);
        }
        IOObjectRelease(iterator);
        if (found) {
            return 0;
        }
    }
    return 1;
}
