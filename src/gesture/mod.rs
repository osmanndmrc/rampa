//! Pinch with three or more fingers, read from the trackpad in any app.
//!
//! macOS has no public API for this. The private MultitouchSupport framework
//! reports raw touches without asking for a permission. It is loaded at run
//! time, so if Apple removes it only this gesture stops working.

mod devices;
mod pinch;

use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::{mem, slice};

use anyhow::{Context, ensure};
use objc2_core_foundation::{CFArray, CFBundle, CFRetained, CFString, CFURL, CFURLPathStyle};

pub use devices::watch as watch_devices;
pub use pinch::Pinch;
use pinch::{Finger, Recognizer};

const FRAMEWORK: &str = "/System/Library/PrivateFrameworks/MultitouchSupport.framework";
/// More than two hands can produce; a larger count means the ABI changed.
const MAX_TOUCHES: usize = 32;
/// The Touch Bar reports touches as well, on a sensor only two rows tall.
const MIN_SENSOR_ROWS: i32 = 8;

type Device = *const c_void;
type FrameCallback = extern "C" fn(Device, *const Touch, i32, f64, i32) -> i32;

/// One finger as laid out by MultitouchSupport.
#[repr(C)]
struct Touch {
    frame: i32,
    timestamp: f64,
    id: i32,
    state: i32,
    finger: i32,
    hand: i32,
    x: f32,
    y: f32,
    velocity: [f32; 2],
    unused: [f32; 12],
}

const _: () = assert!(size_of::<Touch>() == 96);

/// Touch states while a finger makes contact and while it rests on the surface.
const TOUCHING: [i32; 2] = [3, 4];

struct Api {
    create_list: unsafe extern "C" fn() -> Option<CFRetained<CFArray>>,
    sensor_size: unsafe extern "C" fn(Device, *mut i32, *mut i32) -> i32,
    register: unsafe extern "C" fn(Device, FrameCallback),
    unregister: unsafe extern "C" fn(Device, FrameCallback),
    start: unsafe extern "C" fn(Device, i32) -> i32,
    stop: unsafe extern "C" fn(Device) -> i32,
}

/// The C callback has no context argument, so its state has to be global.
struct Listener {
    recognizers: Mutex<Vec<(usize, Recognizer)>>,
    on_pinch: Box<dyn Fn(Pinch) + Send + Sync>,
}

static LISTENER: OnceLock<Listener> = OnceLock::new();

pub struct PinchMonitor {
    /// `None` when the framework is missing or has changed.
    api: Option<Api>,
    /// Devices being watched.
    running: RefCell<Option<CFRetained<CFArray>>>,
    /// What was connected at the last start.
    connected: RefCell<Vec<u64>>,
}

impl PinchMonitor {
    /// `on_pinch` runs on a background thread.
    pub fn new(on_pinch: impl Fn(Pinch) + Send + Sync + 'static) -> Self {
        let listener = Listener {
            recognizers: Mutex::default(),
            on_pinch: Box::new(on_pinch),
        };
        if LISTENER.set(listener).is_err() {
            log::error!("only one pinch monitor can exist");
        }
        let api = Api::load()
            .inspect_err(|err| log::error!("trackpad gestures are unavailable: {err:#}"))
            .ok();
        Self {
            api,
            running: RefCell::new(None),
            connected: RefCell::default(),
        }
    }

    /// Starts over when already running, which also finds new trackpads.
    pub fn start(&self) {
        self.stop();
        let Some(api) = &self.api else { return };
        self.connected.replace(devices::connected());
        // SAFETY: takes no arguments and returns an owned array or null.
        let Some(list) = (unsafe { (api.create_list)() }) else {
            log::warn!("no trackpad found");
            return;
        };
        let mut started = 0;
        for device in devices(&list) {
            let (mut rows, mut columns) = (0, 0);
            // SAFETY: the array keeps its devices alive and holds only
            // multitouch devices; both pointers are valid for writing.
            unsafe { (api.sensor_size)(device, &mut rows, &mut columns) };
            if rows < MIN_SENSOR_ROWS {
                continue;
            }
            // SAFETY: as above, and the callback has the expected signature.
            let status = unsafe {
                (api.register)(device, on_frame);
                (api.start)(device, 0)
            };
            if status == 0 {
                started += 1;
            } else {
                log::warn!("cannot watch a trackpad: error {status}");
            }
        }
        log::info!("watching {started} trackpads for pinches");
        self.running.replace(Some(list));
    }

