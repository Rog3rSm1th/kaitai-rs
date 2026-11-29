//! `Options::serde`: generated types implement `serde::Serialize`.

mod png {
    kaitai_rs_macros::ksy!("../../vendor/kaitai_struct_formats/image/png.ksy", serde = true, tree = true, cache = true);
}

#[test]
fn png_as_json() {
    let mut d = vec![0x89, b'P', b'N', b'G', 13, 10, 26, 10, 0, 0, 0, 13];
    d.extend_from_slice(b"IHDR");
    d.extend_from_slice(&[0, 0, 0, 3, 0, 0, 0, 2, 8, 6, 0, 0, 0, 1, 2, 3, 4]);
    d.extend_from_slice(&[0, 0, 0, 2]);
    d.extend_from_slice(b"tEXta\0");
    d.extend_from_slice(&[1, 2, 3, 4, 0, 0, 0, 0]);
    d.extend_from_slice(b"IEND");
    d.extend_from_slice(&[1, 2, 3, 4]);
    let img = png::Png::parse(&d).unwrap();
    let v = serde_json::to_value(&img).unwrap();
    assert_eq!(v["ihdr"]["width"], 3);
    assert_eq!(v["ihdr"]["color_type"], "truecolor_alpha");
    assert_eq!(v["magic"], serde_json::json!([0x89, 80, 78, 71, 13, 10, 26, 10]));
    // Switch-ons are their value; internal fields are not serialized.
    assert_eq!(v["chunks"][0]["body"]["keyword"], "a");
    assert!(v["chunks"][0].get("_io").is_none() && v.get("_spans").is_none());
    assert_eq!(v["chunks"][1]["type_raw"], serde_json::json!([73, 69, 78, 68]));
}
