// What the Web IDE must do. Each test starts on a fresh page, loaded and idle.
const bytes = (b) => `Uint8Array.from(atob('${Buffer.from(b).toString('base64')}'), (c) => c.charCodeAt(0))`;
const setSpec = (text) => `ksy.value = ${JSON.stringify(text)}; ksy.dispatchEvent(new Event('input'));`;
const type = (id, value) => `$('${id}').value = ${JSON.stringify(value)}; $('${id}').dispatchEvent(new Event('input'));`;
const keys = (list) => list.map((k) => `hex.dispatchEvent(new KeyboardEvent('keydown', { key: '${k}', bubbles: true }));`).join('');
const setValue = (v) => `const f = document.querySelector('#details form'); f.querySelector('input').value = ${JSON.stringify(v)}; f.requestSubmit();`;
const at = (off) => `findPath(state.tree, ${off}).at(-1)`;
const PARTIAL = 'meta: {id: partial, endian: be}\nseq:\n  - {id: magic, size: 8}\n  - {id: len, type: u4}\n  - {id: kind, type: str, size: 4, encoding: ASCII}\n';

export const tests = [
  {
    name: 'opens on the sample',
    async test({ eq }) {
      await eq(`state.file.name`, 'sample.png');
      await eq(`state.format.id`, 'png');
      await eq(`pathOf(state.selected)`, 'ihdr');
      await eq(`state.found.map((f) => [f.id, f.offset, f.len])`, [['gif', 1171, 43]]);
      await eq(`$('ov-cov').textContent.startsWith('93.7% described')`, true);
      await eq(`$('tabs').hidden`, true);
    },
  },
  {
    name: 'a shared spec or a url replace the sample',
    path: '#ksy=' + Buffer.from((await import('node:zlib')).deflateRawSync('meta: {id: shared}')).toString('base64url'),
    async test({ eq }) {
      await eq(`ksy.value`, 'meta: {id: shared}');
      await eq(`state.file`, null);
    },
  },
  {
    name: 'keeps the last spec typed, until reset',
    async test({ run, eq }, page) {
      const reload = async () => {
        await run(`window.old = true; location.reload()`).catch(() => {});
        await new Promise((r) => setTimeout(r, 300));
        for (let i = 0; i < 100 && !(await page.run(`return !window.old && typeof ready === 'function' && ready()`).catch(() => false)); i++) await new Promise((r) => setTimeout(r, 100));
      };
      // A spec of one's own: back without the sample.
      await run(`$('new').click()`);
      await run(setSpec(PARTIAL));
      await reload();
      await eq(`ksy.value`, PARTIAL);
      await eq(`state.file`, null);
      await eq(`$('spec-mode').textContent`, 'custom');
      // An edited gallery spec: back as an edit of it, parsing the next file.
      await run(`localStorage.clear()`);
      await reload();
      await eq(`state.format?.id`, 'png');
      await run(`ksy.value = ksy.value.replace('- id: magic', '- id: signature'); ksy.dispatchEvent(new Event('input'))`);
      await eq(`state.tree && children(state.tree)[0].name`, 'signature');
      await reload();
      await eq(`state.file`, null);
      await eq(`$('spec-mode').textContent`, 'live');
      await run(`loadFile('sample.png', samplePng())`);
      await eq(`state.tree && children(state.tree)[0].name`, 'signature');
      await run(`$('reset').click()`);
      await eq(`state.tree && children(state.tree)[0].name`, 'magic');
      await reload();
      await eq(`state.file?.name`, 'sample.png');
    },
  },
  {
    name: 'opens the file of the url',
    path: '?url=worker.js',
    async test({ eq }) {
      await eq(`state.file.name`, 'worker.js');
    },
  },
  {
    name: 'tree and hex are linked',
    async test({ run, eq }) {
      await run(`revealByte(0x10)`);
      await eq(`pathOf(state.selected)`, 'ihdr.width');
      await eq(`document.querySelectorAll('.b.sel, .b.cur').length`, 4);
      await run(`hex.querySelector('.b[data-o="20"]').click()`);
      await eq(`pathOf(state.selected)`, 'ihdr.height');
      await eq(`/u32<\\/th><td>268435456<\\/td><td>16</.test($('inspector').innerHTML)`, true);
    },
  },
  {
    name: 'the map: shown on demand, linked to the tree',
    async test({ run, eq }) {
      await eq(`$('map-panel').hidden && !$('map-on').checked`, true);
      await run(`$('map-on').click()`);
      await eq(`!$('map-panel').hidden && $('map-on').checked`, true);
      await eq(`map.nodes[0].node === state.tree && map.v1 === state.file.bytes.length`, true);
      // The bytes after the PNG (a GIF) are undescribed.
      await eq(`map.gaps.filter((g) => g.depth === 0).map((g) => g.b)`, [1214]);
      // A click on a block selects its field.
      const click = (path) => `{
        const e = map.nodes.find((e) => mapPath(e) === '${path}');
        const r = mapCanvas.getBoundingClientRect();
        const at = { clientX: r.left + (((e.a + e.b) / 2 - map.v0) / (map.v1 - map.v0)) * r.width, clientY: r.top + MAP_AXIS + e.depth * MAP_ROW + 10, button: 0, pointerId: 1 };
        mapCanvas.dispatchEvent(new PointerEvent('pointerdown', at));
        mapCanvas.dispatchEvent(new PointerEvent('pointerup', at));
      }`;
      await run(click('ihdr.width'));
      await eq(`pathOf(state.selected)`, 'ihdr.width');
      await eq(`document.querySelectorAll('.b.sel, .b.cur').length`, 4);
      // Arrows walk the tree; Enter zooms on the field, Escape out.
      const key = (k) => `mapCanvas.dispatchEvent(new KeyboardEvent('keydown', { key: '${k}', bubbles: true }))`;
      await run(key('ArrowUp'));
      await eq(`pathOf(state.selected)`, 'ihdr');
      await run(key('ArrowRight'));
      await eq(`pathOf(state.selected)`, 'ihdr_crc');
      await run(key('Enter'));
      await eq(`map.v1 - map.v0`, 16);
      await eq(`$('map-name').textContent.endsWith('16 of ' + (1214).toLocaleString() + ' bytes')`, true);
      await run(key('Escape'));
      await eq(`$('map-name').textContent === 'the whole file · ' + (1214).toLocaleString() + ' bytes'`, true);
      // The wheel scrolls; with Ctrl it zooms.
      const wheel = (ctrl) => `{
        const r = mapCanvas.getBoundingClientRect();
        const ev = new WheelEvent('wheel', { deltaY: -300, ctrlKey: ${ctrl}, clientX: r.left + r.width / 2, clientY: r.top + 60, bubbles: true, cancelable: true });
        mapCanvas.dispatchEvent(ev);
        window.prevented = ev.defaultPrevented;
      }`;
      await run(wheel(false));
      await eq(`[window.prevented, map.v1 - map.v0]`, [false, 1214]);
      await run(wheel(true));
      await eq(`window.prevented && map.v1 - map.v0 < 1214`, true);
      await run(`$('map-all').click()`);
      await eq(`map.v1 - map.v0`, 1214);
      // + and −; the bar on top moves the view.
      await run(`$('map-in').click()`);
      await eq(`Math.round(map.v1 - map.v0)`, 607);
      await run(`{
        const r = mapCanvas.getBoundingClientRect();
        const at = { clientX: r.left + r.width * 0.9, clientY: r.top + 6, button: 0, pointerId: 1 };
        mapCanvas.dispatchEvent(new PointerEvent('pointerdown', at));
        mapCanvas.dispatchEvent(new PointerEvent('pointerup', at));
      }`);
      await eq(`[Math.round(map.v0), map.v1]`, [607, 1214]);
      await eq(`pathOf(state.selected)`, 'ihdr_crc');
      await run(`$('map-out').click()`);
      await eq(`[map.v0, map.v1, $('map-out').disabled]`, [0, 1214, true]);
      // Undescribed bytes: selected as by `next gap`.
      await run(setSpec(PARTIAL));
      await eq(`map.gaps.map((g) => [g.a, g.b])`, [[16, 1214]]);
      await run(`mapPick(map.gaps[0])`);
      await eq(`$('details').textContent.startsWith('undescribed')`, true);
      await run(`$('map-close').click()`);
      await eq(`$('map-panel').hidden && !$('map-on').checked`, true);
    },
  },
  {
    name: 'the map: quick on many fields, small ones grouped',
    async test({ run, eq }) {
      await run(`loadFile('many.bin', new Uint8Array(100000))`);
      await run(setSpec('meta: {id: many}\nseq:\n  - {id: blocks, type: blk, repeat: eos}\ntypes:\n  blk:\n    seq:\n      - {id: r, type: rec, repeat: expr, repeat-expr: 25}\n  rec:\n    seq:\n      - {id: a, type: u1}\n      - {id: b, type: u1}\n'));
      await eq(`state.tree?.f?.[0]?.node.v.length`, 2000);
      await run(`showMap(true); window.t = performance.now(); buildMap(); window.tb = performance.now() - window.t; window.t = performance.now(); paintMap(); window.tp = performance.now() - window.t`);
      await eq(`map.nodes.length`, 154002);
      // Too thin to see one by one: one dotted run per row.
      await eq(`[2, 3, 4, 5].map((d) => mapThin(d).map((r) => r.n))`, [[2000], [2000], [50000], [100000]]);
      await eq(`window.tb < 1500 && window.tp < 60 ? 'quick' : [window.tb, window.tp]`, 'quick');
      // Zoomed in, the fields are blocks again.
      await run(`setMapView(0, 400)`);
      await eq(`[mapThin(5).length, mapThin(2).length]`, [0, 0]);
      await run(`window.t = performance.now(); paintMap(); window.tp = performance.now() - window.t`);
      await eq(`window.tp < 60 ? 'quick' : window.tp`, 'quick');
    },
  },
  {
    name: 'tree and spec are linked',
    async test({ run, eq }) {
      const marked = `[...document.querySelectorAll('#hl .ln-def')].map((e) => e.textContent.trim()).join(' | ')`;
      const clickLine = (text) => `ksy.focus(); const i = ksy.value.indexOf(${JSON.stringify(text)}); ksy.setSelectionRange(i, i); ksy.dispatchEvent(new MouseEvent('click'));`;
      // The sample opens on `ihdr`: its declaration is marked, the spec not scrolled.
      await eq(marked, '- id: ihdr | type: ihdr_chunk');
      await eq(`$('spec-body').scrollTop`, 0);
      await run(`revealByte(0x10)`);
      await eq(`${marked}.startsWith('- id: width')`, true);
      await eq(`ksy.value.split('\\n')[state.def.line]`, '      - id: width');
      // Brought into view, unlike the sample's first selection.
      await eq(`$('spec-body').scrollTop > 0`, true);
      // A click on a declaration selects it: in the struct of the selection,
      // else in the first one of its type.
      await run(clickLine('id: height'));
      await eq(`pathOf(state.selected)`, 'ihdr.height');
      await run(clickLine('      - id: len'));
      await eq(`pathOf(state.selected)`, 'chunks[0].len');
      await run(clickLine('  ihdr_chunk:'));
      await eq(`pathOf(state.selected)`, 'ihdr');
      // Selected in the tree, a list element marks the list.
      await run(`revealNode(state.tree.f.find((f) => f.name === 'chunks').node.v[1])`);
      await eq(`${marked}.startsWith('- id: chunks')`, true);
      // Edited: no mark left on lines that moved.
      await run(setSpec('meta: {id: t}\n'));
      await eq(`document.querySelectorAll('#hl .ln-def').length`, 0);
    },
  },
  {
    name: 'live spec, errors, reset',
    async test({ run, eq }) {
      await run(setSpec(PARTIAL));
      await eq(`state.tree.t`, 'partial');
      await eq(`$('spec-mode').textContent`, 'live');
      await run(setSpec('meta: {id: t}\nseq:\n  - {id: n, type: nope}\n'));
      await eq(`$('spec-status').className`, 'err');
      await eq(`$('tree').classList.contains('stale')`, true);
      await run(`$('reset').click()`);
      await eq(`state.tree.t`, 'png');
      await eq(`$('spec-mode').textContent`, 'gallery');
    },
  },
  {
    name: 'marks in the spec where parsing stopped',
    async test({ run, eq }) {
      const spec = 'meta: {id: t, endian: be}\nseq:\n  - {id: magic, size: 8}\n  - {id: chunk, type: c}\ntypes:\n  c:\n    seq:\n      - {id: len, type: u4}\n      - {id: big, size: len * 1000}\n';
      await run(setSpec(spec));
      await eq(`$('spec-status').textContent.startsWith('Parsing stopped in c.big: ')`, true);
      await eq(`[...document.querySelectorAll('#hl .ln-err')].map((e) => e.textContent)`, ['      - {id: big, size: len * 1000}']);
      await eq(`[...document.querySelectorAll('#gutter .err')].map((e) => e.textContent)`, ['9']);
      await eq(`document.querySelector('#tree .banner').textContent.startsWith('Parsing stopped in c.big at 0xc: ')`, true);
      // Fixed: nothing marked.
      await run(setSpec(spec.replace('len * 1000', 'len')));
      await eq(`$('spec-status').className !== 'err' && document.querySelectorAll('#hl .ln-err, #gutter .err').length`, 0);
    },
  },
  {
    name: 'follows offsets, and back',
    async test({ run, eq }) {
      const links = `[...document.querySelectorAll('#details button.link')].map((b) => b.textContent)`;
      const click = (text) => `[...document.querySelectorAll('#details button.link')].find((b) => b.textContent === ${JSON.stringify(text)}).click()`;
      await run(`revealNode(state.tree.f.find((f) => f.name === 'ihdr_len').node)`);
      await eq(links, ['go to 0xd']);
      await run(click('go to 0xd'));
      await eq(`pathOf(state.selected)`, 'ihdr_type');
      await eq(`${links}.includes('‹ back')`, true);
      await run(click('‹ back'));
      await eq(`pathOf(state.selected)`, 'ihdr_len');
      await eq(links, ['go to 0xd']);
      // In a struct: from its start too (from the file's start, 0x10 is the
      // field itself).
      await run(`revealByte(0x10)`);
      await eq(links, ['go to struct start + 0x10']);
      await run(click('go to struct start + 0x10'));
      await eq(`pathOf(state.selected)`, 'ihdr_crc');
      // Past the end: nothing to follow.
      await run(`revealNode(state.tree.f.find((f) => f.name === 'ihdr_crc').node)`);
      await eq(`${links}.filter((t) => t.startsWith('go to')).length`, 0);
    },
  },
  {
    name: 'bookmarks: named bytes, kept for the file',
    async test({ run, eq }, page) {
      const reload = async () => {
        await run(`window.old = true; location.reload()`).catch(() => {});
        await new Promise((r) => setTimeout(r, 300));
        for (let i = 0; i < 100 && !(await page.run(`return !window.old && typeof ready === 'function' && ready()`).catch(() => false)); i++) await new Promise((r) => setTimeout(r, 100));
      };
      await run(`setRange([0x10, 0x17]); $('nf-name').value = 'dims'; $('nf-mark').click()`);
      await eq(`state.marks`, [{ a: 16, b: 24, name: 'dims' }]);
      await eq(`$('marks-toggle').textContent`, '1 bookmark ▾');
      await eq(`[...hex.querySelectorAll('.b.mk')].map((e) => e.title)`, Array(8).fill('dims'));
      // Kept by the browser, for this file.
      await reload();
      await eq(`state.file?.name === 'sample.png' && state.marks`, [{ a: 16, b: 24, name: 'dims' }]);
      // Selected from the list: renamed with the same button.
      await run(`$('marks-toggle').click(); $('marks').querySelector('.item').click()`);
      await eq(`[state.range, $('nf-name').value]`, [[16, 24], 'dims']);
      await run(`$('nf-name').value = 'size'; $('nf-mark').click()`);
      await eq(`state.marks.map((m) => m.name)`, ['size']);
      // Another file has its own.
      await run(`loadFile('other.bin', new Uint8Array(64))`);
      await eq(`[state.marks.length, $('marks-toggle').hidden]`, [0, true]);
      await run(`loadFile('sample.png', samplePng())`);
      await eq(`state.marks.map((m) => m.name)`, ['size']);
      // Removed: forgotten.
      await run(`$('marks').hidden = false; showMarks(); $('marks').querySelector('button').click()`);
      await eq(`[state.marks.length, localStorage.getItem('kaitai-rs:marks:' + state.fileKey), hex.querySelectorAll('.mk').length]`, [0, null, 0]);
    },
  },
  {
    name: 'inserts and deletes bytes, lengths follow',
    async test({ run, eq }) {
      const text = `state.tree.f.find((f) => f.name === 'chunks').node.v.find((c) => c.f.find((f) => f.name === 'type').node.v === 'tEXt')`;
      const field = (name) => `${text}.f.find((f) => f.name === '${name}').node`;
      const [len, body] = await run(`return [Number(${field('len')}.v), ${field('body')}.s]`);
      const size = await run(`return state.file.bytes.length`);
      // A bookmark after the chunk moves with its bytes.
      await run(`state.marks = [{ a: ${body[1] + 8}, b: ${body[1] + 12}, name: 'after' }]; showMarks()`);
      // Insert mode: two bytes typed fast go in, in order, inside the body.
      await run(`state.cursor = ${body[0] + 1}; $('ins').click(); ${keys(['a', 'b', 'c', 'd'])}`);
      await eq(`$('ins').getAttribute('aria-pressed')`, 'true');
      await eq(`[state.file.bytes.length, [...state.file.bytes.slice(${body[0] + 1}, ${body[0] + 3})]]`, [size + 2, [0xab, 0xcd]]);
      await eq(`state.tree && Number(${field('len')}.v)`, len + 2);
      await eq(`${field('body')}.s`, [body[0], body[1] + 2]);
      await eq(`state.marks.map((m) => [m.a, m.b])`, [[body[1] + 10, body[1] + 14]]);
      await eq(`state.cursor`, body[0] + 3);
      // The CRC is wrong now: offered to fix.
      await eq(`$('fix').hidden`, false);
      // Undo, one byte at a time: the file as it was.
      await run(`undo(); undo()`);
      await eq(`state.file.bytes.length === ${size} && state.file.bytes.every((b, i) => b === samplePng()[i]) && Number(${field('len')}.v)`, len);
      await eq(`[state.marks.map((m) => m.a), state.edited.some((b) => b)]`, [[body[1] + 8], false]);
      // Deleting a selection.
      await run(`$('ins').click(); setRange([${body[0] + 2}, ${body[0] + 4}]); $('nf-delete').click()`);
      await eq(`[state.file.bytes.length, state.tree && Number(${field('len')}.v)]`, [size - 3, len - 3]);
      // The Delete key deletes the byte at the cursor.
      await run(`state.cursor = ${body[0] + 1}; ${keys(['Delete'])}`);
      await eq(`[state.file.bytes.length, state.tree && Number(${field('len')}.v)]`, [size - 4, len - 4]);
      // The browser keeps the bookmarks of the file as opened, not as moved.
      await eq(`[state.marks[0].a, JSON.parse(localStorage.getItem('kaitai-rs:marks:' + state.fileKey))[0].a]`, [body[1] + 4, body[1] + 8]);
      await run(`localStorage.removeItem('kaitai-rs:marks:' + state.fileKey)`);
      // A file keeps one byte.
      await run(`loadFile('one.bin', Uint8Array.of(7))`);
      await run(`state.cursor = 0; ${keys(['Delete'])}`);
      await eq(`[state.file.bytes.length, $('toast').textContent.includes('at least one byte')]`, [1, true]);
    },
  },
  {
    name: 'specs import files of ones own',
    async test({ run, eq }, page) {
      const reload = async () => {
        await run(`window.old = true; location.reload()`).catch(() => {});
        await new Promise((r) => setTimeout(r, 300));
        for (let i = 0; i < 100 && !(await page.run(`return !window.old && typeof ready === 'function' && ready()`).catch(() => false)); i++) await new Promise((r) => setTimeout(r, 100));
      };
      const MAIN = 'meta: {id: main, imports: [common]}\nseq:\n  - {id: head, type: common}\n';
      await run(`$('new').click()`);
      await run(setSpec(MAIN));
      await eq(`$('spec-status').className`, 'err');
      // A file of one's own: shown, imported by its id.
      await run(`$('add-file').click()`);
      await eq(`[...$('files').querySelectorAll('[role=tab]')].map((t) => [t.firstChild.textContent, t.getAttribute('aria-selected')])`, [['main.ksy', 'false'], ['common.ksy', 'true']]);
      await eq(`state.tree?.f[0].node.t`, 'common');
      await eq(`ksy.value.includes('id: common')`, true);
      // Edited: the spec parses again with it.
      await run(setSpec('meta: {id: common, endian: be}\nseq:\n  - {id: magic, size: 4}\n  - {id: rest, size: 4}\n'));
      await eq(`state.tree?.f[0].node.f.map((f) => f.name)`, ['magic', 'rest']);
      // Renamed: no longer found.
      await run(setSpec('meta: {id: other}\n'));
      await eq(`[$('spec-status').className, $('files').textContent.includes('other.ksy')]`, ['err', true]);
      await run(setSpec('meta: {id: common, endian: be}\nseq:\n  - {id: magic, size: 4}\n'));
      await eq(`$('spec-status').className !== 'err' && state.tree?.f[0].node.f.length`, 1);
      // Back to the spec: the editor shows it, the fields from bytes go there.
      await run(`$('files').querySelector('[role=tab]').click()`);
      await eq(`[ksy.value, state.active]`, [MAIN, -1]);
      // Kept by the browser, with the spec.
      await reload();
      await eq(`[state.extra.length, fileId(state.extra[0].text), ksy.value]`, [1, 'common', MAIN]);
      await run(`loadFile('sample.png', samplePng())`);
      await eq(`state.tree?.f[0].node.t`, 'common');
      // Removed: forgotten.
      await run(`window.confirm = () => true; $('files').querySelector('.close').click()`);
      await eq(`[state.extra.length, $('files').hidden, localStorage.getItem('kaitai-rs-files')]`, [0, true, null]);
      await eq(`$('spec-status').className`, 'err');
    },
  },
  {
    name: 'evaluates expressions in the selected struct',
    async test({ run, eq }) {
      const ask = (expr) => `$('expr').value = ${JSON.stringify(expr)}; $('console').requestSubmit()`;
      const last = `$('console-out').lastElementChild?.textContent`;
      // In the struct holding the selected field.
      await run(`revealByte(0x10)`);
      await eq(`$('console-ctx').textContent`, 'in ihdr_chunk · ihdr');
      await run(ask('width * height + _root.ihdr_len'));
      await eq(last, 'width * height + _root.ihdr_len = 269 0x10d');
      // At the root, with the stream.
      await run(`revealNode(state.tree.f.find((f) => f.name === 'ihdr_len').node)`);
      await eq(`$('console-ctx').textContent`, 'in png');
      await run(ask('_io.size'));
      await eq(last, '_io.size = 1214 0x4be');
      // In a list element: its own fields.
      const crc = await run(`return state.tree.f.find((f) => f.name === 'chunks').node.v[1].f.find((f) => f.name === 'len').node.v`);
      await run(`revealNode(state.tree.f.find((f) => f.name === 'chunks').node.v[1].f.find((f) => f.name === 'len').node)`);
      await eq(`$('console-ctx').textContent`, 'in chunk · chunks[1]');
      await run(ask('len'));
      await eq(last, `len = ${crc}${Number(crc) > 9 ? ' 0x' + Number(crc).toString(16) : ''}`);
      // Errors, said.
      await run(ask('len +'));
      await eq(last, 'len + = expression `len +`: unexpected end of expression (column 6)');
      await run(ask('nope'));
      await eq(`$('console-out').lastElementChild.querySelector('.err') !== null`, true);
      // History, with the arrows.
      await run(`$('expr').value = ''; $('expr').dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowUp' }))`);
      await eq(`$('expr').value`, 'nope');
      await run(`$('expr').dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowUp' }))`);
      await eq(`$('expr').value`, 'len +');
    },
  },
  {
    name: 'coverage and gaps',
    async test({ run, eq }) {
      await run(setSpec(PARTIAL));
      await eq(`gaps`, [[16, 1214]]);
      await run(`$('ov-next').click()`);
      await eq(`state.cursor`, 16);
      await eq(`$('details').textContent.startsWith('undescribed')`, true);
      await run(`revealByte(0)`);
      await eq(`document.querySelectorAll('.gapb').length`, 0);
    },
  },
  {
    name: 'edits a value, undoes it',
    async test({ run, eq }) {
      await run(`revealByte(0x10); ${setValue('300')}`);
      await eq(`${at(0x10)}.v`, '300');
      await eq(`pathOf(state.selected)`, 'ihdr.width');
      await eq(`[...state.file.bytes.slice(0x10, 0x14)]`, [0, 0, 1, 44]);
      await eq(`$('save-file').hidden`, false);
      await run(`revealByte(0x10); ${setValue('-1')}`);
      await eq(`$('toast').textContent`, 'u4be holds 0 to 4294967295');
      await run(`$('undo').click()`);
      await eq(`${at(0x10)}.v`, '16');
      await eq(`[$('undo').hidden, $('save-file').hidden]`, [true, true]);
    },
  },
  {
    name: 'edits text within its encoding',
    async test({ run, eq }) {
      await run(setSpec(PARTIAL));
      await eq(`[...document.querySelectorAll('.row .ty')].map((e) => e.textContent)`, ['u4be', 'str ASCII']);
      await run(`revealByte(12); ${setValue('IHé')}`);
      await eq(`$('toast').textContent`, '"é" cannot be encoded');
      await run(`revealByte(12); ${setValue('TOOLONG')}`);
      await eq(`$('toast').textContent`, 'the new text must take 4 bytes, as before (7)');
      await run(`revealByte(12); ${setValue('IHDX')}`);
      await eq(`${at(12)}.v`, 'IHDX');
    },
  },
  {
    name: 'types bytes in the hex view',
    async test({ run, eq }) {
      await run(`state.cursor = 0; ${keys(['f', 'f', 'A', 'b', 'ArrowRight', '1'])}`);
      await eq(`[[...state.file.bytes.slice(0, 4)], state.nibble, state.cursor]`, [[255, 171, 78, 71], 1, 3]);
    },
  },
  {
    name: 'embedded files: list, open, back, edits',
    async test({ run, eq }) {
      await run(`document.querySelector('#found .item button').click()`);
      await eq(`[state.file.name, state.format?.id]`, ['sample.png@0x493.gif', 'gif']);
      await run(`$('back').click()`);
      await eq(`[state.file.name, state.format?.id, $('back').hidden]`, ['sample.png', 'png', true]);
      await eq(`state.found.length`, 1);
      // Breaking the signature: not a GIF any more.
      await run(`applyEdit(1171, Uint8Array.of(0))`);
      await eq(`state.found.length`, 0);
      await run(`undo()`);
      await eq(`state.found.length`, 1);
    },
  },
  {
    name: 'hints for a file no spec describes',
    async test({ run, eq }) {
      const data = [...Buffer.from('MYFMT\x09demo pack\0'), ...Array(9).fill(0)];
      await run(`$('format').value = ''; await loadFile('blob.bin', ${bytes(data)})`);
      await eq(`state.format`, null);
      // Offered where the format is not recognized, and above the hex view.
      await run(`$('hints-open').click()`);
      const items = `[...document.querySelectorAll('#hints .item')].map((e) => e.textContent)`;
      await eq(items, ['0x5u1 9, then "demo pack"', '0x6"demo pack" (9 bytes + NUL)', '0xf10 × 0x00']);
      await eq(`[...document.querySelectorAll('#hints .head')].length`, 3);
      await eq(`$('hints-toggle').textContent`, '3 hints ▾');
      // A hint selects its bytes, ready to be made a field.
      await run(`document.querySelector('#hints .item').click()`);
      await eq(`state.range`, [5, 15]);
      await eq(`$('new-field').hidden`, false);
      await eq(`$('nf-range').textContent`, '0x5–0xf · 10 bytes');
      // Another file: computed again when asked.
      await run(`await loadFile('none.bin', ${bytes([1, 2, 3])})`);
      await eq(`$('hints').hidden`, true);
      await run(`$('hints-toggle').click()`);
      await eq(`$('hints').textContent.startsWith('No lead found')`, true);
    },
  },
  {
    name: 'inflates embedded streams',
    async test({ run, eq }) {
      const { deflateSync, gzipSync } = await import('node:zlib');
      const text = 'embedded text, embedded text. '.repeat(50);
      const data = Buffer.concat([Buffer.alloc(40, 1), deflateSync(text), Buffer.alloc(9, 1), gzipSync(text)]);
      await run(`await loadFile('blob.bin', ${bytes(data)})`);
      await eq(`state.found.map((f) => [f.id, f.inflated])`, [['zlib', 1500], ['gzip', 1500]]);
      for (const i of [0, 1]) {
        await run(`document.querySelectorAll('#found .item button')[${i}].click()`);
        await eq(`new TextDecoder().decode(state.file.bytes)`, text);
        await run(`$('back').click()`);
        await eq(`state.found.length`, 2);
      }
    },
  },
  {
    name: 'search',
    async test({ run, eq }) {
      await run(`${type('search', 'IHDR')} $('search').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }))`);
      await eq(`state.hit`, [12, 16]);
      await run(type('search', '49 44 41 54'));
      await run(`$('search').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }))`);
      await eq(`state.hit !== null && [...state.file.bytes.slice(...state.hit)]`, [0x49, 0x44, 0x41, 0x54]);
      // Forward, backward, around the end: as a plain search finds them.
      const all = await run(`const b = state.file.bytes, p = [0x00, 0x00], r = []; for (let i = 0; i + 1 < b.length; i++) if (b[i] === p[0] && b[i + 1] === p[1]) r.push(i); return r`);
      const key = (shift) => `$('search').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', shiftKey: ${shift} }))`;
      await run(`${type('search', '00 00')} state.hit = null; state.cursor = ${all.at(-1) + 1}; ${key(false)}`);
      await eq(`state.hit?.[0]`, all[0]);
      await run(key(false));
      await eq(`state.hit?.[0]`, all[1]);
      await run(key(true));
      await run(key(true));
      await eq(`state.hit?.[0]`, all.at(-1));
      await run(`${type('search', 'de ad be ef 99')} ${key(false)}`);
      await eq(`[state.hit, $('search').classList.contains('miss')]`, [null, true]);
    },
  },
  {
    name: 'finds fields by name or value',
    async test({ run, eq }) {
      const enter = (shift = false) => `$('tree-search').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', shiftKey: ${shift} }))`;
      await run(`${type('tree-search', 'WIDTH')} ${enter()}`);
      await eq(`pathOf(state.selected)`, 'ihdr.width');
      await eq(`$('tree-hits').textContent`, '1/1');
      await eq(`document.querySelectorAll('#tree .row.match').length`, 1);
      // By value, in hex: the CRC (u4) of a chunk deep in a list, whose row
      // did not exist yet.
      const crc = await run(`return state.tree.f.find((f) => f.name === 'chunks').node.v[1].f.find((f) => f.name === 'crc').node.v`);
      await run(`${type('tree-search', '0x' + BigInt(crc).toString(16))} ${enter()}`);
      await eq(`pathOf(state.selected)`, 'chunks[1].crc');
      await eq(`state.rows.get(state.selected)._line.classList.contains('match')`, true);
      // Folded, the list says it holds matches.
      await eq(`state.rows.get(state.tree.f.find((f) => f.name === 'chunks').node)._line.classList.contains('within')`, true);
      // Several matches, both ways round.
      await run(type('tree-search', 'crc'));
      const n = await run(`return state.treeHits.paths.length`);
      if (n < 2) throw new Error(`${n} CRCs`);
      await run(enter(true));
      await eq(`$('tree-hits').textContent`, `${n}/${n}`);
      await run(enter());
      await eq(`$('tree-hits').textContent`, `1/${n}`);
      // Kept across a parse: the spec edited, the search still marks rows.
      await run(`ksy.value = ksy.value.replace('- id: magic', '- id: signature'); ksy.dispatchEvent(new Event('input'))`);
      await eq(`state.tree && children(state.tree)[0].name === 'signature' && state.treeHits.paths.length`, n);
      // Nothing: said, and cleared by Escape.
      await run(type('tree-search', 'no such field'));
      await eq(`$('tree-search').classList.contains('miss') && $('tree-hits').textContent`, '0');
      await run(`$('tree-search').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))`);
      await eq(`[$('tree-search').value, $('tree-hits').hidden, state.treeHits]`, ['', true, null]);
    },
  },
  {
    name: 'generated Rust',
    async test({ run, eq }) {
      await run(`$('rust-on').click()`);
      await eq(`rust.code.includes('pub struct Png<')`, true);
      await run(setSpec('meta: {id: t}\nseq:\n  - {id: n, type: nope}\n'));
      await eq(`$('rust-error').textContent`, 't: seq[0] `n`: type `nope` not found');
      await eq(`$('rust-copy').disabled`, true);
      await run(setSpec(PARTIAL));
      await eq(`[rust.code.includes('pub len: u32'), $('rust-copy').disabled]`, [true, false]);
      await run(`$('rust-on').click()`);
      await eq(`[$('tabs').hidden, $('spec-body').hidden]`, [true, false]);
    },
  },
  {
    name: 'completes keys, types and values',
    async test({ run, eq }) {
      const labels = `[...$('suggest').children].map((e) => e.firstChild.data)`;
      // Types at the end of the spec, as a user would.
      const write = (before, typed) =>
        run(`ksy.focus(); ksy.value = ${JSON.stringify(before)}; ksy.setSelectionRange(ksy.value.length, ksy.value.length); document.execCommand('insertText', false, ${JSON.stringify(typed)});`);
      const key = (k, o = {}) => run(`ksy.dispatchEvent(new KeyboardEvent('keydown', { key: '${k}', bubbles: true, cancelable: true, ...${JSON.stringify(o)} }))`);
      await write('meta:\n  id: t\nseq:\n  - id: a\n    rep', 'e');
      await eq(`${labels}.join()`, 'repeat,repeat-expr,repeat-until');
      await key('ArrowDown');
      await key('Enter');
      await eq(`[ksy.value.split('\\n').at(-1), $('suggest').hidden]`, ['    repeat-expr', true]);
      await write('meta:\n  id: t\n  endian: le\ntypes:\n  point: {}\nseq:\n  - id: a\n    type:', ' ');
      await eq(`${labels}.slice(0, 2)`, ['point', 'u1']);
      await run(`$('suggest').children[0].dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true }))`);
      await eq(`ksy.value.split('\\n').at(-1)`, '    type: point');
      // Nothing to add: Enter stays a new line.
      await write('meta:\n  id: t\n  endian: l', 'e');
      await new Promise((r) => setTimeout(r, 300));
      await eq(`$('suggest').hidden`, true);
      await key(' ', { ctrlKey: true });
      await write('me', 't');
      await eq(labels, ['meta']);
      await key('Escape');
      await eq(`$('suggest').hidden`, true);
    },
  },
  {
    name: 'documents what is under the mouse',
    async test({ run, eq }) {
      await run(setSpec('meta:\n  id: t\n  endian: le\n'));
      await run(`const r = ksy.getBoundingClientRect(); ksy.dispatchEvent(new MouseEvent('mousemove', { clientX: r.left + 14 + 4.5 * charWidth(), clientY: r.top + 10 + 2.5 * 19, bubbles: true }))`);
      await eq(`$('hover').hidden ? '' : $('hover').textContent`, 'endian: Default byte order: le, be, or {switch-on, cases} computed from the data');
      await run(`ksy.dispatchEvent(new MouseEvent('mouseleave'))`);
      await eq(`$('hover').hidden`, true);
    },
  },
  {
    name: 'fixes checksums after an edit',
    async test({ run, eq }) {
      await run(`revealByte(0x10); ${setValue('300')}`);
      await eq(`$('fix').hidden ? '' : $('fix').textContent`, 'Fix CRC of IHDR');
      await run(`$('fix').click()`);
      await eq(`$('fix').hidden`, true);
      // Checked independently, bit by bit.
      const crc = await run(`let c = -1; for (const b of state.file.bytes.slice(12, 29)) { c ^= b; for (let k = 0; k < 8; k++) c = c & 1 ? (c >>> 1) ^ 0xedb88320 : c >>> 1; } return ~c >>> 0`);
      await eq(`${at(0x1d)}.v`, String(crc));
      await run(`undo()`);
      await run(`undo()`);
      await eq(`[$('fix').hidden, $('undo').hidden, ${at(0x10)}.v]`, [true, true, '16']);
    },
  },
  {
    name: 'makes fields from selected bytes',
    async test({ run, eq }) {
      const drag = (a, b) =>
        run(`const at = (o) => { const r = hex.querySelector('.b[data-o="' + o + '"]').getBoundingClientRect(); return { clientX: r.left + r.width / 2, clientY: r.top + r.height / 2, bubbles: true, cancelable: true, pointerType: 'mouse' }; };
        hex.querySelector('.b[data-o="${a}"]').dispatchEvent(new PointerEvent('pointerdown', at(${a})));
        document.dispatchEvent(new PointerEvent('pointermove', at(${b}))); document.dispatchEvent(new PointerEvent('pointerup', at(${b}))); hex.querySelector('.b[data-o="${b}"]').click();`);
      const add = (name) => run(`$('nf-name').value = '${name}'; $('new-field').requestSubmit();`);
      await run(setSpec('meta:\n  id: mine\n  endian: be\nseq:\n  - id: magic\n    size: 8\n\n# the end\n'));
      await eq(`state.tree.t`, 'mine');
      // Right after what is read: in `seq`, with a guessed type.
      await drag(8, 11);
      await eq(`state.range`, [8, 12]);
      await eq(`$('nf-type').selectedOptions[0].textContent`, 'u4be = 13');
      await add('len');
      await eq(`state.tree.f.map((f) => [f.name, f.node.s])`, [['magic', [0, 8]], ['len', [8, 12]]]);
      await eq(`ksy.value`, 'meta:\n  id: mine\n  endian: be\nseq:\n  - id: magic\n    size: 8\n  - id: len\n    type: u4be\n\n# the end\n');
      await eq(`[$('new-field').hidden, pathOf(state.selected)]`, [true, 'len']);
      // Text, backwards.
      await drag(15, 12);
      await eq(`$('nf-type').selectedOptions[0].textContent`, 'text = "IHDR"');
      await add('kind');
      await eq(`state.tree.f[2]?.node.v`, 'IHDR');
      // Further: the bytes between get a field too.
      await drag(20, 23);
      await add('height');
      await eq(`state.tree.f.map((f) => f.name)`, ['magic', 'len', 'kind', 'unknown_10', 'height']);
      // Before the end of what is read: an instance.
      await drag(1, 3);
      await add('png');
      await eq(`state.tree.f.map((f) => [f.name, f.kind]).at(-1)`, ['png', 'instance']);
      await eq(`state.tree.f.at(-1).node.v`, 'PNG');
      // Refused, without touching the spec.
      const spec = await run(`return ksy.value`);
      for (const [name, why] of [
        ['Bad name', 'a name has'],
        ['len', ''],
      ]) {
        await drag(1, 3);
        await add(name);
        await eq(`$('toast').classList.contains('show')`, true);
        await eq(`$('toast').textContent.startsWith('${why}')`, true);
        await new Promise((r) => setTimeout(r, 300));
        await eq(`ksy.value`, spec);
      }
      await run(`hex.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))`);
      await eq(`[state.range, $('new-field').hidden]`, [null, true]);
      await run(`state.cursor = 4; ${['ArrowRight', 'ArrowRight'].map((k) => `hex.dispatchEvent(new KeyboardEvent('keydown', { key: '${k}', shiftKey: true }));`).join('')}`);
      await eq(`state.range`, [4, 7]);
    },
  },
  {
    name: 'fields cannot be added to flow sections',
    async test({ run, eq }) {
      const spec = 'meta: {id: t}\nseq: [{id: a, size: 4}]\ninstances: {b: {value: 1}}\n';
      await run(setSpec(spec));
      await eq(`state.tree.t`, 't');
      await run(`setRange([4, 5]); $('new-field').requestSubmit()`);
      await eq(`$('toast').textContent.startsWith('this spec cannot be extended here')`, true);
      await eq(`ksy.value`, spec);
    },
  },
  {
    name: 'compares two files',
    async test({ run, eq }) {
      const rows = `[...document.querySelectorAll('#diff .item')].map((e) => e.textContent)`;
      const top = `document.querySelector('#diff .top span')?.textContent`;
      const compare = (edits) => run(`const b = state.file.bytes.slice(); ${edits} await compareWith('other.png', b)`);
      await compare('');
      await eq(top, 'other.png: the same bytes');
      await compare('b[0x13] = 99; b[0x19] = 2;');
      await eq(rows, ['ihdr.width: 16 0x10 → 99 0x63', 'ihdr.color_type: truecolor_alpha = 6 → truecolor = 2']);
      await run(`document.querySelectorAll('#diff .item')[1].click()`);
      await eq(`pathOf(state.selected)`, 'ihdr.color_type');
      // Past the bytes kept in the tree (256).
      await compare('b[0x41 + 600] ^= 1;');
      await eq(`${rows}.length === 1 && /^chunks\\[1\\]\\.body: .* \\(1 differ\\)$/.test(${rows}[0])`, true);
      await compare('b[b.length - 1] ^= 1;');
      await eq(top, 'other.png: the same fields, but other bytes differ');
      // A missing element.
      await run(`const b = state.file.bytes; const t = state.tree.f.at(-1).node.v[0].s; await compareWith('short.png', Uint8Array.from([...b.slice(0, t[0]), ...b.slice(t[1])]))`);
      await eq(`${rows}[0]`, 'chunks: 3 elements → 2 elements');
      await compare('b[0] = 0;');
      await eq(`$('toast').textContent.startsWith('other.png cannot be parsed: ')`, true);
      // The file is still the one opened.
      await run(`$('instances').click()`);
      await eq(`[state.tree.t, $('diff').hidden]`, ['png', true]);
      await run(`revealByte(0x10); ${setValue('300')}`);
      await eq(`${at(0x10)}.v`, '300');
      // With an edited spec too.
      await run(setSpec(PARTIAL));
      await eq(`state.tree.t`, 'partial');
      await compare('b[12] = 0x58;');
      await eq(rows, ['kind: "IHDR" → "XHDR"']);
    },
  },
  {
    name: 'sharing round trip',
    async test({ run }) {
      const text = await run(`return unpackSpec(await packSpec('meta: {id: été}'))`);
      if (text !== 'meta: {id: été}') throw new Error(text);
    },
  },
  {
    name: 'theme: its font, faded inks, light unless asked',
    async test({ run, eq }) {
      await eq(`[...document.fonts].map((f) => f.status)`, ['loaded', 'loaded']);
      for (const theme of ['light', 'dark']) {
        // Everything on the page, with a selection, an edit and an error.
        await run(`revealByte(0x10); ${setValue(theme === 'light' ? '300' : '301')}`);
        await eq(`${at(0x10)}.v`, theme === 'light' ? '300' : '301');
        // Nothing flashy: how far from gray a text or a background may be.
        const flashy = await run(`return [...document.querySelectorAll('body *')].flatMap((e) => { const c = getComputedStyle(e); return [[c.color, 120], [c.backgroundColor, 52], [c.borderTopColor, 120]].filter(([v, max]) => { const [r, g, b, a] = v.match(/[\\d.]+/g).map(Number); return a !== 0 && Math.max(r, g, b) - Math.min(r, g, b) > max; }).map(([v]) => (e.id || e.className || e.tagName) + ' ' + v); })`);
        if (flashy.length) throw new Error(flashy.slice(0, 5).join('\n'));
        // What is selected or can be clicked is ink.
        await eq(`['.row.selected', '#open', '#star', '#compare'].map((q) => { const c = getComputedStyle(document.querySelector(q)); return new Set(c.color.match(/\\d+/g).slice(0, 3)).size; })`, [1, 1, 1, 1]);
        await eq(`document.documentElement.dataset.theme ?? 'light'`, theme);
        await run(`$('theme').click()`);
      }
      // The editor's text is under the textarea: same widths, bold included.
      await eq(`['a:', '==', '//'].map((t) => { const w = (h) => { const s = el('span'); s.innerHTML = h; s.style.cssText = 'position:absolute;white-space:pre;font:' + getComputedStyle(ksy).font; document.body.append(s); const r = s.getBoundingClientRect().width; s.remove(); return r; }; return Math.abs(w(t) - w('<b>' + t + '</b>')) < 0.01 && Math.abs(w(t) - 2 * charWidth()) < 0.05; })`, [true, true, true]);
    },
  },
  {
    name: 'light by default, inverted when asked',
    async test({ run, eq }, page) {
      const dark = `getComputedStyle(document.documentElement).backgroundColor !== 'rgb(255, 255, 255)'`;
      const reload = async () => {
        await run(`window.old = true; location.reload()`).catch(() => {});
        await new Promise((r) => setTimeout(r, 300));
        for (let i = 0; i < 100 && !(await page.run(`return !window.old && typeof ready === 'function' && ready()`).catch(() => false)); i++) await new Promise((r) => setTimeout(r, 100));
      };
      // Chosen before this theme existed.
      await run(`localStorage.clear(); localStorage.setItem('theme', 'dark')`);
      await reload();
      await eq(dark, false);
      await eq(`getComputedStyle(document.documentElement).colorScheme`, 'light only');
      await run(`$('theme').click()`);
      await eq(dark, true);
      await reload();
      await eq(dark, true);
      await run(`$('theme').click()`);
      await reload();
      await eq(dark, false);
      await run(`localStorage.clear()`);
    },
  },
  {
    name: 'light on a dark system',
    dark: true,
    async test({ eq }) {
      await eq(`matchMedia('(prefers-color-scheme: dark)').matches`, true);
      await eq(`getComputedStyle(document.documentElement).backgroundColor`, 'rgb(255, 255, 255)');
      await eq(`getComputedStyle($('tree')).color`, 'rgb(0, 0, 0)');
    },
  },
  ...[[1500, 950], [320, 640]].map((size) => ({
    name: `says what it is, at ${size[0]}px`,
    size,
    async test({ run, eq }) {
      await eq(`$('about').open`, false);
      await run(`$('about-open').focus(); $('about-open').click()`);
      await eq(`$('about').open && $('about').matches(':modal')`, true);
      const n = (await run(`return document.querySelector('#about p').textContent`)).replace('.ksy', 'ksy').split(/\.(?:\s|$)/).filter(Boolean).length;
      if (n < 1 || n > 3) throw new Error(`${n} sentences`);
      // All of it on the screen, with the focus inside.
      await eq(`(() => { const r = $('about').getBoundingClientRect(); return r.left >= 0 && r.top >= 0 && r.right <= innerWidth && r.bottom <= innerHeight && $('about').scrollHeight <= $('about').clientHeight; })()`, true);
      await eq(`$('about').contains(document.activeElement)`, true);
      // A click inside keeps it, outside or the button closes it.
      await run(`const r = $('about').getBoundingClientRect(); $('about').dispatchEvent(new MouseEvent('click', { clientX: r.left + 5, clientY: r.top + 5, bubbles: true }))`);
      await eq(`$('about').open`, true);
      await run(`$('about').dispatchEvent(new MouseEvent('click', { clientX: 1, clientY: 1, bubbles: true }))`);
      await eq(`$('about').open`, false);
      await run(`$('about-open').click(); document.querySelector('#about button').click()`);
      await eq(`$('about').open`, false);
      // The focus comes back, next to the title.
      await eq(`document.activeElement.id`, 'about-open');
      await eq(`(() => { const r = $('about-open').getBoundingClientRect(); const b = document.querySelector('.brand').getBoundingClientRect(); return r.width >= 18 && b.left < r.left && r.right <= b.right && b.height < 45; })()`, true);
    },
  })),
  {
    name: 'links at the bottom',
    async test({ eq }) {
      await eq(`['blog', 'star'].map((id) => [$(id).href, $(id).target, $(id).rel])`, [
        ['https://rog3rsm1th.github.io/', '_blank', 'noopener noreferrer'],
        ['https://github.com/Rog3rSm1th/kaitai-rs', '_blank', 'noopener noreferrer'],
      ]);
      // Next to each other, in the corner.
      await eq(`(() => { const [b, s] = ['blog', 'star'].map((id) => $(id).getBoundingClientRect()); return b.right < s.left && s.left - b.right < 40 && innerWidth - s.right < 40 && Math.abs((b.top + b.bottom) / 2 - (s.top + s.bottom) / 2) < 4; })()`, true);
    },
  },
  {
    name: 'panels: a tenth see-through, blurred',
    async test({ run, eq }) {
      for (const theme of ['light', 'dark']) {
        const paper = theme === 'light' ? 255 : 0;
        // The IDE's four, the agent demo's files (its session is a terminal, dark).
        await eq(`[...document.querySelectorAll('.panel:not(.ag-term)')].map((e) => { const c = getComputedStyle(e); return [c.backgroundColor, (c.backdropFilter ?? c.webkitBackdropFilter)]; })`, Array(5).fill([`rgba(${paper}, ${paper}, ${paper}, 0.9)`, 'blur(7px)']));
        // Nothing opaque fills them.
        await eq(`['#spec-body', '#tree', '#hex', '#overview', '#inspector', '#gutter', '#spec-status', '#map-help', '.panel > h2'].filter((q) => { const m = getComputedStyle(document.querySelector(q)).backgroundColor.match(/[\\d.]+/g).map(Number); return (m[3] ?? 1) > 0.1; })`, []);
        await run(`$('theme').click()`);
      }
    },
  },
  {
    name: 'units keep their case',
    async test({ eq }) {
      await eq(`$('ov-cov').innerText`, '93.7% described · 1 undescribed range (76 B)');
      await eq(`$('found-toggle').innerText.trim()`, '1 embedded file ▾');
    },
  },
  {
    name: 'both themes are readable',
    async test({ run }) {
      for (const theme of ['light', 'dark']) {
        const bad = await run(`document.documentElement.dataset.theme = '${theme}'; return (${contrast})()`);
        if (bad.length) throw new Error(`${theme}: ${bad.join(', ')}`);
      }
    },
  },
  ...[
    [390, 844],
    [320, 640],
    [820, 1180],
  ].map(([w, h]) => ({
    name: `fits a ${w}x${h} screen`,
    size: [w, h],
    async test({ run, eq }) {
      await eq(`state.found.length`, 1);
      const r = await run(`return (${layout})()`);
      if (r.length) throw new Error(r.join('\n'));
    },
  })),
  {
    name: 'agent demo: a session played, then back to the IDE',
    path: '#agents',
    async test({ run, eq }) {
      await eq(`[$('agents').hidden, getComputedStyle(document.querySelector('main')).display, document.title]`, [false, 'none', 'kaitai-rs · agent demo']);
      // Out of the IDE's buttons: a link at the bottom there, one back on top here.
      await eq(`[$('ide-link').hidden, $('ide-link').getAttribute('href'), $('view-link').offsetParent]`, [false, '#', null]);
      // It plays by itself: the instruction, then the agent's first command, typed.
      await eq(`agentsDemo.state.started && !agentsDemo.state.done`, true);
      // The instruction typed, then sent; the agent's status under the session.
      await eq(`(async () => { for (let i = 0; i < 80 && !document.querySelector('#ag-log .ag-user'); i++) await new Promise((r) => setTimeout(r, 100)); })(), document.querySelector('#ag-log .ag-user')?.textContent.includes('public/')`, true);
      await eq(`$('ag-typed').textContent === '' && $('ag-foot').classList.contains('sent')`, true);
      await eq(`(async () => { for (let i = 0; i < 80 && !document.querySelector('.ag-cmd'); i++) await new Promise((r) => setTimeout(r, 100)); window.typed = document.querySelector('.ag-cmd')?.textContent; })(), window.typed?.startsWith('$ k')`, true);
      // Space pauses it.
      await run(`document.body.dispatchEvent(new KeyboardEvent('keydown', { key: ' ', bubbles: true }))`);
      await eq(`[agentsDemo.state.paused, $('ag-play').textContent, $('ag-state').textContent]`, [true, 'play', 'paused']);
      // At the end: every command, the copies cut down, all clean.
      await run(`agentsDemo.finish()`);
      await eq(`agentsDemo.state.done && $('ag-play').textContent`, 'replay');
      await eq(`[$('ag-doing').textContent, $('ag-meter').textContent.startsWith('10 commands · ')]`, ['done', true]);
      await eq(`getComputedStyle($('ag-session-panel')).backgroundColor`, 'rgba(0, 0, 0, 0.9)');
      await eq(`document.querySelectorAll('.ag-tool').length`, 10);
      await eq(`[...document.querySelectorAll('.ag-file')].map((f) => [f.dataset.file, f.classList.contains('clean'), f.querySelector('.ag-fpath').textContent, f.querySelector('.ag-fsize').textContent])`, [
        ['banner.png', true, 'public/', '209 bytes'],
        ['beach.jpg', true, 'public/', '1,806 bytes'],
        ['logo.png', true, 'public/', '160 bytes'],
        ['team.jpg', true, 'public/', '1,562 bytes'],
      ]);
      await eq(`document.querySelectorAll('.ag-blk.gone').length`, 4);
      // The progress, full.
      await eq(`$('ag-progress').style.transform`, 'scaleX(1)');
      await eq(`document.querySelector('.ag-final').textContent.startsWith('Done')`, true);
      // Then the way to get it, as on top.
      await eq(`[...document.querySelectorAll('.ag-get')].map((a) => [a.href, a.target, a.closest('.ag-end') ? 'end' : 'top'])`, [
        ['https://github.com/Rog3rSm1th/kaitai-rs/releases/latest', '_blank', 'top'],
        ['https://github.com/Rog3rSm1th/kaitai-rs/releases/latest', '_blank', 'end'],
      ]);
      await eq(`document.querySelector('#ag-chapters [aria-current]').textContent`, '6 report');
      // A step from the list: what comes before it at once, then played.
      await run(`document.querySelectorAll('#ag-chapters button')[3].click()`);
      await eq(`[agentsDemo.state.done, document.querySelectorAll('.ag-tool').length >= 5, document.querySelector('#ag-chapters [aria-current]').textContent]`, [false, true, '4 metadata removed']);
      // Back: the IDE as it was, the demo paused.
      await run(`$('ide-link').click()`);
      await eq(`[$('agents').hidden, getComputedStyle(document.querySelector('main')).display, document.title, $('ide-link').hidden]`, [true, 'grid', 'kaitai-rs Web IDE', true]);
      await eq(`[$('view-link').getAttribute('href'), $('view-link').closest('footer') !== null, $('view-link').offsetParent !== null]`, ['#agents', true, true]);
      await eq(`[state.file.name, agentsDemo.state.paused]`, ['sample.png', true]);
      await eq(`$('hex').querySelectorAll('.hrow').length > 5`, true);
    },
  },
  ...[
    [1500, 950],
    [390, 844],
  ].map(([w, h]) => ({
    name: `agent demo fits a ${w}x${h} screen`,
    path: '#agents',
    size: [w, h],
    async test({ run, eq }) {
      await run(`agentsDemo.finish()`);
      await eq(`(() => {
        const out = [];
        const w = document.documentElement.clientWidth;
        if (document.documentElement.scrollWidth > w) out.push('the page scrolls sideways');
        for (const e of document.querySelectorAll('header *, #agents *')) {
          const r = e.getBoundingClientRect();
          if (r.width && !e.closest('.ag-strip') && (r.right > w + 1 || r.left < -1)) out.push((e.id || e.className || e.tagName) + ' is outside the screen');
        }
        if ($('ag-log').getBoundingClientRect().height < 300) out.push('the session is too low');
        return out;
      })()`, []);
    },
  })),
  {
    name: 'parsers recover after a crash',
    async test({ run, eq }) {
      // `other` without its message: the worker throws, as on a trap, and
      // instantiates the module again.
      await eq(`call({ type: 'other', data: new Uint8Array(1), name: 'x' }).then((r) => (window.r = r)), window.r?.crash !== undefined`, true);
      await run(`loadFile('sample.png', samplePng())`);
      await eq(`state.tree?.t`, 'png');
    },
  },
  {
    // Last: the service worker stays for the tests after it.
    name: 'works offline, once seen online',
    async test({ run, eq }, page) {
      const reload = async () => {
        await run(`window.old = true; location.reload()`).catch(() => {});
        await new Promise((r) => setTimeout(r, 300));
        for (let i = 0; i < 100 && !(await page.run(`return !window.old && typeof ready === 'function' && ready()`).catch(() => false)); i++) await new Promise((r) => setTimeout(r, 100));
      };
      await eq(`document.querySelector('link[rel=manifest]').href.endsWith('manifest.webmanifest')`, true);
      await run(`return navigator.serviceWorker.ready.then(() => 0)`);
      // Kept: the page, its scripts, the module.
      const kept = `caches.open('kaitai-rs-ide').then((c) => c.keys()).then((k) => ['/', '/app.js', '/worker.js', '/kaitai_wasm.wasm.gz'].every((f) => k.some((r) => r.url.endsWith(f))))`;
      await eq(`(async () => { window.keptAll = await ${kept}; })(), window.keptAll`, true);
      await reload();
      await eq(`navigator.serviceWorker.controller !== null`, true);
      try {
        await run(`return fetch('/__offline?on').then(() => 0)`);
        await reload();
        await eq(`[window.old ?? 'reloaded', typeof ready === 'function' && ready(), document.title]`, ['reloaded', true, 'kaitai-rs Web IDE']);
        await run(`loadFile('sample.png', samplePng())`);
        await eq(`state.tree?.t`, 'png');
      } finally {
        await page.run(`return fetch('/__offline?off').then(() => 0)`).catch(() => {});
      }
    },
  },
];

