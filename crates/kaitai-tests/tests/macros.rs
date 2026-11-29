//! `kaitai_rs_macros::ksy!`: specs compiled in place, without build.rs.

mod tcp {
    kaitai_rs_macros::ksy!("../../vendor/kaitai_struct_formats/network/tcp_segment.ksy");
}

mod tcp_tree {
    kaitai_rs_macros::ksy!("../../vendor/kaitai_struct_formats/network/tcp_segment.ksy", tree = true, cache = true);
}

const SYN: &[u8] =
    &[0xc3, 0x50, 0x01, 0xbb, 0, 0, 0, 42, 0, 0, 0, 0, 0x50, 0x02, 0xfa, 0xf0, 0x12, 0x34, 0, 0, b'h', b'i'];

#[test]
fn ksy_macro() {
    let t = tcp::TcpSegment::parse(SYN).unwrap();
    assert_eq!((t.src_port, t.dst_port, t.seq_num), (50000, 443, 42));
    assert!(t.flags.syn && !t.flags.ack);
    assert_eq!(t.body, b"hi");
    let tree = tcp_tree::TcpSegment::parse(SYN).unwrap()._tree(&mut kaitai_rt::tree::Ctx::default(), None);
    assert!(tree
        .to_json()
        .contains(r#""name":"src_port","kind":"seq","ty":"u2be","node":{"s":null,"k":"int","v":"50000"}"#));
}