    /// Starts over only if other trackpads are connected than at the last
    /// start, because that interrupts a gesture.
    pub fn refresh(&self) {
        if devices::connected() != *self.connected.borrow() {
            self.start();
        }
    }

    pub fn stop(&self) {
        let (Some(api), Some(list)) = (&self.api, self.running.take()) else {
            return;
        };
        for device in devices(&list) {
            // SAFETY: the array keeps its devices alive. Both calls are
            // harmless for a device that was never started.
            unsafe {
                (api.unregister)(device, on_frame);
                (api.stop)(device);
            }
        }
        // A last frame can still be in flight on the framework's thread and
        // use its device, so the small list is leaked on purpose.
        mem::forget(list);
    }
}

impl Api {
    fn load() -> anyhow::Result<Self> {
        let url = CFURL::with_file_system_path(
            None,
            Some(&CFString::from_static_str(FRAMEWORK)),
            CFURLPathStyle::CFURLPOSIXPathStyle,
            true,
        )
        .context("bad framework path")?;
        let bundle = CFBundle::new(None, Some(&url)).context("framework not found")?;
        // SAFETY: a system framework without special loading requirements.
        let loaded = unsafe { bundle.load_executable() };
        ensure!(loaded, "framework does not load");

        let find = |name: &'static str| {
            let pointer = bundle.function_pointer_for_name(Some(&CFString::from_static_str(name)));
            ensure!(!pointer.is_null(), "{name} is missing");
            Ok(pointer)
        };
        // SAFETY: the pointers are not null and these are the signatures of
        // the functions. The framework is never unloaded.
        let api = unsafe {
            Self {
                create_list: mem::transmute::<
                    *mut c_void,
                    unsafe extern "C" fn() -> Option<CFRetained<CFArray>>,
                >(find("MTDeviceCreateList")?),
                sensor_size: mem::transmute::<
                    *mut c_void,
                    unsafe extern "C" fn(Device, *mut i32, *mut i32) -> i32,
                >(find("MTDeviceGetSensorDimensions")?),
                register: mem::transmute::<*mut c_void, unsafe extern "C" fn(Device, FrameCallback)>(
                    find("MTRegisterContactFrameCallback")?,
                ),
                unregister: mem::transmute::<
                    *mut c_void,
                    unsafe extern "C" fn(Device, FrameCallback),
                >(find("MTUnregisterContactFrameCallback")?),
                start: mem::transmute::<*mut c_void, unsafe extern "C" fn(Device, i32) -> i32>(
                    find("MTDeviceStart")?,
                ),
                stop: mem::transmute::<*mut c_void, unsafe extern "C" fn(Device) -> i32>(find(
                    "MTDeviceStop",
                )?),
            }
        };
        // Keeps the code loaded for the rest of the process.
        mem::forget(bundle);
        Ok(api)
    }
}

fn devices(list: &CFArray) -> impl Iterator<Item = Device> {
    (0..list.count())
        // SAFETY: the index is within bounds.
        .map(|index| unsafe { list.value_at_index(index) })
        .filter(|device| !device.is_null())
}

/// Runs on a thread of the framework, about 100 times a second while touched.
extern "C" fn on_frame(
    device: Device,
    touches: *const Touch,
    count: i32,
    time: f64,
    _frame: i32,
) -> i32 {
    let Some(listener) = LISTENER.get() else {
        return 0;
    };
    let count = usize::try_from(count).unwrap_or(0);
    let touches = if touches.is_null() || count == 0 || count > MAX_TOUCHES {
        &[]
    } else {
        // SAFETY: the framework passes `count` touches that stay valid until
        // this function returns.
        unsafe { slice::from_raw_parts(touches, count) }
    };
    let fingers: Vec<_> = touches.iter().filter_map(finger).collect();

    let pinch = {
        let mut recognizers = listener
            .recognizers
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let key = device as usize;
        let index = recognizers
            .iter()
            .position(|(known, _)| *known == key)
            .unwrap_or_else(|| {
                recognizers.push((key, Recognizer::default()));
                recognizers.len() - 1
            });
        recognizers[index].1.update(&fingers, time)
    };
    if let Some(pinch) = pinch {
        (listener.on_pinch)(pinch);
    }
    0
}

fn finger(touch: &Touch) -> Option<Finger> {
    // Also rejects garbage, should the layout ever change.
    let plausible = |value: f32| (-0.5..=1.5).contains(&value);
    (TOUCHING.contains(&touch.state) && plausible(touch.x) && plausible(touch.y)).then(|| Finger {
        id: touch.id,
        x: f64::from(touch.x),
        y: f64::from(touch.y),
    })
}
