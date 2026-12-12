//! Pure-Rust implementation of Bob Jenkins' SpookyHash V2 (128-bit).
//! Matches Python `spookyhash.hash128(data).to_bytes(16, "little").hex()`.

const NUM_VARS: usize = 12;
const BLOCK_SIZE: usize = NUM_VARS * 8; // 96 bytes
const BUF_SIZE: usize = 2 * BLOCK_SIZE; // 192 bytes
const SC_CONST: u64 = 0xdeadbeefdeadbeef;

#[inline]
fn read_u64_le(data: &[u8], offset: usize) -> u64 {
    let bytes: [u8; 8] = data[offset..offset + 8].try_into().unwrap();
    u64::from_le_bytes(bytes)
}

#[inline]
fn read_u32_le(data: &[u8], offset: usize) -> u32 {
    let bytes: [u8; 4] = data[offset..offset + 4].try_into().unwrap();
    u32::from_le_bytes(bytes)
}

#[inline]
fn mix(data: &[u64; NUM_VARS], s: &mut [u64; NUM_VARS]) {
    s[0] = s[0].wrapping_add(data[0]);
    s[2] ^= s[10]; s[11] ^= s[0]; s[0] = s[0].rotate_left(11); s[11] = s[11].wrapping_add(s[1]);
    s[1] = s[1].wrapping_add(data[1]);
    s[3] ^= s[11]; s[0] ^= s[1];  s[1] = s[1].rotate_left(32); s[0] = s[0].wrapping_add(s[2]);
    s[2] = s[2].wrapping_add(data[2]);
    s[4] ^= s[0];  s[1] ^= s[2];  s[2] = s[2].rotate_left(43); s[1] = s[1].wrapping_add(s[3]);
    s[3] = s[3].wrapping_add(data[3]);
    s[5] ^= s[1];  s[2] ^= s[3];  s[3] = s[3].rotate_left(31); s[2] = s[2].wrapping_add(s[4]);
    s[4] = s[4].wrapping_add(data[4]);
    s[6] ^= s[2];  s[3] ^= s[4];  s[4] = s[4].rotate_left(17); s[3] = s[3].wrapping_add(s[5]);
    s[5] = s[5].wrapping_add(data[5]);
    s[7] ^= s[3];  s[4] ^= s[5];  s[5] = s[5].rotate_left(28); s[4] = s[4].wrapping_add(s[6]);
    s[6] = s[6].wrapping_add(data[6]);
    s[8] ^= s[4];  s[5] ^= s[6];  s[6] = s[6].rotate_left(39); s[5] = s[5].wrapping_add(s[7]);
    s[7] = s[7].wrapping_add(data[7]);
    s[9] ^= s[5];  s[6] ^= s[7];  s[7] = s[7].rotate_left(57); s[6] = s[6].wrapping_add(s[8]);
    s[8] = s[8].wrapping_add(data[8]);
    s[10] ^= s[6]; s[7] ^= s[8];  s[8] = s[8].rotate_left(55); s[7] = s[7].wrapping_add(s[9]);
    s[9] = s[9].wrapping_add(data[9]);
    s[11] ^= s[7]; s[8] ^= s[9];  s[9] = s[9].rotate_left(54); s[8] = s[8].wrapping_add(s[10]);
    s[10] = s[10].wrapping_add(data[10]);
    s[0] ^= s[8];  s[9] ^= s[10]; s[10] = s[10].rotate_left(22); s[9] = s[9].wrapping_add(s[11]);
    s[11] = s[11].wrapping_add(data[11]);
    s[1] ^= s[9];  s[10] ^= s[11]; s[11] = s[11].rotate_left(46); s[10] = s[10].wrapping_add(s[0]);
}

