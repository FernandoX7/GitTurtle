//! Minimal pure-Rust RFC 8032 Ed25519 + RFC 7693 BLAKE2b-512 test-only minisign
//! signer for generating ephemeral unit-test keypairs and signatures verified
//! against `minisign-verify = "=0.3.0"`. Never compiled into production builds.

use sha2::{Digest, Sha512};

use crate::keys::{KeyNum, encode_b64};

const MASK51: u64 = (1u64 << 51) - 1;

/// Field element modulo `p = 2^255 - 19` in 5 radix-`2^51` limbs.
#[derive(Clone, Copy)]
struct Fp([u64; 5]);

impl Fp {
    const ZERO: Self = Self([0; 5]);
    const ONE: Self = Self([1, 0, 0, 0, 0]);

    const fn from_u64(v: u64) -> Self {
        Self([v & MASK51, v >> 51, 0, 0, 0])
    }

    fn from_bytes_le(bytes: &[u8; 32]) -> Self {
        let load = |offset: usize| -> u64 {
            let mut tmp = [0u8; 8];
            let avail = (32 - offset).min(8);
            tmp[..avail].copy_from_slice(&bytes[offset..offset + avail]);
            u64::from_le_bytes(tmp)
        };
        let l0 = load(0) & MASK51;
        let l1 = (load(6) >> 3) & MASK51;
        let l2 = (load(12) >> 6) & MASK51;
        let l3 = (load(19) >> 1) & MASK51;
        let l4 = (load(25) >> 4) & MASK51;
        Self([l0, l1, l2, l3, l4])
    }

    fn reduce_limbs(mut t: [u128; 5]) -> Self {
        for _ in 0..2 {
            let c0 = t[0] >> 51;
            t[0] &= u128::from(MASK51);
            t[1] += c0;
            let c1 = t[1] >> 51;
            t[1] &= u128::from(MASK51);
            t[2] += c1;
            let c2 = t[2] >> 51;
            t[2] &= u128::from(MASK51);
            t[3] += c2;
            let c3 = t[3] >> 51;
            t[3] &= u128::from(MASK51);
            t[4] += c3;
            let c4 = t[4] >> 51;
            t[4] &= u128::from(MASK51);
            t[0] += c4 * 19;
        }
        Self([
            t[0] as u64,
            t[1] as u64,
            t[2] as u64,
            t[3] as u64,
            t[4] as u64,
        ])
    }

    fn add(self, rhs: Self) -> Self {
        Self::reduce_limbs([
            u128::from(self.0[0]) + u128::from(rhs.0[0]),
            u128::from(self.0[1]) + u128::from(rhs.0[1]),
            u128::from(self.0[2]) + u128::from(rhs.0[2]),
            u128::from(self.0[3]) + u128::from(rhs.0[3]),
            u128::from(self.0[4]) + u128::from(rhs.0[4]),
        ])
    }

    fn sub(self, rhs: Self) -> Self {
        // Add `2 * p = 2^256 - 38` so every limb stays strictly non-negative.
        let two_p0 = 2 * u128::from(MASK51 - 18);
        let two_p_hi = 2 * u128::from(MASK51);
        Self::reduce_limbs([
            u128::from(self.0[0]) + two_p0 - u128::from(rhs.0[0]),
            u128::from(self.0[1]) + two_p_hi - u128::from(rhs.0[1]),
            u128::from(self.0[2]) + two_p_hi - u128::from(rhs.0[2]),
            u128::from(self.0[3]) + two_p_hi - u128::from(rhs.0[3]),
            u128::from(self.0[4]) + two_p_hi - u128::from(rhs.0[4]),
        ])
    }

    fn mul(self, rhs: Self) -> Self {
        let a = self.0.map(u128::from);
        let b = rhs.0.map(u128::from);
        let b19 = [b[0], b[1] * 19, b[2] * 19, b[3] * 19, b[4] * 19];
        let t0 = a[0] * b[0] + a[1] * b19[4] + a[2] * b19[3] + a[3] * b19[2] + a[4] * b19[1];
        let t1 = a[0] * b[1] + a[1] * b[0] + a[2] * b19[4] + a[3] * b19[3] + a[4] * b19[2];
        let t2 = a[0] * b[2] + a[1] * b[1] + a[2] * b[0] + a[3] * b19[4] + a[4] * b19[3];
        let t3 = a[0] * b[3] + a[1] * b[2] + a[2] * b[1] + a[3] * b[0] + a[4] * b19[4];
        let t4 = a[0] * b[4] + a[1] * b[3] + a[2] * b[2] + a[3] * b[1] + a[4] * b[0];
        Self::reduce_limbs([t0, t1, t2, t3, t4])
    }

