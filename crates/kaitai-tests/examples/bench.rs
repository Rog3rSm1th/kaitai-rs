//! Parsing throughput: `cargo run --release -p kaitai-tests --example bench`.

use std::hint::black_box;
use std::time::{Duration, Instant};

use kaitai_rt::Reader;
use kaitai_tests::{lazy::Lazy, png::Png, tcp_segment::TcpSegment};

/// Runs `f` for about a second; prints the throughput over `bytes` per run.
mod eager {
    kaitai_rs_macros::ksy!("formats/lazy/lazy.ksy");
}

fn bench(name: &str, bytes: usize, mut f: impl FnMut()) {
    f();
    let (mut runs, start) = (0u32, Instant::now());
    while start.elapsed() < Duration::from_secs(1) {
        f();
        runs += 1;
    }
    let per_run = start.elapsed() / runs;
    let mb_s = bytes as f64 / per_run.as_secs_f64() / 1e6;
    println!("{name:<28} {:>10.1} µs/run {mb_s:>10.0} MB/s", per_run.as_secs_f64() * 1e6);
}

/// A PNG with `n` chunks of 32 bytes.
fn png(n: usize) -> Vec<u8> {
    let mut d = vec![0x89, b'P', b'N', b'G', 13, 10, 26, 10, 0, 0, 0, 13];
    d.extend_from_slice(b"IHDR");
    d.extend_from_slice(&[0, 0, 1, 0, 0, 0, 1, 0, 8, 2, 0, 0, 0, 0, 0, 0, 0]);
    for i in 0..n {
        let (ty, body): (&[u8], Vec<u8>) = match i % 3 {
            0 => (b"IDAT", vec![0x55; 32]),
            1 => (b"tEXt", [&b"Comment\0"[..], &[b'x'; 24]].concat()),
            _ => (b"pHYs", [&[0, 0, 0x0b, 0x13, 0, 0, 0x0b, 0x13, 1][..]].concat()),
        };
        d.extend_from_slice(&(body.len() as u32).to_be_bytes());
        d.extend_from_slice(ty);
        d.extend_from_slice(&body);
        d.extend_from_slice(&[0; 4]);
    }
    d.extend_from_slice(&[0, 0, 0, 0]);
    d.extend_from_slice(b"IEND");
    d.extend_from_slice(&[0; 4]);
    d
}

fn main() {
    let data = png(100_000);
    bench("png, 100k chunks", data.len(), || {
        black_box(Png::parse(black_box(&data)).unwrap());
    });

    let mut tcp = vec![0xc3, 0x50, 0x01, 0xbb, 0, 0, 0, 42, 0, 0, 0, 0, 0x60, 0x02, 0xfa, 0xf0, 0x12, 0x34, 0, 0];
    tcp.extend_from_slice(&[2, 4, 5, 0xb4]);
    tcp.extend_from_slice(&[0xab; 1400]);
    bench("tcp segment, 1.4 kB", tcp.len(), || {
        black_box(TcpSegment::parse(black_box(&tcp)).unwrap());
    });

    // Options::lazy: a table of 65535 fixed-size records (lazy.ksy).
    let n = 65_535usize;
    let mut table = (n as u16).to_le_bytes().to_vec();
    table.extend(std::iter::repeat_n([1u8, 2, 3, 4, 5, 0xa1], n + 2).flatten());
    table.push(0);
    bench("lazy table, 65k records: parse", table.len(), || {
        black_box(Lazy::parse(black_box(&table)).unwrap());
    });
    bench("lazy table: parse + read all", table.len(), || {
        let t = Lazy::parse(black_box(&table)).unwrap();
        black_box(t.records.iter().map(|r| r.unwrap().id).sum::<u32>());
    });

    bench("same table, eager (no Options::lazy)", table.len(), || {
        black_box(eager::Lazy::parse(black_box(&table)).unwrap());
    });

    let words = vec![0x5au8; 1 << 20];
    bench("read_u4be, 1 MB", words.len(), || {
        let mut r = Reader::new(black_box(&words));
        let mut acc = 0u32;
        while let Ok(v) = r.read_u4be() {
            acc = acc.wrapping_add(v);
        }
        black_box(acc);
    });
    bench("read_bits_int_be(3), 1 MB", words.len(), || {
        let mut r = Reader::new(black_box(&words));
        let mut acc = 0u64;
        while let Ok(v) = r.read_bits_int_be(3) {
            acc = acc.wrapping_add(v);
        }
        black_box(acc);
    });
    bench("read_bytes_term, 1 MB", words.len(), || {
        let mut r = Reader::new(black_box(&words));
        black_box(r.read_bytes_term(0, false, true, false).unwrap());
    });
}
