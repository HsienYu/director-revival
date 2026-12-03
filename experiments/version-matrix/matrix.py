"""Spike: measure what the pipeline handles across Director versions and platforms.

Container logic is ported from unpacker.py (MIT, (c) 2023 59de44955ebd,
https://github.com/59de44955ebd/unpacker.py) with our own offset handling:
an uncompressed embedded movie keeps absolute file offsets, so the whole
container is kept and only its first 32 bytes are replaced by a RIFX header
whose imap points at the embedded movie's mmap.

Usage: python3 -I matrix.py <out_dir> <input>...
Env:   PROJECTORRAYS=/path/to/projectorrays
Prototype code: not for production use (see experiments/README.md).
"""
import collections, json, os, re, struct, subprocess, sys

PR = os.environ.get('PROJECTORRAYS', 'projectorrays')
MOVIE_BE = re.compile(rb'RIFX(.{4})(MV93|MC95)', re.S)
MOVIE_LE = re.compile(rb'XFIR(.{4})(39VM|59CM)', re.S)
SHOCK_BE = re.compile(rb'RIFX(.{4})(FGDM|FGDC)', re.S)
SHOCK_LE = re.compile(rb'XFIR(.{4})(MDGF|CDGF)', re.S)


def container_bytes(path):
    """Return (kind, bytes) for the part of the input that holds the movies."""
    if os.path.isdir(path) and path.endswith('.app'):
        macos = os.path.join(path, 'Contents', 'MacOS')
        names = sorted(os.listdir(macos))
        return 'macos-app', open(os.path.join(macos, names[0]), 'rb').read()
    data = open(path, 'rb').read()
    head = data[:4]
    if data[:2] == b'MZ':
        return 'win-exe', data
    if head[:2] == b'PJ' or head[2:] == b'JP' or head == b'Joy!':
        return 'mac-classic', data
    if head in (b'\xca\xfe\xba\xbe', b'\xce\xfa\xed\xfe', b'\xcf\xfa\xed\xfe'):
        return 'mac-macho', data
    if head in (b'RIFX', b'XFIR'):
        return 'movie-or-classic', data
    if len(data) > 128 and data[0] == 0 and 0 < data[1] < 64 and data[65:69].isalnum():
        return 'macbinary?', data
    return 'unknown', data


def find_movies(data):
    """Yield (offset, endian, kind) for embedded movies/casts, skipping the projector's own APPL RIFX."""
    out = []
    for rx, endian, kind in ((MOVIE_BE, '>', 'movie'), (MOVIE_LE, '<', 'movie'),
                             (SHOCK_BE, '>', 'shockwave'), (SHOCK_LE, '<', 'shockwave')):
        for m in rx.finditer(data):
            out.append((m.start(), endian, kind, m.group(2).decode('latin1')))
    return sorted(out)


def extract(data, off, endian, kind, dst):
    if kind == 'shockwave':
        size = struct.unpack(endian + 'I', data[off + 4:off + 8])[0]
        open(dst, 'wb').write(data[off:off + size + 8])
        return 'slice'
    imap = off + 12
    if data[imap:imap + 4] not in (b'imap', b'pami'):
        raise ValueError('no imap after movie header at %d' % off)
    mmap_off = struct.unpack(endian + 'I', data[imap + 12:imap + 16])[0]
    if data[mmap_off:mmap_off + 4] in (b'mmap', b'pamm'):
        base = 0          # absolute offsets (Vigilance case)
    elif data[off + mmap_off:off + mmap_off + 4] in (b'mmap', b'pamm'):
        base = off        # offsets relative to the embedded movie
    else:
        raise ValueError('mmap not found for imap value %d (movie at %d)' % (mmap_off, off))
    if base:
        size = struct.unpack(endian + 'I', data[off + 4:off + 8])[0]
        open(dst, 'wb').write(data[off:off + size + 8])
        return 'slice-relative'
    riff, mv, im = (b'RIFX', b'MV93', b'imap') if endian == '>' else (b'XFIR', b'39VM', b'pami')
    hdr = riff + struct.pack(endian + 'I', len(data) - 8) + mv + im + struct.pack(endian + 'IIII', 24, 1, mmap_off, 1923)
    buf = bytearray(data)
    buf[0:32] = hdr
    open(dst, 'wb').write(buf)
    return 'rewrap-absolute'


