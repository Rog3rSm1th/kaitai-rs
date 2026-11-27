use kaitai_tests::params::*;

#[test]
fn params_are_passed_and_stored() {
    let data: &[u8] = &[3, 1, 5, 6, 7, 8, 9, 10, 1, 1, 2, 1, 3, 0];
    let p = Params::parse(data).unwrap();
    assert_eq!(p.rows.len(), 2);
    let row = &p.rows[0];
    assert_eq!((row.len, row.signed, row.kind), (3, true, Kind::Wide));
    assert_eq!(row.cells, vec![5, 6, 7]);
    assert_eq!(row.first_cell().unwrap(), -5);
    assert_eq!(p.rows[1].cells, vec![8, 9, 10]);
}

#[test]
fn types_with_params_can_be_parsed_directly() {
    let row = Row::parse(&[1, 2], 2, false, Kind::Narrow).unwrap();
    assert_eq!(row.cells, vec![1, 2]);
    assert_eq!(row.first_cell().unwrap(), 1);
}

#[test]
fn recursive_types_are_boxed() {
    // width = 0, so both rows are empty and the tree starts at byte 2.
    let data: &[u8] = &[0, 0, 1, 1, 2, 1, 3, 0];
    let p = Params::parse(data).unwrap();
    assert_eq!(p.tree.value, 1);
    // The recursive field is stored as `Option<Box<Node>>`.
    let child: &Node = p.tree.child.as_deref().unwrap();
    assert_eq!(child.value, 2);
    assert_eq!(child.child.as_ref().unwrap().value, 3);
    assert!(child.child.as_ref().unwrap().child.is_none());
}
