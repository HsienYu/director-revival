"""Export bitmaps (PNG), sounds (WAV) and text fields (TXT) from a
ProjectorRays --dump-chunks directory of a big-endian Director 8 movie.
Usage: python3 export_media.py <chunks_dir> <out_dir>"""
import csv, os, re, struct, sys, wave
from PIL import Image
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import dirlib

TYPE = {1: 'bitmap', 2: 'filmloop', 3: 'field', 4: 'palette', 6: 'sound', 7: 'button',
        8: 'shape', 11: 'script', 15: 'xtra'}

def mac_system_palette():
    pal = []
    for i in range(215):
        pal.append((0xFF - (i // 36) * 0x33, 0xFF - ((i // 6) % 6) * 0x33, 0xFF - (i % 6) * 0x33))
    ramp = [0xEE, 0xDD, 0xBB, 0xAA, 0x88, 0x77, 0x55, 0x44, 0x22, 0x11]
    for v in ramp: pal.append((v, 0, 0))
    for v in ramp: pal.append((0, v, 0))
    for v in ramp: pal.append((0, 0, v))
    for v in ramp: pal.append((v, v, v))
    pal.append((0, 0, 0))
    return pal

def read_clut(data):
    return [(data[i], data[i + 2], data[i + 4]) for i in range(0, len(data) - 5, 6)]

def unpackbits(data, expected):
    out = bytearray(); i = 0
    while i < len(data) and len(out) < expected:
        n = data[i]; i += 1
        if n < 0x80:
            out += data[i:i + n + 1]; i += n + 1
        else:
            out += bytes([data[i]]) * (257 - n); i += 1
    return bytes(out)

def safe(s):
    return re.sub(r'[^\w\-. ]+', '_', s).strip()[:60]

def main(chunks, out):
    m = dirlib.Movie(chunks)
    lib_names = mcsl_names(m)
    sec_to_member = {}
    for li, (_, ids) in enumerate(m.libs):
        for slot, s in enumerate(ids):
            if s: sec_to_member[s] = (li, slot + 1)
    palettes = {}
    for li, (_, ids) in enumerate(m.libs):
        for slot, s in enumerate(ids):
            if s and 'CLUT' in m.children.get(s, {}):
                palettes[(li, slot + 1)] = read_clut(m.read(m.children[s]['CLUT']))
    syspal = mac_system_palette()
    rows, problems = [], []
    for li, (_, ids) in enumerate(m.libs):
        lname = lib_names[li] if li < len(lib_names) else 'cast%d' % li
        for slot, s in enumerate(ids):
            if not s: continue
            num = slot + 1
            typ, info, spec, name = m.cast(s)
            kind = TYPE.get(typ, 'type%d' % typ)
            base = '%04d%s' % (num, ('_' + safe(name)) if name else '')
            row = dict(cast=lname, member=num, type=kind, name=name, file='', width='', height='', bpp='', regX='', regY='', note='')
            kids = m.children.get(s, {})
            try:
                if typ == 1 and 'BITD' in kids:
                    b = dirlib.bitmap_spec(spec)
                    w, h, bpp, pitch = b['w'], b['h'], b['bpp'], b['pitch']
                    raw = m.read(kids['BITD'])
                    need = pitch * h
                    px = raw if len(raw) == need else unpackbits(raw, need)
                    if len(px) < need:
                        problems.append('%s/%d short data %d<%d' % (lname, num, len(px), need)); px += bytes(need - len(px))
                    if bpp == 8:
                        if b['clut'] > 0:
                            lib = li if b['clut_lib'] <= 0 else b['clut_lib'] - 1
                            pal = palettes.get((lib, b['clut'])) or palettes.get((0, b['clut']))
                            if pal is None:
                                problems.append('%s/%d palette %s missing' % (lname, num, (b['clut_lib'], b['clut']))); pal = syspal
                        else:
                            pal = syspal
                        img = Image.frombytes('P', (w, h), b''.join(px[y * pitch:y * pitch + w] for y in range(h)))
                        img.putpalette([c for rgb in pal for c in rgb] + [0] * (768 - 3 * len(pal)))
                        img = img.convert('RGB')
                    elif bpp == 32:
                        # rows are stored as A,R,G,B planes; Director 8 ignores the alpha
                        # plane (alpha arrived in 8.5) and it is unreliable here, so drop it
                        img = Image.new('RGB', (w, h)); p = img.load()
                        for y in range(h):
                            r0 = y * pitch
                            for x in range(w):
                                p[x, y] = (px[r0 + w + x], px[r0 + 2 * w + x], px[r0 + 3 * w + x])
                    elif bpp == 1:
                        img = Image.frombytes('1', (w, h), b''.join(px[y * pitch:y * pitch + (w + 7) // 8] for y in range(h)))
                        img = Image.eval(img.convert('L'), lambda v: 255 - v)
                    else:
                        raise ValueError('unsupported bpp %d' % bpp)
                    rel = os.path.join('bitmaps', safe(lname), base + '.png')
                    os.makedirs(os.path.dirname(os.path.join(out, rel)), exist_ok=True)
                    img.save(os.path.join(out, rel))
                    row.update(file=rel, width=w, height=h, bpp=bpp, regX=b['reg'][0], regY=b['reg'][1])
                elif typ == 6 and 'sndH' in kids and 'sndS' in kids:
                    hd = m.read(kids['sndH'])
                    rate = struct.unpack('>I', hd[0x2c:0x30])[0]
                    bits = struct.unpack('>I', hd[0x44:0x48])[0]
                    samples = m.read(kids['sndS'])
                    if bits != 16:
                        raise ValueError('unsupported sample size %d' % bits)
                    le = b''.join(samples[i + 1:i + 2] + samples[i:i + 1] for i in range(0, len(samples) - 1, 2))
                    rel = os.path.join('sounds', safe(lname), base + '.wav')
                    os.makedirs(os.path.dirname(os.path.join(out, rel)), exist_ok=True)
                    with wave.open(os.path.join(out, rel), 'wb') as wv:
                        wv.setnchannels(1); wv.setsampwidth(2); wv.setframerate(rate); wv.writeframes(le)
                    row.update(file=rel, note='%d Hz 16-bit mono, %.2fs' % (rate, len(le) / 2 / rate))
                elif typ == 3 and 'STXT' in kids:
                    st = m.read(kids['STXT'])
                    hl, tl = struct.unpack('>II', st[:8])
                    text = st[hl:hl + tl].decode('mac_roman').replace('\r', '\n')
                    rel = os.path.join('text', safe(lname), base + '.txt')
                    os.makedirs(os.path.dirname(os.path.join(out, rel)), exist_ok=True)
                    open(os.path.join(out, rel), 'w', encoding='utf-8').write(text)
                    row.update(file=rel, note=text[:40].replace('\n', ' / '))
                elif typ == 4 and (li, num) in palettes:
                    rel = os.path.join('palettes', safe(lname), base + '.act')
                    os.makedirs(os.path.dirname(os.path.join(out, rel)), exist_ok=True)
                    open(os.path.join(out, rel), 'wb').write(bytes(c for rgb in palettes[(li, num)] for c in rgb))
                    row.update(file=rel, note='Adobe Color Table, 256 colours')
                elif typ == 11:
                    row.update(note='see scripts/')
                else:
                    row.update(note='not exported')
            except Exception as e:
                problems.append('%s/%d %s: %r' % (lname, num, kind, e)); row.update(note='ERROR %r' % e)
            rows.append(row)
    with open(os.path.join(out, 'manifest.csv'), 'w', newline='', encoding='utf-8') as fh:
        wr = csv.DictWriter(fh, fieldnames=list(rows[0].keys())); wr.writeheader(); wr.writerows(rows)
    from collections import Counter
    print('members:', len(rows))
    print('exported:', Counter(r['type'] for r in rows if r['file']))
    print('not exported:', Counter(r['type'] for r in rows if not r['file'] and r['type'] != 'script'))
    print('problems (%d):' % len(problems)); [print('  ' + p) for p in problems[:30]]

def mcsl_names(m):
    d = m.read_fourcc('MCsL')[0]
    off, _, cnt = struct.unpack('>IHI', d[:10])
    # ListChunk after dataOffset: u16 n, offsets, u32 len, items; 4 items per cast, first is name (pascal)
    n = struct.unpack('>H', d[off:off + 2])[0]
    offs = struct.unpack('>%dI' % n, d[off + 2:off + 2 + 4 * n]); base = off + 2 + 4 * n + 4
    names = []
    for i in range(1, n, 4):  # items per cast: [unused, name, filePath, preload]
        it = d[base + offs[i]:]
        names.append(it[1:1 + it[0]].decode('mac_roman'))
    if len(set(names)) != len(m.libs) or not all(names):
        raise SystemExit('cast library names not parsed: %r' % names)
    return names

if __name__ == '__main__':
    main(sys.argv[1], sys.argv[2])
