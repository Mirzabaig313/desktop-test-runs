use super::*;

#[test]
fn wipe_zeroes_the_whole_mapping() {
    let mut memory = vec![0u8; 64];
    {
        // SAFETY: no GPU here: no submission reads the memory. `memory` outlives the buffer,
        // which this block drops before `memory` is read.
        unsafe {
            let mut buffer = HostBuffer::over(&mut memory);
            buffer.write(8, &[200; 40]);
            buffer.wipe();
        }
    }
    assert!(memory.iter().all(|&b| b == 0));
}

#[test]
fn wipe_front_zeroes_only_the_front_and_stops_at_the_end() {
    let mut memory = vec![7u8; 16];
    let wiped = crate::backend::wiped_by(|| {
        // SAFETY: no GPU here: no submission reads the memory. `memory` outlives the buffer,
        // which the closure drops before `memory` is read.
        unsafe {
            let mut buffer = HostBuffer::over(&mut memory);
            buffer.wipe_front(5);
            // Past the end: the whole mapping, no more.
            buffer.wipe_front(100);
        }
    });
    assert_eq!(wiped, 5 + 16);
    assert!(memory.iter().all(|&b| b == 0));

    let mut memory = vec![7u8; 16];
    {
        // SAFETY: as above: no GPU, and the buffer is dropped at the end of this block, before
        // `memory` is read.
        unsafe {
            let mut buffer = HostBuffer::over(&mut memory);
            buffer.wipe_front(5);
        }
    }
    assert_eq!(memory[..5], [0; 5]);
    assert_eq!(memory[5..], [7; 11]);
}

#[test]
fn wipe_range_zeroes_its_range_and_nothing_else() {
    let mut memory = vec![7u8; 100];
    let wiped = crate::backend::wiped_by(|| {
        // SAFETY: no GPU here: no submission reads the memory. `memory` outlives the buffer,
        // which the closure drops before `memory` is read.
        unsafe { HostBuffer::over(&mut memory).wipe_range(10..60) };
    });
    // Through the one wipe (`crate::backend::wipe`), which counts what it zeroes.
    assert_eq!(wiped, 50);
    for (at, byte) in memory.iter().enumerate() {
        assert_eq!(*byte == 0, (10..60).contains(&at), "byte {at}");
    }
}

#[test]
fn wipe_range_of_nothing_wipes_nothing() {
    let mut memory = vec![7u8; 16];
    let wiped = crate::backend::wiped_by(|| {
        // SAFETY: as above.
        unsafe {
            let mut buffer = HostBuffer::over(&mut memory);
            buffer.wipe_range(4..4);
            // A range that ends before it starts is empty too.
            buffer.wipe_range(Range { start: 9, end: 3 });
        }
    });
    assert_eq!(wiped, 0);
    assert!(memory.iter().all(|&b| b == 7));
}

#[test]
fn wipe_range_past_the_mapping_is_refused() {
    // The mapping is the first 16 bytes; the rest of the memory is a guard that stays 7.
    let mut memory = [7u8; 32];
    // SAFETY: as above; the range is checked before any byte is touched.
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
        HostBuffer::over(&mut memory[..16]).wipe_range(10..17);
    }));
    assert!(outcome.is_err());
    assert!(memory.iter().all(|&b| b == 7));
}

/// A name as a driver fills `VkPhysicalDeviceProperties::deviceName`: the text, then zeros.
fn raw_name(text: &[u8]) -> [std::ffi::c_char; vk::MAX_PHYSICAL_DEVICE_NAME_SIZE] {
    let mut raw = [0; vk::MAX_PHYSICAL_DEVICE_NAME_SIZE];
    for (slot, byte) in raw.iter_mut().zip(text) {
        *slot = std::ffi::c_char::from_ne_bytes([*byte]);
    }
    raw
}

#[test]
fn names_keep_printable_ascii_and_spaces_become_underscores() {
    let name = DeviceName::from_driver(&raw_name(b"Mali-G720 MC8"));
    assert_eq!(name.as_str(), "Mali-G720_MC8");
    let name = DeviceName::from_driver(&raw_name(b"Adreno (TM) 830"));
    assert_eq!(name.as_str(), "Adreno_(TM)_830");
}

#[test]
fn the_name_is_cut_at_64_bytes() {
    assert_eq!(MAX_DEVICE_NAME_BYTES, 64);
    let name = DeviceName::from_driver(&raw_name(&[b'a'; 100]));
    assert_eq!(name.as_str(), "a".repeat(64));
    let exact = DeviceName::from_driver(&raw_name(&[b'b'; MAX_DEVICE_NAME_BYTES]));
    assert_eq!(exact.as_str(), "b".repeat(64));
}