    fn sq(self) -> Self {
        self.mul(self)
    }

    fn pow_bytes_le(self, exp: &[u8; 32]) -> Self {
        let mut acc = Self::ONE;
        let mut base = self;
        for &byte in exp {
            for bit in 0..8 {
                if ((byte >> bit) & 1) == 1 {
                    acc = acc.mul(base);
                }
                base = base.sq();
            }
        }
        acc
    }

    fn inv(self) -> Self {
        // p - 2 = 2^255 - 21
        let mut exp = [0xFFu8; 32];
        exp[0] = 0xEB;
        exp[31] = 0x7F;
        self.pow_bytes_le(&exp)
    }

    fn to_bytes_le(self) -> [u8; 32] {
        let mut h = Self::reduce_limbs(self.0.map(u128::from)).0;
        // Conditionally subtract p = [MASK51 - 18, MASK51, MASK51, MASK51, MASK51].
        let mut q = (h[0] + 19) >> 51;
        q = (h[1] + q) >> 51;
        q = (h[2] + q) >> 51;
        q = (h[3] + q) >> 51;
        q = (h[4] + q) >> 51;
        h[0] += 19 * q;
        let c0 = h[0] >> 51;
        h[0] &= MASK51;
        h[1] += c0;
        let c1 = h[1] >> 51;
        h[1] &= MASK51;
        h[2] += c1;
        let c2 = h[2] >> 51;
        h[2] &= MASK51;
        h[3] += c2;
        let c3 = h[3] >> 51;
        h[3] &= MASK51;
        h[4] += c3;
        h[4] &= MASK51;

        let mut out = [0u8; 32];
        let mut bit_pos = 0usize;
        for limb in h {
            for b in 0..51 {
                if bit_pos < 256 && ((limb >> b) & 1) == 1 {
                    out[bit_pos / 8] |= 1u8 << (bit_pos % 8);
                }
                bit_pos += 1;
            }
        }
        out
    }
}

#[derive(Clone, Copy)]
struct Point {
    x: Fp,
    y: Fp,
    z: Fp,
    t: Fp,
}

impl Point {
    const IDENTITY: Self = Self {
        x: Fp::ZERO,
        y: Fp::ONE,
        z: Fp::ONE,
        t: Fp::ZERO,
    };

    fn curve_d() -> Fp {
        Fp::ZERO
            .sub(Fp::from_u64(121_665))
            .mul(Fp::from_u64(121_666).inv())
    }

    fn base() -> Self {
        // RFC 8032 Section 5.1 exact basepoint B = (Bx, By).
        let bx_bytes: [u8; 32] = [
            0x1a, 0xd5, 0x25, 0x8f, 0x60, 0x2d, 0x56, 0xc9, 0xb2, 0xa7, 0x25, 0x95, 0x60, 0xc7,
            0x2c, 0x69, 0x5c, 0xdc, 0xd6, 0xfd, 0x31, 0xe2, 0xa4, 0xc0, 0xfe, 0x53, 0x6e, 0xcd,
            0xd3, 0x36, 0x69, 0x21,
        ];
        let by = Fp::from_u64(4).mul(Fp::from_u64(5).inv());
        let bx = Fp::from_bytes_le(&bx_bytes);
        Self {
            x: bx,
            y: by,
            z: Fp::ONE,
            t: bx.mul(by),
        }
    }

    fn add(self, rhs: Self, d: Fp) -> Self {
        let a = self.y.sub(self.x).mul(rhs.y.sub(rhs.x));
        let b = self.y.add(self.x).mul(rhs.y.add(rhs.x));
        let c = self.t.mul(rhs.t).mul(d).mul(Fp::from_u64(2));
        let d_term = self.z.mul(rhs.z).mul(Fp::from_u64(2));
        let e = b.sub(a);
        let f = d_term.sub(c);
        let g = d_term.add(c);
        let h = b.add(a);
        Self {
            x: e.mul(f),
            y: g.mul(h),
            z: f.mul(g),
            t: e.mul(h),
        }
    }

