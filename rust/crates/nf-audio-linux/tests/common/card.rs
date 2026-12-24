//! A sound card that exists only in the private PipeWire. It has one output,
//! device 3 of its profile, and says whether something is plugged in there, as
//! the ALSA card of a laptop does for its HDMI port. The session manager makes a
//! real card in the same way: it exports a SPA device to the server.

use super::client::Client;
use pipewire::spa::pod::{serialize::PodSerializer, Object, Property, Value, ValueArray};
use pipewire::spa::sys;
use pipewire::spa::utils::{Direction, Id};
use std::cell::{Cell, UnsafeCell};
use std::ffi::{c_int, c_void};
use std::io::Cursor;
use std::sync::mpsc;
use std::thread::JoinHandle;

/// The device of the card's profile that its sink belongs to.
pub const DEVICE: i32 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plug {
    In,
    Out,
    /// The card cannot tell, as most cards.
    Unknown,
}

impl Plug {
    fn availability(self) -> u32 {
        match self {
            Plug::In => sys::SPA_PARAM_AVAILABILITY_yes,
            Plug::Out => sys::SPA_PARAM_AVAILABILITY_no,
            Plug::Unknown => sys::SPA_PARAM_AVAILABILITY_unknown,
        }
    }
}

enum Order {
    Plug(Plug),
    Remove,
}

/// The card, on a thread of its own. It goes away when this drops.
pub struct Card {
    /// Registry id, the `device.id` of its sinks.
    pub id: u32,
    orders: pipewire::channel::Sender<Order>,
    thread: Option<JoinHandle<()>>,
}

impl Card {
    pub fn start(plug: Plug) -> Self {
        let (orders, receiver) = pipewire::channel::channel();
        let (ready, id) = mpsc::channel();
        let thread = std::thread::spawn(move || run(plug, receiver, &ready));
        Self {
            id: id.recv().expect("the card is in the graph"),
            orders,
            thread: Some(thread),
        }
    }

    pub fn plug(&self, plug: Plug) {
        assert!(self.orders.send(Order::Plug(plug)).is_ok(), "the card runs");
    }
}

