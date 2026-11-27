use kaitai_tests::context::*;

#[test]
fn parent_and_root_values() {
    let data: &[u8] = &[
        2, 2, 3, b'h', b'i', 0, // header: 2 sections, 2-byte words, 3-byte trailer, tag "hi"
        1, 0xff, 0x00, // section 0: 1 word
        2, 1, 2, 3, 4, // section 1: 2 words
        b'e', b'n', b'd', // trailer
    ];
    let c = Context::parse(data).unwrap();
    assert_eq!(c.sections.len(), 2);
    assert_eq!(c.sections[0].body.words, vec![&[0xff, 0x00][..]]);
    assert_eq!(c.sections[1].body.words, vec![&[1, 2][..], &[3, 4][..]]);
    assert_eq!(c.trailer, b"end");
    // Instances can use `_root` / `_parent` values too: they are stored.
    assert_eq!(c.sections[1].body.tag().unwrap(), "hi");
    assert!(c.sections[0].body.first_is_big().unwrap());
    assert!(!c.sections[1].body.first_is_big().unwrap());
    // `_parent._io` is the stream the section was parsed from: the whole file.
    assert_eq!(c.sections[1].body.parent_first_byte().unwrap(), 2);
    assert_eq!(c.sections[1].body.parent_stream_size().unwrap(), data.len() as i64);
}

#[test]
fn implicit_parameters_appear_in_standalone_parse() {
    // Parsed on its own, `section_body` needs the values its parent and root
    // would have provided, sorted by name: `_parent._io`, `_parent.num_words`,
    // `_root.header.tag`, `_root.header.word_size`.
    let parent_io = kaitai_rt::Reader::new(&[0]);
    let body = SectionBody::parse(&[9, 9, 9], parent_io, 3, "x", 1).unwrap();
    assert_eq!(body.words, vec![&[9][..], &[9][..], &[9][..]]);
    assert_eq!(body.tag().unwrap(), "x");
}
