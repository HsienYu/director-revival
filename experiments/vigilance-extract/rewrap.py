"""Rewrap a movie embedded in a classic Mac Director projector (data fork) so
its absolute chunk offsets stay valid: keep the file intact, replace the first
32 bytes with a RIFX/MV93 header whose imap points at the embedded movie's mmap."""
import struct, sys
src, movie_off, dst = sys.argv[1], int(sys.argv[2]), sys.argv[3]
d = bytearray(open(src, 'rb').read())
assert d[movie_off:movie_off+4] == b'RIFX' and d[movie_off+8:movie_off+12] == b'MV93'
imap = movie_off + 12
assert d[imap:imap+4] == b'imap', d[imap:imap+4]
mmap_off = struct.unpack('>I', d[imap+12:imap+16])[0]
assert d[mmap_off:mmap_off+4] == b'mmap', d[mmap_off:mmap_off+4]
hdr = b'RIFX' + struct.pack('>I', len(d) - 8) + b'MV93' + b'imap' + struct.pack('>III', 24, 1, mmap_off) + struct.pack('>I', 1923)
assert len(hdr) == 32
d[0:32] = hdr
open(dst, 'wb').write(d)
print('mmap at', mmap_off, 'wrote', dst, len(d))