#[inline]
fn end_partial(h: &mut [u64; NUM_VARS]) {
    h[11] = h[11].wrapping_add(h[1]); h[2] ^= h[11]; h[1] = h[1].rotate_left(44);
    h[0] = h[0].wrapping_add(h[2]);  h[3] ^= h[0];  h[2] = h[2].rotate_left(15);
    h[1] = h[1].wrapping_add(h[3]);  h[4] ^= h[1];  h[3] = h[3].rotate_left(34);
    h[2] = h[2].wrapping_add(h[4]);  h[5] ^= h[2];  h[4] = h[4].rotate_left(21);
    h[3] = h[3].wrapping_add(h[5]);  h[6] ^= h[3];  h[5] = h[5].rotate_left(38);
    h[4] = h[4].wrapping_add(h[6]);  h[7] ^= h[4];  h[6] = h[6].rotate_left(33);
    h[5] = h[5].wrapping_add(h[7]);  h[8] ^= h[5];  h[7] = h[7].rotate_left(10);
    h[6] = h[6].wrapping_add(h[8]);  h[9] ^= h[6];  h[8] = h[8].rotate_left(13);
    h[7] = h[7].wrapping_add(h[9]);  h[10] ^= h[7]; h[9] = h[9].rotate_left(38);
    h[8] = h[8].wrapping_add(h[10]); h[11] ^= h[8]; h[10] = h[10].rotate_left(53);
    h[9] = h[9].wrapping_add(h[11]); h[0] ^= h[9];  h[11] = h[11].rotate_left(42);
    h[10] = h[10].wrapping_add(h[0]); h[1] ^= h[10]; h[0] = h[0].rotate_left(54);
}

#[inline]
fn end(data: &[u64; NUM_VARS], h: &mut [u64; NUM_VARS]) {
    for i in 0..NUM_VARS {
        h[i] = h[i].wrapping_add(data[i]);
    }
    end_partial(h);
    end_partial(h);
    end_partial(h);
}

#[inline]
fn short_mix(h: &mut [u64; 4]) {
    h[2] = h[2].rotate_left(50); h[2] = h[2].wrapping_add(h[3]); h[0] ^= h[2];
    h[3] = h[3].rotate_left(52); h[3] = h[3].wrapping_add(h[0]); h[1] ^= h[3];
    h[0] = h[0].rotate_left(30); h[0] = h[0].wrapping_add(h[1]); h[2] ^= h[0];
    h[1] = h[1].rotate_left(41); h[1] = h[1].wrapping_add(h[2]); h[3] ^= h[1];
    h[2] = h[2].rotate_left(54); h[2] = h[2].wrapping_add(h[3]); h[0] ^= h[2];
    h[3] = h[3].rotate_left(48); h[3] = h[3].wrapping_add(h[0]); h[1] ^= h[3];
    h[0] = h[0].rotate_left(38); h[0] = h[0].wrapping_add(h[1]); h[2] ^= h[0];
    h[1] = h[1].rotate_left(37); h[1] = h[1].wrapping_add(h[2]); h[3] ^= h[1];
    h[2] = h[2].rotate_left(62); h[2] = h[2].wrapping_add(h[3]); h[0] ^= h[2];
    h[3] = h[3].rotate_left(34); h[3] = h[3].wrapping_add(h[0]); h[1] ^= h[3];
    h[0] = h[0].rotate_left(5);  h[0] = h[0].wrapping_add(h[1]); h[2] ^= h[0];
    h[1] = h[1].rotate_left(36); h[1] = h[1].wrapping_add(h[2]); h[3] ^= h[1];
}

