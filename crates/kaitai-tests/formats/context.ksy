meta:
  id: context
  endian: le
  encoding: ASCII
seq:
  - id: header
    type: header
  - id: sections
    type: section
    repeat: expr
    repeat-expr: header.num_sections
  # `_root` inside the root type is the root itself.
  - id: trailer
    size: _root.header.trailer_len
types:
  header:
    seq:
      - id: num_sections
        type: u1
      - id: word_size
        type: u1
      - id: trailer_len
        type: u1
      - id: tag
        type: strz
  section:
    seq:
      - id: num_words
        type: u1
      - id: body
        type: section_body
        size: num_words * _root.header.word_size
  section_body:
    seq:
      # Two levels up, and a value read through `_root`.
      - id: words
        size: _root.header.word_size
        repeat: expr
        repeat-expr: _parent.num_words
    instances:
      tag:
        value: _root.header.tag
      first_is_big:
        value: words[0][0] > _parent.num_words
      # Re-reads the parent's stream: the section starts with `num_words`.
      parent_first_byte:
        io: _parent._io
        pos: 0
        type: u1
      parent_stream_size:
        value: _parent._io.size