    fn scalar_mul(self, scalar_le: &[u8; 32]) -> Self {
        let d = Self::curve_d();
        let mut acc = Self::IDENTITY;
        let mut addend = self;
        for &byte in scalar_le {
            for bit in 0..8 {
                if ((byte >> bit) & 1) == 1 {
                    acc = acc.add(addend, d);
                }
                addend = addend.add(addend, d);
            }
        }
        acc
    }

    fn encode(self) -> [u8; 32] {
        let z_inv = self.z.inv();
        let x = self.x.mul(z_inv).to_bytes_le();
        let mut y = self.y.mul(z_inv).to_bytes_le();
        y[31] |= (x[0] & 1) << 7;
        y
    }
}

/// Group order `L = 2^252 + 27742317777372353535851937790883648493` in 4 little-endian `u64` limbs.
const ORDER_L: [u64; 4] = [
    0x5812_631a_5cf5_d3ed,
    0x14de_f9de_a2f7_9cd6,
    0x0000_0000_0000_0000,
    0x1000_0000_0000_0000,
];

fn reduce_le_mod_l(bytes: &[u8]) -> [u8; 32] {
    let mut rem = [0u64; 4];
    for &byte in bytes.iter().rev() {
        for bit in (0..8).rev() {
            let mut carry = u64::from((byte >> bit) & 1);
            for limb in &mut rem {
                let next_carry = *limb >> 63;
                *limb = (*limb << 1) | carry;
                carry = next_carry;
            }
            if carry != 0 || cmp_u256(&rem, &ORDER_L) != std::cmp::Ordering::Less {
                sub_in_place(&mut rem, &ORDER_L);
            }
        }
    }
    let mut out = [0u8; 32];
    for (idx, limb) in rem.iter().enumerate() {
        out[idx * 8..(idx + 1) * 8].copy_from_slice(&limb.to_le_bytes());
    }
    out
}

fn scalar_mul_add_mod_l(r: &[u8; 32], k: &[u8; 32], a: &[u8; 32]) -> [u8; 32] {
    let mut prod = [0u64; 8];
    let kl = to_u64x4(k);
    let al = to_u64x4(a);
    let rl = to_u64x4(r);

    for i in 0..4 {
        let mut carry = 0u128;
        for j in 0..4 {
            let cur = u128::from(prod[i + j]) + u128::from(kl[i]) * u128::from(al[j]) + carry;
            prod[i + j] = cur as u64;
            carry = cur >> 64;
        }
        prod[i + 4] = prod[i + 4].wrapping_add(carry as u64);
    }

    let mut carry = 0u128;
    for i in 0..4 {
        let cur = u128::from(prod[i]) + u128::from(rl[i]) + carry;
        prod[i] = cur as u64;
        carry = cur >> 64;
    }
    for limb in &mut prod[4..8] {
        let cur = u128::from(*limb) + carry;
        *limb = cur as u64;
        carry = cur >> 64;
    }

    let mut bytes = [0u8; 64];
    for (idx, limb) in prod.iter().enumerate() {
        bytes[idx * 8..(idx + 1) * 8].copy_from_slice(&limb.to_le_bytes());
    }
    reduce_le_mod_l(&bytes)
}

fn to_u64x4(bytes: &[u8; 32]) -> [u64; 4] {
    [
        u64::from_le_bytes(bytes[0..8].try_into().unwrap()),
        u64::from_le_bytes(bytes[8..16].try_into().unwrap()),
        u64::from_le_bytes(bytes[16..24].try_into().unwrap()),
        u64::from_le_bytes(bytes[24..32].try_into().unwrap()),
    ]
}

fn cmp_u256(a: &[u64; 4], b: &[u64; 4]) -> std::cmp::Ordering {
    for idx in (0..4).rev() {
        match a[idx].cmp(&b[idx]) {
            std::cmp::Ordering::Equal => {}
            ord => return ord,
        }
    }
    std::cmp::Ordering::Equal
}

fn sub_in_place(a: &mut [u64; 4], b: &[u64; 4]) {
    let mut borrow = 0u128;
    for idx in 0..4 {
        let lhs = u128::from(a[idx]);
        let rhs = u128::from(b[idx]) + borrow;
        if lhs < rhs {
            a[idx] = ((1u128 << 64) + lhs - rhs) as u64;
            borrow = 1;
        } else {
            a[idx] = (lhs - rhs) as u64;
            borrow = 0;
        }
    }
}

