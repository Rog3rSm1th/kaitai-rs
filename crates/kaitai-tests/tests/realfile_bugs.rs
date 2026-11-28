//! Regressions found by parsing real files (`kaitai-formats`'s
//! `examples/real_files.rs`).

use kaitai_rt::Error;
use kaitai_tests::realfile_bugs::*;

const DATA: &[u8] = &[
    9, 10, 11, 12, // pad, sub (3 bytes)
    2,  // num_headers
    9, 2, // header 0: names at 9, 2 bytes
    9, 1, // header 1
    b'h', b'i', // names
];

#[test]
fn imported_root_reads_its_own_stream() {
    let r = RealfileBugs::parse(DATA).unwrap();
    // `_root._io` of `subfmt` is its 3-byte substream, not the whole file.
    assert_eq!(r.sub.second_via_root().unwrap(), 11);
}

#[test]
fn streams_reached_through_instances_are_lazy() {
    let r = RealfileBugs::parse(DATA).unwrap();
    let headers = r.headers().unwrap();
    assert_eq!(headers.len(), 2);
    // `_root.names._io` is a method argument, evaluated by the caller.
    let names = r.names().unwrap();
    assert_eq!(names.data, b"hi");
    assert_eq!(headers[1].name(names._io()).unwrap(), b"hi");
}

#[test]
fn repeat_eos_without_progress_stops() {
    let r = RealfileBugs::parse(DATA).unwrap();
    assert_eq!(r.endless().unwrap_err(), Error::NoProgress { pos: 0 });
}
