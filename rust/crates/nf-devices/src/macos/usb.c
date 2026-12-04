/*
 * usb.c - self-contained, NON-EXCLUSIVE USB control transport for Neutrafi.
 *
 * WHY THE LEGACY IOUSBLib PATH (not IOUSBHost): IOUSBHostObject takes
 * EXCLUSIVE ownership of the service it opens, which tears the device away
 * from AppleUSBAudioDriver and drops the system audio device. The legacy
 * IOUSBDevice interface opens the device non-exclusively, so the audio driver
 * keeps its pipes while we send plain requests on the default control pipe.
 *
 * NEVER CALLED FROM THIS FILE (and why):
 *   - SetConfiguration: re-configuring tears down the audio streams.
 *   - ResetDevice / USBDeviceReEnumerate: drops the device off the bus.
 *   - USBDeviceOpenSeize: seizes the device from AppleUSBAudioDriver.
 *   - Any interface open or claim (CreateInterfaceIterator + USBInterfaceOpen):
 *     fights the driver that owns the isochronous and bulk endpoints.
 * All traffic goes through DeviceRequestTO on endpoint 0. It claims no
 * interface and disturbs no driver.
 */

#include <CoreFoundation/CoreFoundation.h>
#include <IOKit/IOCFPlugIn.h>
#include <IOKit/IOKitLib.h>
#include <IOKit/usb/IOUSBLib.h>

#include <stdint.h>
#include <stdlib.h>
#include <string.h>

/* Status codes shared with the Rust side (macos/usb.rs). */
enum {
    NF_USB_OK = 0,
    NF_USB_NOT_FOUND = 1,
    NF_USB_OPEN_FAILED = 2,
    NF_USB_TRANSFER_FAILED = 3,
    NF_USB_STALLED = 4,
    NF_USB_BUFFER_TOO_SMALL = 5,
    NF_USB_INVALID = 6
};

typedef struct {
    uint32_t location_id;
    uint16_t vendor_id;
    uint16_t product_id;
} NFUsbDevice;

static int read_uint(io_service_t service, const char *key, uint32_t *out) {
    CFStringRef name = CFStringCreateWithCString(kCFAllocatorDefault, key, kCFStringEncodingUTF8);
    if (name == NULL) {
        return 0;
    }
    CFTypeRef value = IORegistryEntryCreateCFProperty(service, name, kCFAllocatorDefault, 0);
    CFRelease(name);
    if (value == NULL) {
        return 0;
    }
    int ok = 0;
    if (CFGetTypeID(value) == CFNumberGetTypeID()) {
        int64_t number = 0;
        if (CFNumberGetValue((CFNumberRef)value, kCFNumberSInt64Type, &number)) {
            *out = (uint32_t)(number & 0xFFFFFFFFLL);
            ok = 1;
        }
    }
    CFRelease(value);
    return ok;
}

/* Modern macOS publishes IOUSBHostDevice; older stacks publish IOUSBDevice. */
static io_iterator_t device_iterator(void) {
    static const char *classes[] = { "IOUSBHostDevice", "IOUSBDevice" };
    for (size_t i = 0; i < sizeof(classes) / sizeof(classes[0]); i++) {
        io_iterator_t iterator = IO_OBJECT_NULL;
        if (IOServiceGetMatchingServices(kIOMainPortDefault, IOServiceMatching(classes[i]), &iterator)
                != KERN_SUCCESS) {
            continue;
        }
        io_service_t first = IOIteratorNext(iterator);
        if (first != IO_OBJECT_NULL) {
            IOObjectRelease(first);
            IOIteratorReset(iterator);
            return iterator;
        }
        IOObjectRelease(iterator);
    }
    return IO_OBJECT_NULL;
}

/* Lists attached USB devices. Writes at most `capacity`; `*count` is the total found. */
int nf_usb_list(NFUsbDevice *out, size_t capacity, size_t *count) {
    if (count == NULL) {
        return NF_USB_INVALID;
    }
    *count = 0;
    io_iterator_t iterator = device_iterator();
    if (iterator == IO_OBJECT_NULL) {
        return NF_USB_OK;
    }
    io_service_t service;
    while ((service = IOIteratorNext(iterator)) != IO_OBJECT_NULL) {
        uint32_t location = 0, vendor = 0, product = 0;
        if (read_uint(service, "locationID", &location)) {
            if (out != NULL && *count < capacity) {
                out[*count].location_id = location;
                out[*count].vendor_id = read_uint(service, "idVendor", &vendor) ? (uint16_t)vendor : 0;
                out[*count].product_id = read_uint(service, "idProduct", &product) ? (uint16_t)product : 0;
            }
            (*count)++;
        }
        IOObjectRelease(service);
    }
    IOObjectRelease(iterator);
    return NF_USB_OK;
}

typedef struct {
    IOCFPlugInInterface **plugin;
    IOUSBDeviceInterface300 **dev;
} NFUsbSession;