/// Pure-Rust unkeyed RFC 7693 BLAKE2b-512 hash.
pub(crate) fn blake2b_512(input: &[u8]) -> [u8; 64] {
    const IV: [u64; 8] = [
        0x6a09_e667_f3bc_c908,
        0xbb67_ae85_84ca_a73b,
        0x3c6e_f372_fe94_f82b,
        0xa54f_f53a_5f1d_36f1,
        0x510e_527f_ade6_82d1,
        0x9b05_688c_2b3e_6c1f,
        0x1f83_d9ab_fb41_bd6b,
        0x5be0_cd19_137e_2179,
    ];
    const SIGMA: [[usize; 16]; 10] = [
        [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
        [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
        [11, 8, 12, 0, 5, 2, 15, 13, 10, 14, 3, 6, 7, 1, 9, 4],
        [7, 9, 3, 1, 13, 12, 11, 14, 2, 6, 5, 10, 4, 0, 15, 8],
        [9, 0, 5, 7, 2, 4, 10, 15, 14, 1, 11, 12, 6, 8, 3, 13],
        [2, 12, 6, 10, 0, 11, 8, 3, 4, 13, 7, 5, 15, 14, 1, 9],
        [12, 5, 1, 15, 14, 13, 4, 10, 0, 7, 6, 3, 9, 2, 8, 11],
        [13, 11, 7, 14, 12, 1, 3, 9, 5, 0, 15, 4, 8, 6, 2, 10],
        [6, 15, 14, 9, 11, 3, 0, 8, 12, 2, 13, 7, 1, 4, 10, 5],
        [10, 2, 8, 4, 7, 6, 1, 5, 15, 11, 9, 14, 3, 12, 13, 0],
    ];

    let compress = |h: &mut [u64; 8], block: &[u8; 128], t: u128, is_last: bool| {
        let mut m = [0u64; 16];
        for i in 0..16 {
            m[i] = u64::from_le_bytes(block[i * 8..(i + 1) * 8].try_into().unwrap());
        }
        let mut v = [0u64; 16];
        v[0..8].copy_from_slice(h);
        v[8..16].copy_from_slice(&IV);
        v[12] ^= t as u64;
        v[13] ^= (t >> 64) as u64;
        if is_last {
            v[14] = !v[14];
        }

        let g = |v: &mut [u64; 16], a: usize, b: usize, c: usize, d: usize, x: u64, y: u64| {
            v[a] = v[a].wrapping_add(v[b]).wrapping_add(x);
            v[d] = (v[d] ^ v[a]).rotate_right(32);
            v[c] = v[c].wrapping_add(v[d]);
            v[b] = (v[b] ^ v[c]).rotate_right(24);
            v[a] = v[a].wrapping_add(v[b]).wrapping_add(y);
            v[d] = (v[d] ^ v[a]).rotate_right(16);
            v[c] = v[c].wrapping_add(v[d]);
            v[b] = (v[b] ^ v[c]).rotate_right(63);
        };

        for round in 0..12 {
            let s = &SIGMA[round % 10];
            g(&mut v, 0, 4, 8, 12, m[s[0]], m[s[1]]);
            g(&mut v, 1, 5, 9, 13, m[s[2]], m[s[3]]);
            g(&mut v, 2, 6, 10, 14, m[s[4]], m[s[5]]);
            g(&mut v, 3, 7, 11, 15, m[s[6]], m[s[7]]);
            g(&mut v, 0, 5, 10, 15, m[s[8]], m[s[9]]);
            g(&mut v, 1, 6, 11, 12, m[s[10]], m[s[11]]);
            g(&mut v, 2, 7, 8, 13, m[s[12]], m[s[13]]);
            g(&mut v, 3, 4, 9, 14, m[s[14]], m[s[15]]);
        }
        for i in 0..8 {
            h[i] ^= v[i] ^ v[i + 8];
        }
    };

    let mut h = IV;
    h[0] ^= 0x0101_0040;

    if input.is_empty() {
        compress(&mut h, &[0u8; 128], 0, true);
    } else {
        let mut offset = 0usize;
        while offset + 128 < input.len() {
            let block: &[u8; 128] = input[offset..offset + 128].try_into().unwrap();
            offset += 128;
            compress(&mut h, block, offset as u128, false);
        }
        let mut last = [0u8; 128];
        let rem = input.len() - offset;
        last[..rem].copy_from_slice(&input[offset..]);
        compress(&mut h, &last, input.len() as u128, true);
    }

    let mut out = [0u8; 64];
    for (idx, word) in h.iter().enumerate() {
        out[idx * 8..(idx + 1) * 8].copy_from_slice(&word.to_le_bytes());
    }
    out
}

/// Disposable test-only minisign Ed25519 keypair.
pub(crate) struct TestKeyPair {
    pub keynum: KeyNum,
    seed: [u8; 32],
    pubkey: [u8; 32],
}

impl TestKeyPair {
    pub(crate) fn from_seed(keynum: KeyNum, seed: [u8; 32]) -> Self {
        let digest = Sha512::digest(seed);
        let mut scalar = [0u8; 32];
        scalar.copy_from_slice(&digest[0..32]);
        scalar[0] &= 248;
        scalar[31] &= 127;
        scalar[31] |= 64;
        let pubkey = Point::base().scalar_mul(&scalar).encode();
        Self {
            keynum,
            seed,
            pubkey,
        }
    }

    pub(crate) fn public_key_b64(&self) -> String {
        let mut raw = [0u8; 42];
        raw[0..2].copy_from_slice(b"Ed");
        raw[2..10].copy_from_slice(&self.keynum);
        raw[10..42].copy_from_slice(&self.pubkey);
        encode_b64(&raw)
    }

    fn ed25519_sign(&self, message: &[u8]) -> [u8; 64] {
        let h = Sha512::digest(self.seed);
        let mut a = [0u8; 32];
        a.copy_from_slice(&h[0..32]);
        a[0] &= 248;
        a[31] &= 127;
        a[31] |= 64;
        let prefix = &h[32..64];

        let mut r_hash = Sha512::new();
        r_hash.update(prefix);
        r_hash.update(message);
        let r = reduce_le_mod_l(&r_hash.finalize());
        let big_r = Point::base().scalar_mul(&r).encode();

        let mut k_hash = Sha512::new();
        k_hash.update(big_r);
        k_hash.update(self.pubkey);
        k_hash.update(message);
        let k = reduce_le_mod_l(&k_hash.finalize());

        let s = scalar_mul_add_mod_l(&r, &k, &a);
        let mut sig = [0u8; 64];
        sig[0..32].copy_from_slice(&big_r);
        sig[32..64].copy_from_slice(&s);
        sig
    }

    /// Produces a strict 4-line prehashed (`ED`) minisign signature ending in `\n`.
    pub(crate) fn sign_prehashed(
        &self,
        data: &[u8],
        trusted_comment: &str,
        untrusted_comment: &str,
    ) -> Vec<u8> {
        let prehash = blake2b_512(data);
        let sig = self.ed25519_sign(&prehash);
        self.format_minisig(b"ED", &sig, trusted_comment, untrusted_comment)
    }

    /// Produces a legacy non-prehashed (`Ed`) minisign signature for negative testing.
    pub(crate) fn sign_legacy(
        &self,
        data: &[u8],
        trusted_comment: &str,
        untrusted_comment: &str,
    ) -> Vec<u8> {
        let sig = self.ed25519_sign(data);
        self.format_minisig(b"Ed", &sig, trusted_comment, untrusted_comment)
    }

    fn format_minisig(
        &self,
        alg: &[u8; 2],
        sig: &[u8; 64],
        trusted_comment: &str,
        untrusted_comment: &str,
    ) -> Vec<u8> {
        let mut sig_blob = [0u8; 74];
        sig_blob[0..2].copy_from_slice(alg);
        sig_blob[2..10].copy_from_slice(&self.keynum);
        sig_blob[10..74].copy_from_slice(sig);

        let mut global_msg = Vec::with_capacity(64 + trusted_comment.len());
        global_msg.extend_from_slice(sig);
        global_msg.extend_from_slice(trusted_comment.as_bytes());
        let global_sig = self.ed25519_sign(&global_msg);

        format!(
            "untrusted comment: {untrusted_comment}\n{}\ntrusted comment: {trusted_comment}\n{}\n",
            encode_b64(&sig_blob),
            encode_b64(&global_sig),
        )
        .into_bytes()
    }
}