#[test]
fn a_name_without_nul_ends_at_the_array() {
    let full = [b'x'; vk::MAX_PHYSICAL_DEVICE_NAME_SIZE];
    assert_eq!(
        DeviceName::from_driver(&raw_name(&full)).as_str(),
        "x".repeat(64)
    );
    // A slice shorter than the cut, with no NUL, ends at its end.
    let short: Vec<std::ffi::c_char> = b"abc"
        .iter()
        .map(|&b| std::ffi::c_char::from_ne_bytes([b]))
        .collect();
    assert_eq!(DeviceName::from_driver(&short).as_str(), "abc");
    assert_eq!(DeviceName::from_driver(&[]).as_str(), "");
}

#[test]
fn bytes_outside_printable_ascii_become_question_marks() {
    let name = DeviceName::from_driver(&raw_name(b"A\x07B\n\xc3\xa9\x7fC"));
    assert_eq!(name.as_str(), "A?B????C");
}

#[test]
fn the_name_stops_at_the_first_nul() {
    let name = DeviceName::from_driver(&raw_name(b"abc\0def"));
    assert_eq!(name.as_str(), "abc");
}

#[test]
fn an_equals_sign_becomes_a_question_mark() {
    // The log line is `gpu=<name>`: a name with `=` must not read as another key.
    let name = DeviceName::from_driver(&raw_name(b"a=b MC=8"));
    assert_eq!(name.as_str(), "a?b_MC?8");
}

const CAPABILITIES_2: &CStr = khr::get_surface_capabilities2::NAME;
const SURFACE_MAINTENANCE: &CStr = ext::surface_maintenance1::NAME;
const SWAPCHAIN_MAINTENANCE: &CStr = ext::swapchain_maintenance1::NAME;

#[test]
fn fences_need_both_instance_extensions() {
    assert!(lists_both_maintenance_extensions(&[
        CAPABILITIES_2,
        SURFACE_MAINTENANCE
    ]));
    assert!(lists_both_maintenance_extensions(&[
        c"VK_KHR_surface",
        SURFACE_MAINTENANCE,
        PLATFORM_SURFACE,
        CAPABILITIES_2,
    ]));
    assert!(!lists_both_maintenance_extensions(&[CAPABILITIES_2]));
    assert!(!lists_both_maintenance_extensions(&[SURFACE_MAINTENANCE]));
    assert!(!lists_both_maintenance_extensions(&[]));
    // The device extension and its feature are not enough while the instance pair is off.
    assert!(!present_fences_available(
        false,
        &[khr::swapchain::NAME, SWAPCHAIN_MAINTENANCE],
        true
    ));
}

#[test]
fn fences_need_the_device_extension_and_feature() {
    let listed = [khr::swapchain::NAME, SWAPCHAIN_MAINTENANCE];
    assert!(present_fences_available(true, &listed, true));
    // The extension is listed and the feature reads false.
    assert!(!present_fences_available(true, &listed, false));
    // The feature reads true and the extension is not listed.
    assert!(!present_fences_available(
        true,
        &[khr::swapchain::NAME],
        true
    ));
    assert!(!present_fences_available(true, &[], true));
}

/// A made-up platform surface extension: the list is the same for every platform.
const PLATFORM_SURFACE: &CStr = c"VK_EXAMPLE_platform_surface";

#[test]
fn surface_comes_first_and_repeats_are_dropped() {
    let platform = [
        PLATFORM_SURFACE,
        khr::surface::NAME,
        PLATFORM_SURFACE,
        CAPABILITIES_2,
    ];
    assert_eq!(
        instance_extension_names(&platform, false),
        [khr::surface::NAME, PLATFORM_SURFACE, CAPABILITIES_2]
    );
    assert_eq!(
        instance_extension_names(&platform, true),
        [
            khr::surface::NAME,
            PLATFORM_SURFACE,
            CAPABILITIES_2,
            SURFACE_MAINTENANCE
        ]
    );
    assert_eq!(instance_extension_names(&[], false), [khr::surface::NAME]);
}

#[test]
fn without_fences_the_extensions_are_todays() {
    let surface = PLATFORM_SURFACE;
    assert_eq!(
        instance_extension_names(&[surface], false),
        [khr::surface::NAME, surface]
    );
    assert_eq!(
        device_extension_names(false, false, false),
        [khr::swapchain::NAME]
    );
    // With them, the pair and the device extension are added and nothing else.
    assert_eq!(
        instance_extension_names(&[surface], true),
        [
            khr::surface::NAME,
            surface,
            CAPABILITIES_2,
            SURFACE_MAINTENANCE
        ]
    );
    assert_eq!(
        device_extension_names(true, false, false),
        [khr::swapchain::NAME, SWAPCHAIN_MAINTENANCE]
    );
}