/* Opens the device at `location_id` with a NON-seize USBDeviceOpen. */
static int session_open(uint32_t location_id, NFUsbSession *session) {
    session->plugin = NULL;
    session->dev = NULL;
    io_iterator_t iterator = device_iterator();
    if (iterator == IO_OBJECT_NULL) {
        return NF_USB_NOT_FOUND;
    }
    io_service_t matched = IO_OBJECT_NULL;
    io_service_t service;
    while ((service = IOIteratorNext(iterator)) != IO_OBJECT_NULL) {
        uint32_t candidate = 0;
        if (matched == IO_OBJECT_NULL && read_uint(service, "locationID", &candidate)
                && candidate == location_id) {
            matched = service;
        } else {
            IOObjectRelease(service);
        }
    }
    IOObjectRelease(iterator);
    if (matched == IO_OBJECT_NULL) {
        return NF_USB_NOT_FOUND;
    }

    IOCFPlugInInterface **plugin = NULL;
    SInt32 score = 0;
    kern_return_t kr = IOCreatePlugInInterfaceForService(matched, kIOUSBDeviceUserClientTypeID,
                                                         kIOCFPlugInInterfaceID, &plugin, &score);
    if (kr != KERN_SUCCESS || plugin == NULL) {
        IOObjectRelease(matched);
        return NF_USB_OPEN_FAILED;
    }
    IOUSBDeviceInterface300 **dev = NULL;
    HRESULT hr = (*plugin)->QueryInterface(plugin, CFUUIDGetUUIDBytes(kIOUSBDeviceInterfaceID300),
                                           (LPVOID *)&dev);
    if (FAILED(hr) || dev == NULL) {
        IOObjectRelease(matched);
        IODestroyPlugInInterface(plugin);
        return NF_USB_OPEN_FAILED;
    }
    /* NON-seize open. kIOReturnExclusiveAccess and every other failure fail closed. */
    kr = (*dev)->USBDeviceOpen(dev);
    IOObjectRelease(matched);
    if (kr != KERN_SUCCESS) {
        (*dev)->Release(dev);
        IODestroyPlugInInterface(plugin);
        return NF_USB_OPEN_FAILED;
    }
    session->plugin = plugin;
    session->dev = dev;
    return NF_USB_OK;
}

static void session_close(NFUsbSession *session) {
    if (session->dev != NULL) {
        (*session->dev)->USBDeviceClose(session->dev);
        (*session->dev)->Release(session->dev);
        session->dev = NULL;
    }
    if (session->plugin != NULL) {
        IODestroyPlugInInterface(session->plugin);
        session->plugin = NULL;
    }
}

/*
 * Copies the raw configuration descriptor. On NF_USB_BUFFER_TOO_SMALL, `*length`
 * holds the size the caller must allocate.
 */
int nf_usb_config(uint32_t location_id, uint8_t *buffer, size_t capacity, size_t *length) {
    if (length == NULL) {
        return NF_USB_INVALID;
    }
    *length = 0;
    NFUsbSession session;
    int status = session_open(location_id, &session);
    if (status != NF_USB_OK) {
        return status;
    }
    UInt8 configurations = 0;
    IOReturn kr = (*session.dev)->GetNumberOfConfigurations(session.dev, &configurations);
    IOUSBConfigurationDescriptorPtr desc = NULL;
    if (kr != kIOReturnSuccess || configurations == 0
            || (*session.dev)->GetConfigurationDescriptorPtr(session.dev, 0, &desc) != kIOReturnSuccess
            || desc == NULL) {
        session_close(&session);
        return NF_USB_NOT_FOUND;
    }
    size_t required = (size_t)desc->wTotalLength;
    *length = required;
    if (buffer == NULL || capacity < required) {
        session_close(&session);
        return buffer == NULL ? NF_USB_INVALID : NF_USB_BUFFER_TOO_SMALL;
    }
    memcpy(buffer, desc, required);
    session_close(&session);
    return NF_USB_OK;
}

/*
 * One class control request on the default control pipe. `data` carries
 * `length` bytes; `*actual` receives the byte count the stack reports.
 */
int nf_usb_control(uint32_t location_id, uint8_t bm_request_type, uint8_t b_request, uint16_t w_value,
                   uint16_t w_index, uint8_t *data, uint16_t length, uint16_t *actual) {
    if (length > 0 && data == NULL) {
        return NF_USB_INVALID;
    }
    NFUsbSession session;
    int status = session_open(location_id, &session);
    if (status != NF_USB_OK) {
        return status;
    }
    IOUSBDevRequestTO request;
    memset(&request, 0, sizeof(request));
    request.bmRequestType = bm_request_type;
    request.bRequest = b_request;
    request.wValue = w_value;
    request.wIndex = w_index;
    request.wLength = length;
    request.pData = data;
    request.noDataTimeout = 2000;
    request.completionTimeout = 2000;

    IOReturn kr = (*session.dev)->DeviceRequestTO(session.dev, &request);
    session_close(&session);
    if (actual != NULL) {
        *actual = (uint16_t)request.wLenDone;
    }
    if (kr == kIOReturnSuccess) {
        return NF_USB_OK;
    }
    if (kr == kIOUSBPipeStalled || kr == kIOUSBTransactionTimeout || kr == kIOUSBTransactionReturned) {
        return NF_USB_STALLED;
    }
    return NF_USB_TRANSFER_FAILED;
}
