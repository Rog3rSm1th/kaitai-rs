//! Formats copiés de https://github.com/kaitai-io/kaitai_struct_formats

use kaitai_tests::{tcp_segment::TcpSegment, udp_datagram::UdpDatagram};

#[test]
fn tcp_syn_with_options() {
    // En-tête TCP de 24 octets (data_offset = 6) avec l'option MSS = 1460.
    let pkt: &[u8] = &[
        0xc3, 0x50, // src_port 50000
        0x01, 0xbb, // dst_port 443
        0x00, 0x00, 0x00, 0x2a, // seq_num 42
        0x00, 0x00, 0x00, 0x00, // ack_num
        0x60, // data_offset 6, reserved 0
        0x02, // SYN
        0xfa, 0xf0, // window 64240
        0x12, 0x34, // checksum
        0x00, 0x00, // urgent
        0x02, 0x04, 0x05, 0xb4, // MSS 1460
        b'h', b'i',
    ];
    let t = TcpSegment::parse(pkt).unwrap();
    assert_eq!((t.src_port, t.dst_port, t.seq_num), (50000, 443, 42));
    assert_eq!(t.data_offset, 6);
    assert!(t.flags.syn && !t.flags.ack && !t.flags.fin);
    assert_eq!(t.window_size, 64240);
    assert_eq!(t.options, Some(&[0x02, 0x04, 0x05, 0xb4][..]));
    assert_eq!(t.body, b"hi");
}

#[test]
fn tcp_without_options() {
    let mut pkt = vec![0u8; 20];
    pkt[12] = 0x50; // data_offset 5
    pkt[13] = 0x11; // ACK + FIN
    let t = TcpSegment::parse(&pkt).unwrap();
    assert_eq!(t.options, None);
    assert!(t.flags.ack && t.flags.fin);
    assert!(t.body.is_empty());
}

#[test]
fn udp() {
    let pkt: &[u8] = &[0x00, 0x35, 0xd4, 0x31, 0x00, 0x0c, 0xbe, 0xef, 1, 2, 3, 4];
    let u = UdpDatagram::parse(pkt).unwrap();
    assert_eq!(u.src_port, 53);
    assert_eq!(u.dst_port, 54321);
    assert_eq!(u.length, 12);
    assert_eq!(u.body, &[1, 2, 3, 4]);
}
