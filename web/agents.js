// The agent demo (#agents): an agent given a folder of photos and one
// instruction, played back. Its commands and their outputs are real: they
// were run with kaitai 0.1.6 on the four files whose bytes are drawn on the
// right, made with Pillow (a gradient each; EXIF with GPS, a comment, a text
// chunk, a zip appended). The IDE keeps running
// underneath: going back to it (#) finds it as it was.
(() => {
  const $ = (id) => document.getElementById(id);
  const page = $('agents');
  const log = $('ag-log');
  const filesEl = $('ag-files');

  /// [command, output, exit code], as run in a folder holding photos/.
  const RUNS = [
    ["kaitai photos/*", "photos/banner.png  PNG image · 200×40 · RGB, 8-bit · 388 bytes\n                   contains zip at 0xee → kaitai scan\nphotos/beach.jpg   JPEG image · 160×120 · 3 components · 2.0 KiB\nphotos/logo.png    PNG image · 64×64 · RGB, 8-bit · 160 bytes\nphotos/team.jpg    JPEG image · 160×120 · 3 components · 1.6 KiB\n", 0],
    ["kaitai audit photos/", "photos/banner.png  png · 61.3% read by fields · hidden data\n  0xee..0x184  150 bytes  after the end of png: contains zip at 0xee → kaitai scan\nphotos/beach.jpg  jpeg · 99.8% read by fields · clean\n  (+3 of padding: -a shows them)\nphotos/logo.png  png · 100% read by fields · clean\nphotos/team.jpg  jpeg · 100% read by fields · clean\n4 files: 3 clean, 1 hidden data\n", 0],
    ["kaitai scan -x extracted/ photos/banner.png", "offset       bytes  what\n0x0000         238  png - PNG (Portable Network Graphics) file\n0x00ee         150  zip - ZIP archive file\nwrote extracted/0.png\nwrote extracted/ee.zip\n2 files written to extracted/\n", 0],
    ["unzip -p extracted/ee.zip | head -1", "draft pricing: do not publish\n", 0],
    ["kaitai get photos/beach.jpg 'segments[2]' | grep -E 'tag =|\\.value =' | sed 's/.*\\.ifd0\\.//'", "fields[0].tag = make (271)  [instance]\nfields[0].data.value = 46 75 6a 69 66 69 6c 6d \"Fujifilm\" (8 bytes)  [bytes @0x5c+9]\nfields[1].tag = model (272)  [instance]\nfields[1].data.value = 58 2d 54 33 30 \"X-T30\" (5 bytes)  [bytes @0x66+6]\nfields[2].tag = modify_date (306)  [instance]\nfields[2].data.value = 32 30 32 36 3a 30 37 3a 31 34 20 31 38 3a 34 32 … \"2026:07:14 18:42\" (19 bytes)  [bytes @0x6c+20]\nfields[3].tag = gps_info (34853)  [instance]\nfields[3].sub_ifd.fields[0].gps_tag = gps_latitude_ref (1)  [instance]\nfields[3].sub_ifd.fields[0].data.value = 4e (1 byte)  [bytes @0x8a+2]\nfields[3].sub_ifd.fields[1].gps_tag = gps_latitude (2)  [instance]\nfields[3].sub_ifd.fields[1].data.values[0].value = 48.0  [instance]\nfields[3].sub_ifd.fields[1].data.values[1].value = 51.0  [instance]\nfields[3].sub_ifd.fields[1].data.values[2].value = 29.6  [instance]\nfields[3].sub_ifd.fields[2].gps_tag = gps_longitude_ref (3)  [instance]\nfields[3].sub_ifd.fields[2].data.value = 57 (1 byte)  [bytes @0xa2+2]\nfields[3].sub_ifd.fields[3].gps_tag = gps_longitude (4)  [instance]\nfields[3].sub_ifd.fields[3].data.values[0].value = 3.0  [instance]\nfields[3].sub_ifd.fields[3].data.values[1].value = 0.0  [instance]\nfields[3].sub_ifd.fields[3].data.values[2].value = 41.2  [instance]\n", 0],
    ["mkdir -p public; for f in photos/*; do kaitai redact --json \"$f\" --out \"public/${f#photos/}\"; done", "{\"file\":\"photos/banner.png\",\"out\":\"public/banner.png\",\"removed\":[{\"path\":\"chunks[0]\",\"what\":\"text (author, comment, software...)\",\"block\":\"(chunk tEXt)\",\"at\":[33,62]}],\"bytes_removed\":29,\"fixed\":[]}\n{\"file\":\"photos/beach.jpg\",\"out\":\"public/beach.jpg\",\"removed\":[{\"path\":\"segments[2]\",\"what\":\"EXIF or XMP (camera, GPS, dates)\",\"block\":\"(segment app1)\",\"at\":[20,230]}],\"bytes_removed\":210,\"fixed\":[]}\n{\"file\":\"photos/logo.png\",\"out\":\"public/logo.png\",\"removed\":[],\"bytes_removed\":0,\"fixed\":[]}\n{\"file\":\"photos/team.jpg\",\"out\":\"public/team.jpg\",\"removed\":[{\"path\":\"segments[2]\",\"what\":\"comment\",\"block\":\"(segment com)\",\"at\":[20,59]}],\"bytes_removed\":39,\"fixed\":[]}\n", 0],
    ["kaitai audit public/", "public/banner.png  png · 58.2% read by fields · hidden data\n  0xd1..0x167  150 bytes  after the end of png: contains zip at 0xd1 → kaitai scan\npublic/beach.jpg  jpeg · 100% read by fields · clean\npublic/logo.png  png · 100% read by fields · clean\npublic/team.jpg  jpeg · 100% read by fields · clean\n4 files: 3 clean, 1 hidden data\n", 0],
    ["truncate -s 209 public/banner.png", "", 0],
    ["kaitai compare photos/beach.jpg public/beach.jpg", "photos/beach.jpg → public/beach.jpg (jpeg): 0 changed, 0 added, 1 removed\n- segments[2]: (segment app1)  [@0x14+210]\n", 0],
    ["kaitai audit public/", "public/banner.png  png · 100% read by fields · clean\npublic/beach.jpg  jpeg · 100% read by fields · clean\npublic/logo.png  png · 100% read by fields · clean\npublic/team.jpg  jpeg · 100% read by fields · clean\n4 files: 4 clean\n", 0],
  ];

  /// The files, block by block: [name, start, end, kind, label]. Kinds:
  /// head (structure), table, img (image data), meta, hidden; all are drawn
  /// unknown until the agent has read the file.
  const FILES = {
    'banner.png': {
      size: 388,
      blocks: [
        ['signature, IHDR', 0, 33, 'head', 'IHDR'],
        ['chunks[0] tEXt', 33, 62, 'meta', 'tEXt'],
        ['chunks[1] IDAT', 62, 226, 'img', 'IDAT · image'],
        ['chunks[2] IEND', 226, 238, 'head', ''],
        ['after the end of the PNG', 238, 388, 'hidden', 'zip'],
      ],
    },
    'beach.jpg': {
      size: 2016,
      blocks: [
        ['segments[0..1] SOI, APP0', 0, 20, 'head', ''],
        ['segments[2] APP1: EXIF', 20, 230, 'meta', 'EXIF'],
        ['segments[3..9] DQT, SOF0, DHT', 230, 819, 'table', 'tables'],
        ['segments[10] SOS: image data', 819, 2016, 'img', 'SOS · image data'],
      ],
    },
    'logo.png': {
      size: 160,
      blocks: [
        ['signature, IHDR', 0, 33, 'head', 'IHDR'],
        ['chunks[0] IDAT', 33, 148, 'img', 'IDAT · image'],
        ['chunks[1] IEND', 148, 160, 'head', ''],
      ],
    },
    'team.jpg': {
      size: 1601,
      blocks: [
        ['segments[0..1] SOI, APP0', 0, 20, 'head', ''],
        ['segments[2] COM: comment', 20, 59, 'meta', ''],
        ['segments[3..9] DQT, SOF0, DHT', 59, 648, 'table', 'tables'],
        ['segments[10] SOS: image data', 648, 1601, 'img', 'SOS · image data'],
      ],
    },
  };

  const PROMPT =
    'photos/ goes on our public website tomorrow. Make sure these files give away nothing but the pictures, and put safe copies in public/.';

  // What happens on the right as lines come out.
  const fx = {
    // Read: its blocks take the colors of their kinds, left to right.
    know: (f, desc) => {
      const c = cards[f];
      c.desc.textContent = desc;
      c.el.classList.add('known');
      for (const b of c.blocks) {
        if (b.kind === 'hidden') continue;
        b.el.classList.replace('k-unread', `k-${b.kind}`);
        b.label.textContent = b.text;
      }
    },
    hide: (f, i, label) => {
      const b = cards[f].blocks[i];
      b.el.className = 'ag-blk k-hidden flag';
      b.label.textContent = label;
    },
    flag: (f, i) => cards[f].blocks[i].el.classList.add('flag', ...(instant ? ['ag-now'] : [])),
    /// A finding; with `block`, struck out once that block is cut.
    tag: (f, text, kind = 'bad', block) => {
      const t = node('span', `ag-tag t-${kind}`);
      t.textContent = text;
      if (block !== undefined) t.dataset.block = block;
      cards[f].tags.append(t);
    },
    cut: (f, i) => {
      const c = cards[f];
      const b = c.blocks[i];
      b.el.classList.add('cut');
      later(() => {
        b.el.classList.add('gone');
        for (const t of c.tags.querySelectorAll(`[data-block="${i}"]`)) t.classList.add('removed');
      }, 420);
      const to = c.size - (b.end - b.start);
      count(c.sizeEl, c.size, to, ' bytes');
      c.size = to;
    },
    copy: (f) => {
      cards[f].path.textContent = 'public/';
      cards[f].el.classList.add('copied');
    },
    stamp: (f) => cards[f].el.classList.add('clean'),
  };

  /// The session. `say`: what the agent writes; `tools`: the commands it
  /// runs, with what each line of their output does on the right.
  const STEPS = [
    {
      ch: 0,
      say: 'First, what each file really is: from its bytes, not its name.',
      tools: [
        {
          run: 0,
          on: [
            [/^photos\/banner/, () => fx.know('banner.png', 'PNG image · 200×40')],
            [/contains zip/, () => fx.tag('banner.png', 'a zip inside', 'warn', 4)],
            [/^photos\/beach/, () => fx.know('beach.jpg', 'JPEG image · 160×120')],
            [/^photos\/logo/, () => fx.know('logo.png', 'PNG image · 64×64')],
            [/^photos\/team/, () => fx.know('team.jpg', 'JPEG image · 160×120')],
          ],
        },
      ],
    },
    {
      ch: 1,
      say: 'banner.png carries a ZIP archive. `kaitai audit` looks in every file for bytes that no field of its format reads.',
      tools: [{ run: 1, on: [[/^ {2}0xee/, () => fx.hide('banner.png', 4, '150 bytes after the end')]] }],
    },
    {
      ch: 2,
      say: 'What does that archive hold?',
      tools: [
        { run: 2, on: [[/zip - ZIP/, () => fx.hide('banner.png', 4, 'zip')]] },
        { run: 3, on: [[/draft pricing/, () => fx.tag('banner.png', 'zip: draft pricing, not to publish', 'bad', 4)]] },
      ],
    },
    {
      ch: 2,
      say: 'Not for the website. Then metadata: cameras write EXIF into JPEGs, sometimes with the place. The EXIF segment of beach.jpg:',
      tools: [
        {
          run: 4,
          on: [
            [/"X-T30"/, () => (fx.flag('beach.jpg', 1), fx.tag('beach.jpg', 'camera: Fujifilm X-T30', 'bad', 1))],
            [/"2026:07:14/, () => fx.tag('beach.jpg', 'date: 2026-07-14 18:42', 'bad', 1)],
            [/values\[2\]\.value = 41\.2/, () => fx.tag('beach.jpg', 'GPS: 48°51′29.6″N 3°0′41.2″W', 'bad', 1)],
          ],
        },
      ],
    },
    {
      ch: 3,
      say: 'The camera, the date and where it was taken. `kaitai redact` removes such blocks whole and parses the copy again to check that the rest is the same; with `--json` I get a report to read back.',
      tools: [
        {
          run: 5,
          on: [
            [/"photos\/banner/, () => (fx.copy('banner.png'), fx.flag('banner.png', 1), fx.tag('banner.png', 'tEXt: author', 'bad', 1), later(() => fx.cut('banner.png', 1), 250))],
            [/"photos\/beach/, () => (fx.copy('beach.jpg'), later(() => fx.cut('beach.jpg', 1), 250))],
            [/"photos\/logo/, () => (fx.copy('logo.png'), fx.tag('logo.png', 'no metadata', 'ok'))],
            [/"photos\/team/, () => (fx.copy('team.jpg'), fx.flag('team.jpg', 1), fx.tag('team.jpg', 'comment', 'bad', 1), later(() => fx.cut('team.jpg', 1), 250))],
          ],
        },
      ],
    },
    {
      ch: 4,
      say: 'redact leaves alone what is outside the format. Audit the copies:',
      tools: [
        {
          run: 6,
          on: [
            [/^public\/beach/, () => fx.stamp('beach.jpg')],
            [/^public\/logo/, () => fx.stamp('logo.png')],
            [/^public\/team/, () => fx.stamp('team.jpg')],
          ],
        },
      ],
    },
    {
      ch: 4,
      say: 'The PNG of banner.png ends at 0xd1 (209); the archive follows it. Cut it there.',
      tools: [{ run: 7, after: () => fx.cut('banner.png', 4) }],
    },
    {
      ch: 4,
      say: 'Last checks: in beach.jpg only the EXIF segment is gone, and no copy hides anything.',
      tools: [{ run: 8 }, { run: 9, on: [[/^public\/banner/, () => fx.stamp('banner.png')]] }],
    },
    {
      ch: 5,
      say:
        'Done: public/ holds four copies that are safe to publish.\n' +
        '• beach.jpg: EXIF removed: camera, date, GPS position\n' +
        '• team.jpg: comment removed\n' +
        '• banner.png: author text removed, and a ZIP of draft pricing cut off its end\n' +
        '• logo.png: nothing to remove\n' +
        'photos/ is unchanged. The pricing notes were inside banner.png: whoever made it may want to know.',
      tools: [],
    },
  ];
  const CHAPTERS = ['what they are', 'hidden bytes', 'what they hold', 'metadata removed', 'checked', 'report'];

  // ---------- playing ----------

  const CANCEL = Symbol('cancel');
  const reduced = matchMedia('(prefers-reduced-motion: reduce)');
  let gen = 0; // bumped to stop the run in progress
  let instant = false;
  let paused = false;
  let done = false;
  let speed = 1;
  let started = false;
  let autoPaused = false;
  let timers = [];
  let tools = 0; // commands run so far
  let clock = 0; // time of the session, in ms

  function later(fn, ms) {
    if (instant) return fn();
    const t = setTimeout(fn, ms / speed);
    timers.push(t);
  }
  async function wait(ms) {
    const my = gen;
    if (instant) {
      if (my !== gen) throw CANCEL;
      clock += ms;
      return;
    }
    let left = ms;
    while (left > 0) {
      const step = Math.min(left, 50);
      await new Promise((r) => setTimeout(r, step / speed));
      if (my !== gen) throw CANCEL;
      if (!paused) {
        left -= step;
        clock += step;
        meter();
      }
    }
  }
  /// A number counted from `a` to `b`.
  function count(el, a, b, unit) {
    const show = (n) => (el.textContent = `${Math.round(n).toLocaleString('en')}${unit}`);
    if (instant) return show(b);
    const t0 = performance.now();
    const tick = (t) => {
      const k = Math.min(1, (t - t0) / (650 / speed));
      show(a + (b - a) * (1 - (1 - k) ** 3));
      if (k < 1) requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  }

  // ---------- drawing ----------

  const esc = (s) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
  /// An output line, colored.
  function paint(line) {
    if (/^\{/.test(line)) {
      return esc(line).replace(/("(?:[^"\\]|\\.)*")(\s*:)?|(-?\d+(?:\.\d+)?)|\b(true|false|null)\b/g, (m, s, colon, n, k) =>
        s ? (colon ? `<span class="ag-key">${s}</span>${colon}` : `<span class="ag-str">${s}</span>`) : n ? `<span class="ag-num">${n}</span>` : `<span class="ag-num">${k}</span>`,
      );
    }
    return esc(line)
      .replace(/^(photos|public|extracted)\/\S+/, '<b>$&</b>')
      .replace(/"Fujifilm"|"X-T30"|"2026:07:14 18:42"|gps_\w+ \(\d\)|draft pricing: do not publish/g, '<b>$&</b>')
      .replace(/(\.value = )(\d+\.\d)\b/g, '$1<b>$2</b>')
      .replace(/hidden data|after the end of png/g, '<span class="ag-bad">$&</span>')
      .replace(/\bclean\b/g, '<span class="ag-ok">$&</span>')
      .replace(/contains zip at 0x[0-9a-f]+/g, '<span class="ag-warn">$&</span>')
      .replace(/\[(?:instance|[^\]<]*@0x[^\]<]*)\]/g, '<span class="ag-dim">$&</span>');
  }
  /// A command, colored.
  function paintCmd(cmd) {
    return esc(cmd)
      .replace(/\bkaitai\b/g, '<b>kaitai</b>')
      .replace(/(^|\s)(--?[a-z]+)/g, '$1<span class="ag-flag">$2</span>')
      .replace(/'[^']*'/g, '<span class="ag-str">$&</span>');
  }
  /// The agent's words: `code` in backquotes, lines starting with • as a list.
  function words(text) {
    return esc(text).replace(/`([^`]+)`/g, '<code>$1</code>');
  }

  const stick = () => log.scrollHeight - log.scrollTop - log.clientHeight < 40;
  function add(el) {
    const s = stick();
    log.append(el);
    if (s) log.scrollTop = log.scrollHeight;
    return el;
  }
  /// An element; made at once (skipping ahead), without its entrance.
  function node(tag, cls, html) {
    const e = document.createElement(tag);
    if (cls) e.className = cls;
    if (instant) e.classList.add('ag-now');
    if (html !== undefined) e.innerHTML = html;
    return e;
  }

  let cards = {};
  function reset() {
    for (const t of timers) clearTimeout(t);
    timers = [];
    log.textContent = '';
    filesEl.textContent = '';
    cards = {};
    for (const [name, f] of Object.entries(FILES)) {
      const el = node('div', 'ag-file');
      el.dataset.file = name;
      const head = node('div', 'ag-fhead');
      const path = node('span', 'ag-fpath', 'photos/');
      const title = node('b', 'ag-fname');
      title.append(path, name);
      const desc = node('span', 'ag-fdesc', 'unread');
      const sizeEl = node('span', 'ag-fsize', `${f.size.toLocaleString('en')} bytes`);
      const stampEl = node('span', 'ag-stamp', 'clean ✓');
      head.append(title, desc, stampEl, sizeEl);
      const strip = node('div', 'ag-strip');
      const blocks = f.blocks.map(([what, start, end, kind, label], i) => {
        const b = node('i', `ag-blk k-unread`);
        b.dataset.kind = kind;
        b.style.flexGrow = end - start;
        b.style.setProperty('--i', i);
        b.title = `${what} · 0x${start.toString(16)}..0x${end.toString(16)} · ${end - start} bytes`;
        const l = node('span', '', '');
        b.append(l);
        strip.append(b);
        return { el: b, label: l, start, end, kind, text: label };
      });
      const tags = node('div', 'ag-tags');
      el.append(head, strip, tags);
      filesEl.append(el);
      cards[name] = { el, desc, sizeEl, path, blocks, tags, size: f.size };
    }
    tools = 0;
    clock = 0;
    progress(0);
    $('ag-typed').textContent = '';
    status('', false);
  }
  async function stream(el, text) {
    const parts = text.split(/(\s+)/);
    if (instant) return void (el.innerHTML = words(text));
    let shown = '';
    const caret = '<i class="ag-caret"></i>';
    for (let i = 0; i < parts.length; i++) {
      shown += parts[i];
      el.innerHTML = words(shown) + caret;
      if (stick()) log.scrollTop = log.scrollHeight;
      if (parts[i].trim()) await wait(26);
    }
    el.innerHTML = words(text);
  }

  async function tool(t) {
    const [cmd, out, code] = RUNS[t.run];
    tools++;
    status(`running ${cmd}`, true);
    const box = add(node('div', 'ag-tool'));
    const line = node('div', 'ag-cmd');
    box.append(line);
    if (instant) line.innerHTML = `<span class="ag-prompt">$</span> ${paintCmd(cmd)}`;
    else {
      const per = Math.min(22, 1100 / cmd.length);
      for (let i = 1; i <= cmd.length; i++) {
        line.innerHTML = `<span class="ag-prompt">$</span> ${esc(cmd.slice(0, i))}<i class="ag-caret"></i>`;
        if (stick()) log.scrollTop = log.scrollHeight;
        await wait(per);
      }
      line.innerHTML = `<span class="ag-prompt">$</span> ${paintCmd(cmd)}`;
      sweep(cmd);
      box.classList.add('running');
      await wait(380);
      box.classList.remove('running');
    }
    const lines = out ? out.replace(/\n$/, '').split('\n') : [];
    const pre = node('pre', 'ag-out');
    if (lines.length) box.append(pre);
    const per = Math.min(70, 1000 / Math.max(lines.length, 1));
    for (const l of lines) {
      const s = stick();
      pre.insertAdjacentHTML('beforeend', `<span class="ag-line${instant ? ' ag-now' : ''}">${paint(l)}\n</span>`);
      if (s) log.scrollTop = log.scrollHeight;
      for (const [re, fn] of t.on || []) if (re.test(l)) fn();
      await wait(per);
    }
    box.append(node('div', `ag-exit${code ? ' fail' : ''}`, `exit ${code}`));
    status('reading the output', true);
    if (stick()) log.scrollTop = log.scrollHeight;
    t.after?.();
  }

  // ---------- the agent's status line ----------

  /// What the agent is doing, under the session; `busy`: with a spinner.
  function status(text, busy) {
    $('ag-doing').textContent = text;
    $('ag-foot').classList.toggle('busy', busy);
    meter();
  }
  function meter() {
    const t = Math.round(clock / 1000);
    $('ag-meter').textContent = `${tools} command${tools === 1 ? '' : 's'} · ${Math.floor(t / 60)}:${String(t % 60).padStart(2, '0')}`;
  }
  /// The instruction, typed in the agent's input, then sent.
  async function ask() {
    if (!instant) {
      await wait(500);
      for (let i = 1; i <= PROMPT.length; i++) {
        $('ag-typed').textContent = PROMPT.slice(0, i);
        await wait(Math.min(16, 2000 / PROMPT.length));
      }
      await wait(450);
    }
    $('ag-typed').textContent = '';
    $('ag-foot').classList.add('sent');
    add(node('div', 'ag-user', `<span class="ag-who">› you</span>${words(PROMPT)}`));
  }
  /// The files a command reads: a light sweeps over their bytes.
  function sweep(cmd) {
    if (instant) return;
    let names = Object.keys(cards).filter((n) => cmd.includes(n));
    if (!names.length && /\b(photos|public)\/(\*|\s|$|;)/.test(cmd)) names = Object.keys(cards);
    names.forEach((n, i) => {
      const el = cards[n].el;
      el.classList.remove('scan');
      void el.offsetWidth;
      el.style.setProperty('--d', `${i * 120}ms`);
      el.classList.add('scan');
    });
  }

  /// At the end of the session: the same, on one's own files.
  function getIt() {
    const box = node(
      'div',
      'ag-end',
      '<p>Your files, your agent: <code>kaitai</code> is one binary, made to be used this way.</p>' +
        '<ul><li><code>--json</code> on the commands that read or change files</li><li>documented exit codes</li>' +
        '<li>every change checked by parsing the new file again</li><li><code>kaitai agent</code>: the whole reference, for the agent to read</li></ul>',
    );
    const a = $('ag-get').cloneNode(true);
    a.removeAttribute('id');
    box.append(a);
    return box;
  }

  /// The bar under the controls: how far the session is.
  function progress(k) {
    $('ag-progress').style.transform = `scaleX(${k})`;
  }

  async function step(s) {
    setChapter(s.ch);
    progress(STEPS.indexOf(s) / STEPS.length);
    status('thinking', true);
    await wait(850);
    const say = add(node('div', s.ch === 5 ? 'ag-say ag-final' : 'ag-say'));
    status('writing', true);
    await stream(say, s.say);
    await wait(320);
    for (const t of s.tools) {
      await tool(t);
      await wait(520);
    }
    await wait(500);
  }

  async function play(from = 0) {
    const my = ++gen;
    paused = false;
    done = false;
    started = true;
    instant = true;
    page.classList.add('ag-instant');
    reset();
    const first = from === 0 ? 0 : STEPS.findIndex((s) => s.ch === from);
    // What comes before `first` is laid out at once, then it is animated.
    const animate = () => {
      if (reduced.matches) return;
      instant = false;
      void page.offsetHeight;
      page.classList.remove('ag-instant');
    };
    try {
      if (first === 0) animate();
      await ask();
      for (let i = 0; i < STEPS.length; i++) {
        if (i === first && i) animate();
        await step(STEPS[i]);
      }
      if (my === gen) {
        done = true;
        instant = false;
        page.classList.remove('ag-instant');
        setChapter(5);
        status('done', false);
        progress(1);
        add(getIt());
      }
    } catch (e) {
      if (e !== CANCEL) throw e;
    }
    controls();
  }

  // ---------- controls ----------

  const chapters = $('ag-chapters');
  CHAPTERS.forEach((name, i) => {
    const li = document.createElement('li');
    const b = node('button', 'ghost', `<span>${i + 1}</span> ${name}`);
    b.addEventListener('click', () => play(i));
    li.append(b);
    chapters.append(li);
  });
  function setChapter(k) {
    [...chapters.querySelectorAll('button')].forEach((b, i) => {
      b.classList.toggle('past', i < k);
      if (i === k) b.setAttribute('aria-current', 'step');
      else b.removeAttribute('aria-current');
    });
    controls();
  }
  function controls() {
    $('ag-play').textContent = done ? 'replay' : paused ? 'play' : 'pause';
    $('ag-state').textContent = done ? 'done' : paused ? 'paused' : 'running';
    $('ag-state').classList.toggle('live', !done && !paused);
  }
  $('ag-play').addEventListener('click', () => {
    if (done) return play(0);
    paused = !paused;
    autoPaused = false;
    controls();
  });
  $('ag-end').addEventListener('click', () => finish());
  $('ag-speed').addEventListener('click', () => {
    speed = speed === 4 ? 1 : speed * 2;
    $('ag-speed').textContent = `${speed}×`;
  });
  function finish() {
    gen++;
    instant = true;
    page.classList.add('ag-instant');
    reset();
    const my = gen;
    // Instant: every promise settles in this task.
    (async () => {
      try {
        await ask();
        for (const s of STEPS) await step(s);
      } catch (e) {
        if (e !== CANCEL) throw e;
      }
      if (my === gen) {
        done = true;
        paused = false;
        started = true;
        instant = false;
        page.classList.remove('ag-instant');
        setChapter(5);
        status('done', false);
        progress(1);
        add(getIt());
        log.scrollTop = 0;
      }
    })();
  }
  document.addEventListener('keydown', (e) => {
    if (page.hidden || e.target.closest('input, textarea, select, button, dialog')) return;
    if (e.key === ' ') {
      e.preventDefault();
      $('ag-play').click();
    }
  });

  // ---------- the view ----------

  function route() {
    const on = location.hash === '#agents';
    page.hidden = !on;
    document.body.classList.toggle('view-agents', on);
    $('ide-link').hidden = !on;
    document.querySelector('.brand > span').textContent = on ? 'agent demo' : 'web ide';
    document.title = on ? 'kaitai-rs · agent demo' : 'kaitai-rs Web IDE';
    if (on) {
      if (!started) reduced.matches ? finish() : play(0);
      else if (autoPaused) {
        paused = false;
        autoPaused = false;
      }
    } else if (started && !paused && !done) {
      paused = autoPaused = true;
    }
    if (on) controls();
    // The IDE's panels were laid out hidden: let them measure again.
    if (!on) window.dispatchEvent(new Event('resize'));
  }
  window.addEventListener('hashchange', route);
  document.addEventListener('visibilitychange', () => {
    if (page.hidden || done || !started) return;
    if (document.hidden && !paused) paused = autoPaused = true;
    else if (!document.hidden && autoPaused) paused = autoPaused = false;
    controls();
  });
  // A file dropped here opens in the IDE.
  document.addEventListener('drop', () => {
    if (!page.hidden) location.hash = '';
  });
  route();

  window.agentsDemo = {
    finish,
    play,
    get state() {
      return { done, paused, started, speed };
    },
  };
})();
