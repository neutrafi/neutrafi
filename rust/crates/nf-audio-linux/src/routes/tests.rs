use super::*;
use pipewire::spa::pod::serialize::PodSerializer;
use pipewire::spa::pod::{Object, Property};
use std::io::Cursor;

const NO: u32 = sys::SPA_PARAM_AVAILABILITY_no;
const YES: u32 = sys::SPA_PARAM_AVAILABILITY_yes;
const UNKNOWN: u32 = sys::SPA_PARAM_AVAILABILITY_unknown;

fn pod(kind: ParamType, properties: Vec<Property>) -> Vec<u8> {
    let value = Value::Object(Object {
        type_: sys::SPA_TYPE_OBJECT_ParamRoute,
        id: kind.as_raw(),
        properties,
    });
    PodSerializer::serialize(Cursor::new(Vec::new()), &value)
        .expect("route pod")
        .0
        .into_inner()
}

/// A route in use on `device`. Like a real one, it also names its other devices.
fn active(device: i32, available: u32) -> Vec<u8> {
    let devices = Value::ValueArray(ValueArray::Int(vec![device, device + 1]));
    pod(
        ParamType::Route,
        vec![
            Property::new(sys::SPA_PARAM_ROUTE_device, Value::Int(device)),
            Property::new(sys::SPA_PARAM_ROUTE_available, Value::Id(Id(available))),
            Property::new(sys::SPA_PARAM_ROUTE_devices, devices),
        ],
    )
}

/// A route in use on `device`, for the tests of the graph.
pub fn route(device: i32, plugged_in: bool) -> Vec<u8> {
    active(device, if plugged_in { YES } else { NO })
}

fn possible(devices: &[i32], available: u32) -> Vec<u8> {
    let devices = Value::ValueArray(ValueArray::Int(devices.to_vec()));
    pod(
        ParamType::EnumRoute,
        vec![
            Property::new(sys::SPA_PARAM_ROUTE_available, Value::Id(Id(available))),
            Property::new(sys::SPA_PARAM_ROUTE_devices, devices),
        ],
    )
}

fn routes(active_routes: &[Vec<u8>], all: &[Vec<u8>]) -> Routes {
    let mut routes = Routes::default();
    for pod in active_routes {
        routes.note(1, ParamType::Route, pod);
    }
    for pod in all {
        routes.note(2, ParamType::EnumRoute, pod);
    }
    routes
}

#[test]
fn only_a_route_that_says_no_makes_a_sink_unavailable() {
    for (available, expected) in [(NO, false), (YES, true), (UNKNOWN, true)] {
        let list = routes(&[active(3, available)], &[]);
        assert_eq!(list.available(3), expected, "in use: {available}");
        let list = routes(&[], &[possible(&[1, 3], available)]);
        assert_eq!(list.available(3), expected, "possible: {available}");
    }
}

#[test]
fn the_route_in_use_decides_before_the_other_routes() {
    let list = routes(&[active(3, NO)], &[possible(&[3], YES)]);
    assert!(!list.available(3));
    // The route in use belongs to device 3 only, so any route decides for 4.
    assert!(list.available(4));
    let list = routes(&[active(3, YES)], &[possible(&[4], NO), possible(&[4], NO)]);
    assert!(!list.available(4));
    let list = routes(&[], &[possible(&[4], NO), possible(&[4], UNKNOWN)]);
    assert!(list.available(4), "one route is enough");
}

#[test]
fn a_sink_without_a_route_is_available() {
    assert!(Routes::default().available(0));
    assert!(routes(&[], &[possible(&[1], NO)]).available(0));
    let mut damaged = Routes::default();
    damaged.note(1, ParamType::Route, &[1, 2, 3]);
    assert!(damaged.available(0));
}

#[test]
fn another_answer_replaces_the_list() {
    let mut list = routes(&[active(3, YES), active(4, NO)], &[]);
    assert!(list.available(3) && !list.available(4));
    list.note(7, ParamType::Route, &active(3, NO));
    assert!(!list.available(3));
    assert!(list.available(4), "the old route of 4 is gone");
}
