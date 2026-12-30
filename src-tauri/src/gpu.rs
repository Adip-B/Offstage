//! How busy the graphics chip is. macOS keeps count of that for any app to read.

use objc2::rc::{autoreleasepool, Retained};
use objc2_core_foundation::{CFDictionary, CFMutableDictionary, CFRetained, CFString};
use objc2_foundation::{NSDictionary, NSNumber, NSString};
use objc2_io_kit::{
    io_iterator_t, kIOReturnSuccess, IOIteratorNext, IOObjectRelease,
    IORegistryEntryCreateCFProperty, IOServiceMatching,
};

extern "C" {
    // The bindings leave this one out. It releases `matching` itself.
    fn IOServiceGetMatchingServices(
        main_port: libc::c_uint,
        matching: *mut CFMutableDictionary,
        existing: *mut io_iterator_t,
    ) -> libc::c_int;
}

/// How busy the busiest graphics chip is, out of 100, or `None` if macOS doesn't say.
pub fn usage() -> Option<f32> {
    autoreleasepool(|_| {
        // SAFETY: the name is a C string.
        let chips = unsafe { IOServiceMatching(c"IOAccelerator".as_ptr()) }?;
        let mut found = 0;
        // SAFETY: both pointers are valid, and port 0 stands for the usual one.
        let result = unsafe {
            IOServiceGetMatchingServices(0, CFRetained::into_raw(chips).as_ptr(), &mut found)
        };
        if result != kIOReturnSuccess {
            return None;
        }

        let mut busiest: Option<f32> = None;
        loop {
            let chip = IOIteratorNext(found);
            if chip == 0 {
                break;
            }
            let key = CFString::from_static_str("PerformanceStatistics");
            // SAFETY: the chip is valid until it is released below.
            let statistics = unsafe { IORegistryEntryCreateCFProperty(chip, Some(&key), None, 0) };
            IOObjectRelease(chip);
            let usage = statistics
                .and_then(|statistics| statistics.downcast::<CFDictionary>().ok())
                .and_then(device_usage);
            busiest = match (busiest, usage) {
                (Some(one), Some(other)) => Some(one.max(other)),
                (one, other) => one.or(other),
            };
        }
        IOObjectRelease(found);
        busiest
    })
}

fn device_usage(statistics: CFRetained<CFDictionary>) -> Option<f32> {
    // SAFETY: a CFDictionary is an NSDictionary, and this hands over the one reference there is.
    let statistics: Retained<NSDictionary<NSString>> =
        unsafe { Retained::from_raw(CFRetained::into_raw(statistics).as_ptr().cast()) }?;
    let usage = statistics.objectForKey(&NSString::from_str("Device Utilization %"))?;
    let usage = usage.downcast::<NSNumber>().ok()?.as_f32();
    Some(usage.clamp(0.0, 100.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_share_of_the_whole_if_anything() {
        // A Mac without a graphics chip of its own, such as a virtual one, has no answer.
        if let Some(usage) = usage() {
            assert!((0.0..=100.0).contains(&usage));
        }
    }
}
