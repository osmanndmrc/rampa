//! Finds out when a trackpad is connected, without polling.

use std::ffi::{CStr, c_void};
use std::ptr;
use std::time::Duration;

use dispatch2::{DispatchQueue, DispatchTime};
use objc2_core_foundation::{CFDictionary, CFRetained};
use objc2_io_kit::{
    IOIteratorNext, IONotificationPort, IOObjectRelease, IORegistryEntryGetRegistryEntryID,
    IOServiceAddMatchingNotification, IOServiceGetMatchingServices, IOServiceMatching,
    io_iterator_t, kIOFirstMatchNotification, kIOMainPortDefault,
};

/// Every sensor that MultitouchSupport can open is one of these.
const SERVICE_CLASS: &CStr = c"AppleMultitouchDevice";
/// Lets a new device finish its setup, and turns several that arrive together
/// into one change.
const SETTLE: Duration = Duration::from_secs(1);

type Callback = Box<dyn Fn()>;

/// Identifies the connected sensors. A device that is connected again, also
/// by waking up, gets a new identifier.
pub fn connected() -> Vec<u64> {
    let mut iterator = 0;
    // SAFETY: the dictionary is a matching dictionary and `iterator` is valid
    // for writing.
    let status =
        unsafe { IOServiceGetMatchingServices(kIOMainPortDefault, matching(), &raw mut iterator) };
    if status != 0 {
        log::warn!("cannot list multitouch devices: error {status}");
        return Vec::new();
    }
    let mut ids = drain(iterator);
    IOObjectRelease(iterator);
    ids.sort_unstable();
    ids
}

/// Calls `on_connect` on the main thread after a sensor was connected. It can
/// be called more than once per device. Stays active until the process ends.
pub fn watch(on_connect: impl Fn() + 'static) {
    // SAFETY: a constant that IOKit exports on all systems.
    let port = IONotificationPort::create(unsafe { kIOMainPortDefault });
    if port.is_null() {
        log::error!("cannot watch for new trackpads");
        return;
    }
    // SAFETY: the port was just created and is never destroyed.
    unsafe { IONotificationPort::set_dispatch_queue(port, Some(DispatchQueue::main())) };

    // Both the closure and the iterator are used for the rest of the process.
    let context: *mut Callback = Box::into_raw(Box::new(Box::new(on_connect)));
    let mut iterator = 0;
    // SAFETY: the type is a C string that IOKit only reads, `connected_hook`
    // has the expected signature and gets the context it expects.
    let status = unsafe {
        IOServiceAddMatchingNotification(
            port,
            kIOFirstMatchNotification.as_ptr().cast_mut().cast(),
            matching(),
            Some(connected_hook),
            context.cast(),
            &raw mut iterator,
        )
    };
    if status != 0 {
        log::error!("cannot watch for new trackpads: error {status}");
        return;
    }
    // Skips the devices that are already there and arms the notification.
    drain(iterator);
}

/// Runs on the main queue.
unsafe extern "C-unwind" fn connected_hook(context: *mut c_void, iterator: io_iterator_t) {
    // Emptying the iterator also arms the next notification.
    if drain(iterator).is_empty() {
        return;
    }
    let context = context as usize;
    let scheduled = DispatchTime::try_from(SETTLE).map(|time| {
        DispatchQueue::main().after(time, move || {
            // SAFETY: `watch` leaked the closure for this, and it is only ever
            // used here, on the main queue.
            let on_connect = unsafe { &*ptr::with_exposed_provenance::<Callback>(context) };
            on_connect();
        })
    });
    if !matches!(scheduled, Ok(Ok(()))) {
        log::error!("cannot schedule the check for new trackpads");
    }
}

fn matching() -> Option<CFRetained<CFDictionary>> {
    // SAFETY: the name is a valid C string. A mutable dictionary can be used
    // wherever an immutable one is expected.
    unsafe {
        let dictionary = IOServiceMatching(SERVICE_CLASS.as_ptr())?;
        Some(CFRetained::cast_unchecked(dictionary))
    }
}

/// Empties an iterator and returns the identifiers of its services.
fn drain(iterator: io_iterator_t) -> Vec<u64> {
    let mut ids = Vec::new();
    loop {
        let service = IOIteratorNext(iterator);
        if service == 0 {
            return ids;
        }
        let mut id = 0;
        // SAFETY: the service is valid until released and `id` can be written.
        if unsafe { IORegistryEntryGetRegistryEntryID(service, &raw mut id) } == 0 {
            ids.push(id);
        }
        IOObjectRelease(service);
    }
}