/// Pairs of theme colors under WCAG AA (4.5:1) for text.
function contrast() {
  const css = getComputedStyle(document.documentElement);
  const lum = (v) => {
    const c = css.getPropertyValue(v).trim().match(/\w\w/g).map((h) => parseInt(h, 16) / 255);
    const [r, g, b] = c.map((x) => (x <= 0.03928 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4));
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
  };
  const ratio = (a, b) => (Math.max(lum(a), lum(b)) + 0.05) / (Math.min(lum(a), lum(b)) + 0.05);
  const pairs = ['text', 'muted', 'faint', 'name', 'type', 'value', 'string', 'number', 'comment', 'error', 'warn', 'ok', 'accent'].flatMap((c) => [[c, 'panel'], [c, 'worst']]);
  pairs.push(['text', 'bg'], ['accent-text', 'accent-soft'], ['on-accent', 'accent'], ['error', 'error-soft']);
  for (let k = 1; k <= 6; k++) pairs.push(['text', `band-${k}`]);
  return pairs.filter(([a, b]) => ratio(`--${a}`, `--${b}`) < 4.5).map(([a, b]) => `${a} on ${b}: ${ratio(`--${a}`, `--${b}`).toFixed(1)}`);
}

/// What does not fit the screen, or cannot be used there.
function layout() {
  const out = [];
  const w = document.documentElement.clientWidth;
  if (document.documentElement.scrollWidth > w) out.push(`the page scrolls sideways: ${document.documentElement.scrollWidth} > ${w}`);
  for (const e of document.querySelectorAll('header *, .panel > h2, .panel > h2 > *, #overview, .ov-info > *, footer, #star, #blog')) {
    const r = e.getBoundingClientRect();
    if (r.width && !e.closest('#status') && (r.right > w + 1 || r.left < -1)) out.push(`${e.id || e.className || e.tagName} is outside the screen: ${Math.round(r.left)}..${Math.round(r.right)} of ${w}`);
  }
  for (const id of ['spec-body', 'tree', 'hex']) {
    const r = document.getElementById(id).getBoundingClientRect();
    if (r.height < 120) out.push(`#${id} is ${Math.round(r.height)} px high`);
  }
  return out;
}
