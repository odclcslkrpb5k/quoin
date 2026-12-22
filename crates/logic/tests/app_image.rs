//! What an `AppImage` is called, and the answer of the program that reads it.
#![expect(clippy::expect_used, reason = "a failure here is a failed test")]

use logic::{APP_ANSWER_MAX, APP_ICON_MAX, AppAbout, Pixels, is_app_image};
use proptest::prelude::*;

fn answer(name: &str, version: &str, (width, height): (u32, u32), pixels: &[u32]) -> Vec<u8> {
    let mut out = b"QUOIN-APPIMAGE 1\n".to_vec();
    for text in [name, version] {
        out.extend(u32::try_from(text.len()).expect("short").to_le_bytes());
        out.extend(text.as_bytes());
    }
    out.extend([width, height].into_iter().flat_map(u32::to_le_bytes));
    out.extend(pixels.iter().flat_map(|pixel| pixel.to_ne_bytes()));
    out
}

#[test]
fn an_answer_is_read_whole_or_not_at_all() {
    let good = answer("FreeCAD", "1.1", (2, 1), &[0xFF00_80FF, 0]);
    let about = AppAbout::parse(&good).expect("it is right");
    assert_eq!((about.name.as_deref(), about.version.as_deref()), (Some("FreeCAD"), Some("1.1")));
    assert_eq!(about.icon, Some(Pixels { width: 2, height: 1, pixels: vec![0xFF00_80FF, 0] }));
    assert_eq!(AppAbout::parse(&answer("", "", (0, 0), &[])), Some(AppAbout::default()));
    for length in 0..good.len() {
        assert_eq!(AppAbout::parse(good.get(..length).expect("shorter")), None, "{length} bytes");
    }
    let more = [good.as_slice(), b"x"].concat();
    let wrong = [
        more,
        answer("a\nb", "", (0, 0), &[]),
        answer(&"n".repeat(1025), "", (0, 0), &[]),
        answer("", "", (0, 1), &[]),
        // Brighter than its opacity.
        answer("", "", (1, 1), &[0x80FF_0000]),
        answer("", "", (APP_ICON_MAX + 1, 1), &[0; 257]),
    ];
    for wrong in wrong {
        assert_eq!(AppAbout::parse(&wrong), None);
    }
    let side = usize::try_from(APP_ICON_MAX).expect("small");
    let largest = answer(
        &"n".repeat(1024),
        &"v".repeat(1024),
        (APP_ICON_MAX, APP_ICON_MAX),
        &vec![0; side * side],
    );
    assert!(AppAbout::parse(&largest).is_some() && largest.len() <= APP_ANSWER_MAX);
}

#[test]
fn the_label_has_the_most_exact_version() {
    for (file, name, version, wanted) in [
        ("FreeCAD_26.3rc2-Linux-x86_64.AppImage", "FreeCAD", "26.3.0", "FreeCAD 26.3rc2"),
        (
            "Snapmaker_Orca_Linux_AppImage_Ubuntu2404_V2.4.1-alpha.AppImage",
            "Orca",
            "2.4.1",
            "Orca 2.4.1-alpha",
        ),
        ("app-1.2.3-rc.2.appimage", "App", "", "App 1.2.3-rc.2"),
        ("app 1.2.beta1 x.AppImage", "App", "", "App 1.2.beta1"),
        // No version in the name: parts of it that aren't, and none at all.
        ("tool-x86_64.AppImage", "Tool", "3.1", "Tool 3.1"),
        ("tool-1.2foo-7.AppImage", "Tool", "3.1", "Tool 3.1"),
        ("tool-1.2-final.AppImage", "Tool", "", "Tool 1.2"),
        ("tool.AppImage", "Tool", "", "Tool"),
        ("tool-3.1.AppImage", "Tool 3.1", "", "Tool 3.1"),
    ] {
        let about = AppAbout::parse(&answer(name, version, (0, 0), &[])).expect("it is right");
        assert_eq!(about.label(file).as_deref(), Some(wanted), "{file}");
    }
    assert_eq!(AppAbout::default().label("tool-1.2.AppImage"), None, "it has no name");
    assert!(is_app_image("a.appIMAGE") && is_app_image("é.AppImage"));
    assert!(!is_app_image(".AppImage") && !is_app_image("a.AppImage.zst") && !is_app_image("€"));
}

#[test]
fn an_icon_sits_in_the_middle_of_its_square() {
    let red = 0xFFFF_0000;
    let wide = Pixels { width: 4, height: 2, pixels: vec![red; 8] };
    let square = wide.in_square(2);
    assert_eq!(square.pixels, [red, red, 0, 0]);
    // Smaller than the square: as it is.
    let dot = Pixels { width: 1, height: 1, pixels: vec![red] };
    assert_eq!(dot.in_square(3).pixels, [0, 0, 0, 0, red, 0, 0, 0, 0]);
    // Half red and half nothing is red at half its strength.
    let half = Pixels { width: 2, height: 2, pixels: vec![red, 0, 0, red] };
    assert_eq!(half.in_square(1).pixels, [0x8080_0000]);
}

proptest! {
    #[test]
    fn every_picture_fits(width in 1..60_u32, height in 1..60_u32, side in 1..70_u32, pixel: u8) {
        let pixel = u32::from_be_bytes([pixel; 4]);
        let count = |width: u32, height| usize::try_from(width.saturating_mul(height)).expect("small");
        let square = Pixels { width, height, pixels: vec![pixel; count(width, height)] }.in_square(side);
        prop_assert_eq!(square.pixels.len(), count(side, side));
        prop_assert!(square.pixels.iter().all(|&other| other == pixel || other == 0));
        prop_assert!(pixel == 0 || square.pixels.contains(&pixel));
    }
}