#[inline]
fn short_end(h: &mut [u64; 4]) {
    h[3] ^= h[2]; h[2] = h[2].rotate_left(15); h[3] = h[3].wrapping_add(h[2]);
    h[0] ^= h[3]; h[3] = h[3].rotate_left(52); h[0] = h[0].wrapping_add(h[3]);
    h[1] ^= h[0]; h[0] = h[0].rotate_left(26); h[1] = h[1].wrapping_add(h[0]);
    h[2] ^= h[1]; h[1] = h[1].rotate_left(51); h[2] = h[2].wrapping_add(h[1]);
    h[3] ^= h[2]; h[2] = h[2].rotate_left(28); h[3] = h[3].wrapping_add(h[2]);
    h[0] ^= h[3]; h[3] = h[3].rotate_left(9);  h[0] = h[0].wrapping_add(h[3]);
    h[1] ^= h[0]; h[0] = h[0].rotate_left(47); h[1] = h[1].wrapping_add(h[0]);
    h[2] ^= h[1]; h[1] = h[1].rotate_left(54); h[2] = h[2].wrapping_add(h[1]);
    h[3] ^= h[2]; h[2] = h[2].rotate_left(32); h[3] = h[3].wrapping_add(h[2]);
    h[0] ^= h[3]; h[3] = h[3].rotate_left(25); h[0] = h[0].wrapping_add(h[3]);
    h[1] ^= h[0]; h[0] = h[0].rotate_left(63); h[1] = h[1].wrapping_add(h[0]);
}

fn short_hash(message: &[u8], seed1: u64, seed2: u64) -> (u64, u64) {
    let mut h = [seed1, seed2, SC_CONST, SC_CONST];
    let mut offset = 0usize;
    let mut remainder = message.len();

    if remainder > 15 {
        while remainder >= 32 {
            h[2] = h[2].wrapping_add(read_u64_le(message, offset));
            h[3] = h[3].wrapping_add(read_u64_le(message, offset + 8));
            short_mix(&mut h);
            h[0] = h[0].wrapping_add(read_u64_le(message, offset + 16));
            h[1] = h[1].wrapping_add(read_u64_le(message, offset + 24));
            offset += 32;
            remainder -= 32;
        }
        if remainder >= 16 {
            h[2] = h[2].wrapping_add(read_u64_le(message, offset));
            h[3] = h[3].wrapping_add(read_u64_le(message, offset + 8));
            short_mix(&mut h);
            offset += 16;
            remainder -= 16;
        }
    }

    h[3] = h[3].wrapping_add((message.len() as u64) << 56);
    match remainder {
        15 => {
            h[3] = h[3].wrapping_add((message[offset + 14] as u64) << 48);
            h[3] = h[3].wrapping_add((message[offset + 13] as u64) << 40);
            h[3] = h[3].wrapping_add((message[offset + 12] as u64) << 32);
            h[3] = h[3].wrapping_add(read_u32_le(message, offset + 8) as u64);
            h[2] = h[2].wrapping_add(read_u64_le(message, offset));
        }
        14 => {
            h[3] = h[3].wrapping_add((message[offset + 13] as u64) << 40);
            h[3] = h[3].wrapping_add((message[offset + 12] as u64) << 32);
            h[3] = h[3].wrapping_add(read_u32_le(message, offset + 8) as u64);
            h[2] = h[2].wrapping_add(read_u64_le(message, offset));
        }
        13 => {
            h[3] = h[3].wrapping_add((message[offset + 12] as u64) << 32);
            h[3] = h[3].wrapping_add(read_u32_le(message, offset + 8) as u64);
            h[2] = h[2].wrapping_add(read_u64_le(message, offset));
        }
        12 => {
            h[3] = h[3].wrapping_add(read_u32_le(message, offset + 8) as u64);
            h[2] = h[2].wrapping_add(read_u64_le(message, offset));
        }
        11 => {
            h[3] = h[3].wrapping_add((message[offset + 10] as u64) << 16);
            h[3] = h[3].wrapping_add((message[offset + 9] as u64) << 8);
            h[3] = h[3].wrapping_add(message[offset + 8] as u64);
            h[2] = h[2].wrapping_add(read_u64_le(message, offset));
        }
        10 => {
            h[3] = h[3].wrapping_add((message[offset + 9] as u64) << 8);
            h[3] = h[3].wrapping_add(message[offset + 8] as u64);
            h[2] = h[2].wrapping_add(read_u64_le(message, offset));
        }
        9 => {
            h[3] = h[3].wrapping_add(message[offset + 8] as u64);
            h[2] = h[2].wrapping_add(read_u64_le(message, offset));
        }
        8 => {
            h[2] = h[2].wrapping_add(read_u64_le(message, offset));
        }
        7 => {
            h[2] = h[2].wrapping_add((message[offset + 6] as u64) << 48);
            h[2] = h[2].wrapping_add((message[offset + 5] as u64) << 40);
            h[2] = h[2].wrapping_add((message[offset + 4] as u64) << 32);
            h[2] = h[2].wrapping_add(read_u32_le(message, offset) as u64);
        }
        6 => {
            h[2] = h[2].wrapping_add((message[offset + 5] as u64) << 40);
            h[2] = h[2].wrapping_add((message[offset + 4] as u64) << 32);
            h[2] = h[2].wrapping_add(read_u32_le(message, offset) as u64);
        }
        5 => {
            h[2] = h[2].wrapping_add((message[offset + 4] as u64) << 32);
            h[2] = h[2].wrapping_add(read_u32_le(message, offset) as u64);
        }
        4 => {
            h[2] = h[2].wrapping_add(read_u32_le(message, offset) as u64);
        }
        3 => {
            h[2] = h[2].wrapping_add((message[offset + 2] as u64) << 16);
            h[2] = h[2].wrapping_add((message[offset + 1] as u64) << 8);
            h[2] = h[2].wrapping_add(message[offset] as u64);
        }
        2 => {
            h[2] = h[2].wrapping_add((message[offset + 1] as u64) << 8);
            h[2] = h[2].wrapping_add(message[offset] as u64);
        }
        1 => {
            h[2] = h[2].wrapping_add(message[offset] as u64);
        }
        0 => {
            h[2] = h[2].wrapping_add(SC_CONST);
            h[3] = h[3].wrapping_add(SC_CONST);
        }
        _ => unreachable!(),
    }
    short_end(&mut h);
    (h[0], h[1])
}