impl Drop for Card {
    fn drop(&mut self) {
        let _ = self.orders.send(Order::Remove);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The object behind the C interface. Every call comes from the loop of its
/// own thread, so plain cells are enough. C reads the interface at its start.
#[repr(C)]
struct Device {
    interface: sys::spa_device,
    events: Cell<*const sys::spa_device_events>,
    data: Cell<*mut c_void>,
    params: UnsafeCell<[sys::spa_param_info; 2]>,
    plug: Cell<Plug>,
}

static METHODS: sys::spa_device_methods = sys::spa_device_methods {
    version: sys::SPA_VERSION_DEVICE_METHODS,
    add_listener: Some(add_listener),
    sync: Some(sync),
    enum_params: Some(enum_params),
    set_param: None,
};

fn run(plug: Plug, orders: pipewire::channel::Receiver<Order>, ready: &mpsc::Sender<u32>) {
    let client = Client::connect();
    let param = |id| sys::spa_param_info {
        id,
        flags: sys::SPA_PARAM_INFO_READ,
        user: 0,
        seq: 0,
        padding: [0; 4],
    };
    let mut device = Box::new(Device {
        interface: sys::spa_device {
            iface: sys::spa_interface {
                type_: sys::SPA_TYPE_INTERFACE_Device.as_ptr().cast(),
                version: sys::SPA_VERSION_DEVICE,
                cb: sys::spa_callbacks {
                    funcs: (&raw const METHODS).cast(),
                    data: std::ptr::null_mut(),
                },
            },
        },
        events: Cell::new(std::ptr::null()),
        data: Cell::new(std::ptr::null_mut()),
        params: UnsafeCell::new([param(sys::SPA_PARAM_EnumRoute), param(sys::SPA_PARAM_Route)]),
        plug: Cell::new(plug),
    });
    device.interface.iface.cb.data = (&raw mut *device).cast();
    let props = pipewire::properties::properties! {
        "device.name" => "fake-card",
        "device.api" => "alsa",
        "media.class" => "Audio/Device",
    };
    // SAFETY: the core lives until the end of this function, and so does the
    // device, which is boxed and does not move. The proxy goes first.
    let proxy = unsafe {
        pipewire::sys::pw_core_export(
            client.core.as_raw_ptr(),
            sys::SPA_TYPE_INTERFACE_Device.as_ptr().cast(),
            props.dict().as_raw(),
            (&raw mut *device).cast(),
            0,
        )
    };
    assert!(!proxy.is_null(), "the server takes the card");
    client.sync();
    client.sync();
    // SAFETY: `proxy` is the live proxy from above.
    let id = unsafe { pipewire::sys::pw_proxy_get_bound_id(proxy) };
    let _ = ready.send(id);
    let device: *const Device = &raw const *device;
    let quit = client.ml.clone();
    let _orders = orders.attach(client.ml.loop_(), move |order| match order {
        Order::Plug(plug) => {
            // SAFETY: orders arrive on the loop's thread, one at a time, and
            // the device outlives the loop, which ends before this function does.
            unsafe { (*device).change(plug) };
        }
        Order::Remove => quit.quit(),
    });
    client.ml.run();
    // SAFETY: the proxy is live and nothing uses it after this.
    unsafe { pipewire::sys::pw_proxy_destroy(proxy) };
}

impl Device {
    fn change(&self, plug: Plug) {
        self.plug.set(plug);
        // SAFETY: see the type; no other reference to the params exists here.
        for param in unsafe { &mut *self.params.get() } {
            param.flags ^= sys::SPA_PARAM_INFO_SERIAL;
        }
        self.tell();
    }

    /// Says that both lists of routes changed.
    fn tell(&self) {
        let info = sys::spa_device_info {
            version: sys::SPA_VERSION_DEVICE_INFO,
            change_mask: u64::from(sys::SPA_DEVICE_CHANGE_MASK_PARAMS),
            flags: 0,
            props: std::ptr::null(),
            params: self.params.get().cast(),
            n_params: 2,
        };
        // SAFETY: the listener set both pointers, and it lives as long as the proxy.
        unsafe {
            if let Some(tell) = (*self.events.get()).info {
                tell(self.data.get(), &info);
            }
        }
    }

    fn answer(&self, seq: c_int, kind: u32, result: *const c_void) {
        // SAFETY: the listener set both pointers, and it lives as long as the
        // proxy. `result` is what `kind` names, and is valid during the call.
        unsafe {
            if let Some(answer) = (*self.events.get()).result {
                answer(self.data.get(), seq, 0, kind, result);
            }
        }
    }

    /// The device behind the pointer that the C interface hands back.
    ///
    /// # Safety
    /// `object` must be the `cb.data` of a live device.
    unsafe fn from_c<'a>(object: *mut c_void) -> &'a Self {
        // SAFETY: the caller's contract.
        unsafe { &*object.cast() }
    }

    /// The route, with every field that PipeWire's ALSA card sends.
    fn route(&self, id: u32) -> Vec<u8> {
        let text = |text: &str| Value::String(text.to_owned());
        let output = Direction::Output.as_raw();
        let mut properties = vec![
            Property::new(sys::SPA_PARAM_ROUTE_index, Value::Int(5)),
            Property::new(sys::SPA_PARAM_ROUTE_direction, Value::Id(Id(output))),
            Property::new(sys::SPA_PARAM_ROUTE_name, text("hdmi-output-0")),
            Property::new(sys::SPA_PARAM_ROUTE_description, text("HDMI")),
            Property::new(sys::SPA_PARAM_ROUTE_priority, Value::Int(5900)),
            Property::new(
                sys::SPA_PARAM_ROUTE_available,
                Value::Id(Id(self.plug.get().availability())),
            ),
            Property::new(
                sys::SPA_PARAM_ROUTE_info,
                Value::Struct(vec![Value::Int(1), text("port.type"), text("hdmi")]),
            ),
            Property::new(
                sys::SPA_PARAM_ROUTE_devices,
                Value::ValueArray(ValueArray::Int(vec![DEVICE])),
            ),
        ];
        if id == sys::SPA_PARAM_Route {
            properties.push(Property::new(
                sys::SPA_PARAM_ROUTE_device,
                Value::Int(DEVICE),
            ));
            properties.push(Property::new(sys::SPA_PARAM_ROUTE_save, Value::Bool(false)));
        }
        let value = Value::Object(Object {
            type_: sys::SPA_TYPE_OBJECT_ParamRoute,
            id,
            properties,
        });
        PodSerializer::serialize(Cursor::new(Vec::new()), &value)
            .expect("route pod")
            .0
            .into_inner()
    }
}

unsafe extern "C" fn add_listener(
    object: *mut c_void,
    _hook: *mut sys::spa_hook,
    events: *const sys::spa_device_events,
    data: *mut c_void,
) -> c_int {
    // SAFETY: `METHODS` belongs to devices only.
    let device = unsafe { Device::from_c(object) };
    device.events.set(events);
    device.data.set(data);
    device.tell();
    0
}

unsafe extern "C" fn sync(object: *mut c_void, seq: c_int) -> c_int {
    // SAFETY: `METHODS` belongs to devices only.
    unsafe { Device::from_c(object) }.answer(seq, 0, std::ptr::null());
    0
}

unsafe extern "C" fn enum_params(
    object: *mut c_void,
    seq: c_int,
    id: u32,
    index: u32,
    _max: u32,
    _filter: *const sys::spa_pod,
) -> c_int {
    if index > 0 || ![sys::SPA_PARAM_EnumRoute, sys::SPA_PARAM_Route].contains(&id) {
        return 0;
    }
    // SAFETY: `METHODS` belongs to devices only.
    let device = unsafe { Device::from_c(object) };
    let mut route = device.route(id);
    let result = sys::spa_result_device_params {
        id,
        index: 0,
        next: 1,
        param: route.as_mut_ptr().cast(),
    };
    device.answer(
        seq,
        sys::SPA_RESULT_TYPE_DEVICE_PARAMS,
        (&raw const result).cast(),
    );
    0
}
