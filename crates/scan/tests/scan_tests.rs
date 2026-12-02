use image::{ImageBuffer, Rgb};
use regscan_scan::*;
use tempfile::tempdir;

fn write_png(path: &std::path::Path, shade: u8) {
    let img: ImageBuffer<Rgb<u8>, Vec<u8>> = ImageBuffer::from_fn(40, 30, |x, _| Rgb([shade, (x * 5) as u8, 90]));
    img.save(path).unwrap();
}

#[test]
fn mock_serves_images_in_name_order_as_jpeg_then_runs_out() {
    let d = tempdir().unwrap();
    write_png(&d.path().join("b.png"), 200);
    write_png(&d.path().join("a.png"), 10);
    std::fs::write(d.path().join("notes.txt"), "x").unwrap();
    let s = MockScanner::from_folder(d.path()).unwrap();
    assert_eq!(s.remaining(), 2);
    assert_eq!(s.devices().unwrap().len(), 1);
    let a = s.scan(None, &ScanOptions::default()).unwrap();
    assert_eq!(&a[..3], &[0xff, 0xd8, 0xff]);
    let img = image::load_from_memory(&a).unwrap().to_rgb8();
    assert_eq!(img.dimensions(), (40, 30));
    assert!(img.get_pixel(0, 0)[0] < 60); // a.png first (dark red channel)
    s.scan(None, &ScanOptions::default()).unwrap();
    assert!(matches!(s.scan(None, &ScanOptions::default()), Err(ScanError::Device(_))));
}

#[test]
fn disconnected_mock_has_no_devices_and_cannot_scan() {
    let s = MockScanner::disconnected();
    assert!(s.devices().unwrap().is_empty());
    assert_eq!(s.scan(None, &ScanOptions::default()).unwrap_err(), ScanError::NoScanner);
}

#[test]
fn jpeg_conversion_rejects_garbage() {
    assert!(matches!(to_jpeg(b"not an image", 90), Err(ScanError::BadImage(_))));
}

#[test]
fn device_list_parsing_handles_one_many_and_none() {
    let none = r#"{"ok":true,"devices":[]}"#;
    assert!(parse_devices(none).unwrap().is_empty());
    let null = r#"{"ok":true,"devices":null}"#;
    assert!(parse_devices(null).unwrap().is_empty());
    let one = r#"{"ok":true,"devices":{"id":"{A}\\0000","name":"Epson V600"}}"#;
    assert_eq!(parse_devices(one).unwrap(), vec![ScannerInfo { id: "{A}\\0000".into(), name: "Epson V600".into() }]);
    let two = "noise line\r\n{\"ok\":true,\"devices\":[{\"id\":\"1\",\"name\":\"A\"},{\"id\":\"2\",\"name\":\"B\"}]}\r\n";
    assert_eq!(parse_devices(two).unwrap().len(), 2);
    assert!(parse_devices("garbage").is_err());
}

#[test]
fn wia_errors_become_actionable_messages() {
    assert_eq!(map_wia_error("NO_SCANNER"), ScanError::NoScanner);
    assert_eq!(map_wia_error("Exception: 0x80210015"), ScanError::NoScanner);
    assert_eq!(map_wia_error("COM error 0x80210006 busy"), ScanError::Busy);
    assert_eq!(map_wia_error("0x80210005"), ScanError::Offline);
    assert!(matches!(map_wia_error("0x80210017 lamp"), ScanError::Device(_)));
    assert!(matches!(map_wia_error("something else"), ScanError::Other(_)));
    let r = parse_scan_result(r#"{"ok":false,"message":"NO_SCANNER"}"#).unwrap_err();
    assert_eq!(r, ScanError::NoScanner);
    assert_eq!(parse_scan_result(r#"{"ok":true,"path":"C:\\t\\x.jpg"}"#).unwrap(), "C:\\t\\x.jpg");
}

#[test]
fn scan_script_embeds_settings_and_escapes_quotes() {
    let s = scan_script(Some("dev'ice"), &ScanOptions { dpi: 400, color: false, jpeg_quality: 90 }, "C:\\Users\\O'Neil\\x.jpg");
    assert!(s.contains("dev''ice"));
    assert!(s.contains("O''Neil"));
    assert!(s.contains("SetProp $item 6147 400"));
    assert!(s.contains("SetProp $item 6146 2"));
    assert!(!s.contains("__"));
}

#[cfg(not(windows))]
#[test]
fn wia_on_non_windows_says_unsupported() {
    assert_eq!(WiaScanner::new().devices().unwrap_err(), ScanError::Unsupported);
}