def run_pr(src, out_dir, *flags, timeout=120):
    os.makedirs(out_dir, exist_ok=True)
    try:
        p = subprocess.run([PR, 'decompile', src, '-o', out_dir, *flags], capture_output=True, text=True, timeout=timeout)
        return p.returncode, (p.stdout + p.stderr).strip().splitlines()[-1:] if (p.stdout + p.stderr).strip() else []
    except subprocess.TimeoutExpired:
        return 'timeout', []


def chunk_summary(chunks_dir):
    c = collections.Counter()
    if os.path.isdir(chunks_dir):
        for fn in os.listdir(chunks_dir):
            m = re.match(r'(.{4})-\d+\.bin$', fn)
            if m:
                c[m.group(1)] += 1
    return c


def cast_types(chunks_dir, endian):
    """Count CASt member types; D4-D6 use a different header (u16 lens, type u8)."""
    types = collections.Counter()
    for fn in os.listdir(chunks_dir) if os.path.isdir(chunks_dir) else []:
        if not fn.startswith('CASt-') or not fn.endswith('.bin'):
            continue
        d = open(os.path.join(chunks_dir, fn), 'rb').read()
        if len(d) < 12:
            continue
        t, il, sl = struct.unpack('>III', d[:12])   # dump is always big-endian? verified below
        if t < 32 and il + sl + 12 <= len(d):
            types['d5+:%d' % t] += 1
        else:
            types['other-layout'] += 1
    return types


def main(out, inputs):
    os.makedirs(out, exist_ok=True)
    rows = []
    out_real = os.path.realpath(out)
    for idx, path in enumerate(inputs):
        name = os.path.basename(os.path.realpath(path))
        if name in ('', '.', '..') or os.sep in name:
            name = 'input%d' % idx
        if not os.path.realpath(os.path.join(out, name)).startswith(out_real + os.sep):
            raise SystemExit('refusing to write outside %s for input %r' % (out, path))
        row = dict(input=name)
        try:
            kind, data = container_bytes(path)
            row['container'] = kind
            movies = find_movies(data)
            row['embedded'] = ['%s@%d(%s)' % (fourcc, off, endian) for off, endian, k, fourcc in movies]
            results = []
            for i, (off, endian, k, fourcc) in enumerate(movies):
                stem = os.path.join(out, name, 'm%d' % i)
                os.makedirs(os.path.dirname(stem), exist_ok=True)
                ext = {'MV93': '.dxr', '39VM': '.dxr', 'MC95': '.cxt', '59CM': '.cxt',
                       'FGDM': '.dcr', 'MDGF': '.dcr', 'FGDC': '.cct', 'CDGF': '.cct'}[fourcc]
                r = dict(fourcc=fourcc)
                try:
                    r['extract'] = extract(data, off, endian, k, stem + ext)
                except Exception as e:
                    r['extract'] = 'ERROR %s' % e
                    results.append(r)
                    continue
                r['decompile'], r['decompile_msg'] = run_pr(stem + ext, stem + '_dec', '--dump-scripts')
                dec = [f for f in os.listdir(stem + '_dec') if re.search(r'\.(dir|cst)$', f)] if os.path.isdir(stem + '_dec') else []
                scripts = sum(1 for _, _, fs in os.walk(stem + '_dec') for f in fs if f.endswith('.ls'))
                r['scripts'] = scripts
                if dec:
                    rc, _ = run_pr(os.path.join(stem + '_dec', dec[0]), stem + '_dump', '--dump-chunks')
                    cdirs = [os.path.join(dp) for dp, dn, fs in os.walk(stem + '_dump') if os.path.basename(dp) == 'chunks']
                    cs = chunk_summary(cdirs[0]) if cdirs else collections.Counter()
                    r['dump'] = rc
                    r['chunks'] = {k2: v for k2, v in sorted(cs.items()) if k2 in ('CASt', 'BITD', 'STXT', 'snd ', 'sndH', 'sndS', 'ediM', 'CLUT', 'VWSC', 'Lscr', 'XMED')}
                    r['cast_layout'] = dict(cast_types(cdirs[0], endian)) if cdirs else {}
                results.append(r)
            row['movies'] = results
        except Exception as e:
            row['error'] = repr(e)
        rows.append(row)
        print(json.dumps(row, ensure_ascii=False))
    json.dump(rows, open(os.path.join(out, 'matrix.json'), 'w'), indent=1, ensure_ascii=False)


if __name__ == '__main__':
    main(sys.argv[1], sys.argv[2:])
