"""Pure-stdlib RFC 8032 strict Ed25519 public-key verification (zero secrets).

This module verifies signatures over public inputs only; it intentionally exposes
no private-key signing function so production signing always runs through the
pinned audited native tools (`Sparkle` `sign_update` and `minisign`).

Strictness properties:
- Enforces exact byte lengths (`len(public_key) == 32`, `len(signature) == 64`).
- Enforces canonical scalar range `S < L` (rejects malleable signatures).
- Enforces canonical compressed Edwards point decoding (`y < p`, rejects `-0`).
- Rejects small-order public keys (`[8]A == identity`).
- Verifies the strict un-cofactored equation `[S]B == R + [k]A`, matching
  `orlp/ed25519` (Sparkle) and `minisign-verify` `0.3.0`.
- Supports streaming verification over large files via SHA-512 chunked updates
  so 128 MiB archives never require buffering whole payloads in RAM.
"""
from __future__ import annotations

import hashlib
import os
from pathlib import Path
import stat

P = (1 << 255) - 19
L = (1 << 252) + 27742317777372353535851937790883648493
D = (-121665 * pow(121666, P - 2, P)) % P
SQRT_M1 = pow(2, (P - 1) // 4, P)
IDENTITY = (0, 1, 1, 0)
CHUNK_SIZE = 1024 * 1024


def _decode_point(raw: bytes) -> tuple[int, int, int, int] | None:
    if not isinstance(raw, (bytes, bytearray)) or len(raw) != 32:
        return None
    encoded = int.from_bytes(raw, "little")
    sign = (encoded >> 255) & 1
    y = encoded & ((1 << 255) - 1)
    if y >= P:
        return None
    y2 = (y * y) % P
    u = (y2 - 1) % P
    v = (D * y2 + 1) % P
    v3 = (v * v * v) % P
    v7 = (v3 * v3 * v) % P
    x = (u * v3 * pow((u * v7) % P, (P - 5) // 8, P)) % P
    vx2 = (v * x * x) % P
    if vx2 == u:
        pass
    elif vx2 == (-u) % P:
        x = (x * SQRT_M1) % P
    else:
        return None
    if x == 0 and sign == 1:
        return None
    if (x & 1) != sign:
        x = P - x
    return (x, y, 1, (x * y) % P)


def _point_add(
    p1: tuple[int, int, int, int],
    p2: tuple[int, int, int, int],
) -> tuple[int, int, int, int]:
    x1, y1, z1, t1 = p1
    x2, y2, z2, t2 = p2
    a = ((y1 - x1) * (y2 - x2)) % P
    b = ((y1 + x1) * (y2 + x2)) % P
    c = (2 * t1 * t2 * D) % P
    d = (2 * z1 * z2) % P
    e = (b - a) % P
    f = (d - c) % P
    g = (d + c) % P
    h = (b + a) % P
    return ((e * f) % P, (g * h) % P, (f * g) % P, (e * h) % P)


def _point_eq(
    p1: tuple[int, int, int, int],
    p2: tuple[int, int, int, int],
) -> bool:
    x1, y1, z1, _ = p1
    x2, y2, z2, _ = p2
    return (x1 * z2 - x2 * z1) % P == 0 and (y1 * z2 - y2 * z1) % P == 0


def _scalar_mul(
    point: tuple[int, int, int, int],
    scalar: int,
) -> tuple[int, int, int, int]:
    result = IDENTITY
    addend = point
    while scalar > 0:
        if scalar & 1:
            result = _point_add(result, addend)
        addend = _point_add(addend, addend)
        scalar >>= 1
    return result


def _make_base() -> tuple[int, int, int, int]:
    by = (4 * pow(5, P - 2, P)) % P
    encoded = by.to_bytes(32, "little")
    base = _decode_point(encoded)
    assert base is not None and (base[0] & 1) == 0
    return base


BASE = _make_base()


def is_valid_public_key(public_key: bytes) -> bool:
    """Return True iff `public_key` decodes canonically to a non-identity prime-order point."""
    point = _decode_point(public_key)
    if point is None or _point_eq(point, IDENTITY):
        return False
    return _point_eq(_scalar_mul(point, L), IDENTITY)


def _verify_challenge(
    public_key: bytes,
    signature: bytes,
    challenge_digest: bytes,
) -> bool:
    if (
        not isinstance(public_key, (bytes, bytearray))
        or not isinstance(signature, (bytes, bytearray))
        or len(public_key) != 32
        or len(signature) != 64
    ):
        return False
    r_bytes = bytes(signature[:32])
    s = int.from_bytes(signature[32:], "little")
    if s >= L:
        return False
    a_point = _decode_point(public_key)
    r_point = _decode_point(r_bytes)
    if a_point is None or r_point is None:
        return False
    if _point_eq(a_point, IDENTITY) or not _point_eq(_scalar_mul(a_point, L), IDENTITY):
        return False
    if _point_eq(_scalar_mul(r_point, 8), IDENTITY):
        return False
    k = int.from_bytes(challenge_digest, "little") % L
    lhs = _scalar_mul(BASE, s)
    rhs = _point_add(r_point, _scalar_mul(a_point, k))
    return _point_eq(lhs, rhs)


def verify(public_key: bytes, message: bytes, signature: bytes) -> bool:
    """Strictly verify an RFC 8032 pure Ed25519 signature over `message`."""
    if (
        not isinstance(public_key, (bytes, bytearray))
        or not isinstance(signature, (bytes, bytearray))
        or not isinstance(message, (bytes, bytearray, memoryview))
        or len(public_key) != 32
        or len(signature) != 64
    ):
        return False
    hasher = hashlib.sha512()
    hasher.update(signature[:32])
    hasher.update(public_key)
    hasher.update(message)
    return _verify_challenge(public_key, signature, hasher.digest())


def verify_file(
    public_key: bytes,
    path: Path,
    signature: bytes,
    *,
    expected_size: int | None = None,
    max_size: int | None = None,
) -> tuple[bool, int, str]:
    """Stream-verify an RFC 8032 pure Ed25519 signature over a file.

    Returns `(valid, byte_count, sha256_hex)` computed in a single read pass so
    the caller checks exact size and SHA-256 on the exact verified bytes.
    """
    if (
        not isinstance(public_key, (bytes, bytearray))
        or not isinstance(signature, (bytes, bytearray))
        or len(public_key) != 32
        or len(signature) != 64
    ):
        return False, 0, ""
    sig_hash = hashlib.sha512()
    sig_hash.update(signature[:32])
    sig_hash.update(public_key)
    sha256 = hashlib.sha256()
    total = 0
    flags = os.O_RDONLY | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0)
    try:
        fd = os.open(path, flags)
    except OSError:
        return False, 0, ""
    try:
        info = os.fstat(fd)
        if not stat.S_ISREG(info.st_mode):
            return False, 0, ""
        if max_size is not None and info.st_size > max_size:
            return False, info.st_size, ""
        with os.fdopen(fd, "rb", closefd=False) as stream:
            while chunk := stream.read(CHUNK_SIZE):
                total += len(chunk)
                if max_size is not None and total > max_size:
                    return False, total, ""
                sig_hash.update(chunk)
                sha256.update(chunk)
    except OSError:
        return False, 0, ""
    finally:
        os.close(fd)
    if expected_size is not None and total != expected_size:
        return False, total, sha256.hexdigest()
    valid = _verify_challenge(public_key, signature, sig_hash.digest())
    return valid, total, sha256.hexdigest()