#[test]
fn precise_occlusion_needs_the_report_and_the_feature() {
    // The report is on and the device lists the feature: enabled.
    assert!(precise_occlusion_available(true, true));
    // The device does not list it.
    assert!(!precise_occlusion_available(true, false));
    // The report is off: the feature stays off, listed or not.
    assert!(!precise_occlusion_available(false, true));
    assert!(!precise_occlusion_available(false, false));
}

#[test]
fn format_lists_are_core_or_an_extension() {
    let listed = [khr::swapchain::NAME, khr::image_format_list::NAME];
    let (old, new) = (vk::API_VERSION_1_1, vk::API_VERSION_1_2);
    assert_eq!(FormatLists::of(true, new, &[]), FormatLists::Core);
    assert_eq!(FormatLists::of(true, new, &listed), FormatLists::Core);
    assert_eq!(FormatLists::of(true, old, &listed), FormatLists::Extension);
    assert_eq!(FormatLists::of(true, old, &[]), FormatLists::Without);
    // A build with no such image enables nothing.
    for version in [old, new] {
        let none = FormatLists::of(false, version, &listed);
        assert_eq!((none, none.extension()), (FormatLists::Without, None));
    }
    let enabled = [FormatLists::Core, FormatLists::Extension].map(FormatLists::extension);
    assert_eq!(enabled, [None, Some(khr::image_format_list::NAME)]);
}

const INCREMENTAL_PRESENT: &CStr = khr::incremental_present::NAME;

#[test]
fn incremental_present_needs_the_extension() {
    let listed = [khr::swapchain::NAME, INCREMENTAL_PRESENT];
    // The backend asked for it and the device lists it: enabled.
    assert!(incremental_present_available(true, &listed));
    // The device does not list it.
    assert!(!incremental_present_available(
        true,
        &[khr::swapchain::NAME, SWAPCHAIN_MAINTENANCE]
    ));
    assert!(!incremental_present_available(true, &[]));
    // It is listed and the backend did not ask, as for every config: nothing is enabled.
    assert!(!incremental_present_available(false, &listed));
    assert!(!incremental_present_available(false, &[]));
    // The name is added to the device's list exactly when it is available, after the others.
    assert_eq!(
        device_extension_names(false, true, false),
        [khr::swapchain::NAME, INCREMENTAL_PRESENT]
    );
    assert_eq!(
        device_extension_names(true, true, false),
        [
            khr::swapchain::NAME,
            SWAPCHAIN_MAINTENANCE,
            INCREMENTAL_PRESENT
        ]
    );
    assert_eq!(
        device_extension_names(false, false, false),
        [khr::swapchain::NAME]
    );
}

#[test]
fn the_pair_waits_for_a_qualifying_device() {
    // The instance lists the pair, and no device gives fences: it is made again without it.
    assert!(!keeps_maintenance_pair(true, 0));
    assert!(keeps_maintenance_pair(true, 1));
    assert!(keeps_maintenance_pair(true, 2));
    // An instance that does not list the pair never had it.
    assert!(!keeps_maintenance_pair(false, 1));
}

#[test]
fn the_khr_name_alone_enables_nothing() {
    // The KHR form needs a newer `ash`; its names alone turn nothing on.
    assert!(!lists_both_maintenance_extensions(&[
        CAPABILITIES_2,
        c"VK_KHR_surface_maintenance1"
    ]));
    assert!(!present_fences_available(
        true,
        &[khr::swapchain::NAME, c"VK_KHR_swapchain_maintenance1"],
        true
    ));
}

const DISPLAY_TIMING: &CStr = google::display_timing::NAME;

#[test]
fn display_timing_needs_the_extension() {
    let listed = [khr::swapchain::NAME, DISPLAY_TIMING];
    // The backend asked for it and the device lists it: enabled.
    assert!(display_timing_available(true, &listed));
    // The device does not list it.
    assert!(!display_timing_available(true, &[khr::swapchain::NAME]));
    assert!(!display_timing_available(true, &[]));
    // It is listed and the backend did not ask (the stage is off): nothing is enabled.
    assert!(!display_timing_available(false, &listed));
    assert!(!display_timing_available(false, &[]));
}

#[test]
fn display_timing_joins_the_device_extensions_last() {
    assert_eq!(
        device_extension_names(false, false, true),
        [khr::swapchain::NAME, DISPLAY_TIMING]
    );
    assert_eq!(
        device_extension_names(true, true, true),
        [
            khr::swapchain::NAME,
            SWAPCHAIN_MAINTENANCE,
            INCREMENTAL_PRESENT,
            DISPLAY_TIMING
        ]
    );
    // Without it the list is the one the device got before.
    assert_eq!(
        device_extension_names(true, true, false),
        [
            khr::swapchain::NAME,
            SWAPCHAIN_MAINTENANCE,
            INCREMENTAL_PRESENT
        ]
    );
}