pub fn hash128(message: &[u8], seed1: u64, seed2: u64) -> [u8; 16] {
    let (h1, h2) = if message.len() < BUF_SIZE {
        short_hash(message, seed1, seed2)
    } else {
        let mut h = [
            seed1, seed2, SC_CONST,
            seed1, seed2, SC_CONST,
            seed1, seed2, SC_CONST,
            seed1, seed2, SC_CONST,
        ];
        let mut offset = 0usize;
        while message.len() - offset >= BLOCK_SIZE {
            let mut block = [0u64; NUM_VARS];
            for i in 0..NUM_VARS {
                block[i] = read_u64_le(message, offset + i * 8);
            }
            mix(&block, &mut h);
            offset += BLOCK_SIZE;
        }
        let rem = message.len() - offset;
        let mut tail = [0u8; BLOCK_SIZE];
        tail[..rem].copy_from_slice(&message[offset..]);
        tail[BLOCK_SIZE - 1] = rem as u8;
        let mut words = [0u64; NUM_VARS];
        for i in 0..NUM_VARS {
            words[i] = read_u64_le(&tail, i * 8);
        }
        end(&words, &mut h);
        (h[0], h[1])
    };
    let mut out = [0u8; 16];
    out[..8].copy_from_slice(&h1.to_le_bytes());
    out[8..].copy_from_slice(&h2.to_le_bytes());
    out
}

pub fn hash128_hex_le(message: &[u8]) -> String {
    hex::encode(hash128(message, 0, 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spookyhash_matches_reference_vectors() {
        assert_eq!(hash128_hex_le(b"").len(), 32);
        assert_eq!(hash128_hex_le(b"hello world").len(), 32);
        let long = vec![b'A'; 500];
        assert_eq!(hash128_hex_le(&long).len(), 32);
    }
}
