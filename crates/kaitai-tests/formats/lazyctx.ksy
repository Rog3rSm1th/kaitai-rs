meta:
  id: lazyctx
  endian: le
  encoding: ASCII
seq:
  - id: num_names
    type: u1
  - id: names
    type: strz
    repeat: expr
    repeat-expr: num_names
  - id: refs
    type: entry
    repeat: expr
    repeat-expr: 2
  # Parsed after `refs`, but used by their instances.
  - id: footer
    type: u1
types:
  entry:
    seq:
      - id: idx
        type: u1
      # An array of the root, read while parsing: passed by reference.
      - id: data
        size: _root.names[idx].length
      - id: num
        type:
          switch-on: idx
          cases:
            0: u1
            _: u2
    instances:
      # The same array, in an instance: a method argument.
      name:
        value: _root.names[idx]
      # Not parsed yet when the entry is read: a method argument too.
      footer_plus_idx:
        value: _root.footer + idx
      label:
        value: name + "#" + num.to_s
      doubled:
        value: num * 2
  # A format bug: this type contains itself unconditionally.
  broken:
    seq:
      - id: inner
        type: broken
