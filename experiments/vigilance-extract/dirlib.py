"""Minimal reader for ProjectorRays --dump-chunks output of a big-endian Director 8 movie."""
import os, re, struct, collections

class Movie:
    def __init__(self, chunk_dir):
        self.dir = chunk_dir
        self.files = {}
        for fn in os.listdir(chunk_dir):
            m = re.match(r'(.{4})-(\d+)\.bin$', fn)
            if m:
                self.files[int(m.group(2))] = (m.group(1), fn)
        # KEY_: parent(castID) -> children
        k = self.read_fourcc('KEY_')[0]
        es, es2, cnt, used = struct.unpack('>HHII', k[:12])
        self.children = collections.defaultdict(dict)
        self.key_entries = []
        for i in range(used):
            sec, parent, cc = struct.unpack('>II4s', k[12+i*12:24+i*12])
            cc = cc.decode('latin1')
            self.children[parent][cc] = sec
            self.key_entries.append((sec, parent, cc))
        # MCsL: cast library names; CAS_ chunks map member slot -> CASt section
        self.libs = []
        for sec, parent, cc in self.key_entries:
            if cc == 'CAS*':
                ids = self.read(sec)
                ids = struct.unpack('>%dI' % (len(ids)//4), ids)
                self.libs.append((parent, ids))

    def read(self, sec):
        return open(os.path.join(self.dir, self.files[sec][1]), 'rb').read()

    def read_fourcc(self, cc):
        return [self.read(s) for s, (c, _) in sorted(self.files.items()) if c == cc]

    def cast(self, sec):
        d = self.read(sec)
        typ, info_len, spec_len = struct.unpack('>III', d[:12])
        info = d[12:12+info_len]
        spec = d[12+info_len:12+info_len+spec_len]
        return typ, info, spec, cast_name(info)

def cast_name(info):
    # ListChunk: dataOffset(u32) ... offsetTableLen(u16) at dataOffset, offsets[], itemsLen(u32), items
    if len(info) < 20: return ''
    off = struct.unpack('>I', info[:4])[0]
    n = struct.unpack('>H', info[off:off+2])[0]
    offs = struct.unpack('>%dI' % n, info[off+2:off+2+4*n])
    base = off + 2 + 4*n + 4
    if n < 3: return ''
    item = info[base+offs[1]:base+(offs[2] if n > 2 else len(info))]
    if not item: return ''
    l = item[0]
    return item[1:1+l].decode('mac_roman', 'replace')

def bitmap_spec(spec):
    pitch = struct.unpack('>H', spec[0:2])[0] & 0x0fff
    top, left, bottom, right = struct.unpack('>hhhh', spec[2:10])
    regY, regX = struct.unpack('>hh', spec[18:22]) if len(spec) >= 22 else (0, 0)
    bpp = spec[23] if len(spec) >= 24 else 1
    clut_lib, clut = struct.unpack('>hh', spec[24:28]) if len(spec) >= 28 else (0, 0)
    return dict(pitch=pitch, w=right-left, h=bottom-top, reg=(regX, regY), bpp=bpp, clut_lib=clut_lib, clut=clut)
