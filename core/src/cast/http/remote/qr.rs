//! QR Model 2, version 4-L, byte mode, with the lowest-penalty data mask. This size holds an IPv4
//! phone pairing URL.

pub const SIZE: usize = 33;
const DATA: usize = 80;
const PARITY: usize = 20;

pub type Matrix = [[bool; SIZE]; SIZE];

pub fn encode(text: &str) -> Option<Matrix> {
    if text.len() > DATA - 2 {
        return None;
    }
    let mut data = [0; DATA];
    data[0] = 0x40 | (text.len() as u8 >> 4);
    data[1] = (text.len() as u8) << 4;
    for (i, byte) in text.bytes().enumerate() {
        data[i + 1] |= byte >> 4;
        data[i + 2] = byte << 4;
    }
    // The remaining low nibble is the terminator. Fill the unused whole bytes.
    for (i, byte) in data[text.len() + 2..].iter_mut().enumerate() {
        *byte = [0xec, 0x11][i % 2];
    }
    let parity = remainder(&data);
    let mut bits = data
        .into_iter()
        .chain(parity)
        .flat_map(|byte| (0..8).rev().map(move |bit| byte & (1 << bit) != 0));
    let mut grid = Grid::new();
    let mut right = SIZE - 1;
    let mut upward = true;
    while right > 0 {
        if right == 6 {
            right -= 1;
        }
        for i in 0..SIZE {
            let y = if upward { SIZE - 1 - i } else { i };
            for x in [right, right - 1] {
                if !grid.reserved[y][x] {
                    grid.dark[y][x] = bits.next().unwrap_or(false);
                }
            }
        }
        right = right.saturating_sub(2);
        upward = !upward;
    }
    let best = (0..8u8)
        .map(|mask| grid.masked(mask))
        .min_by_key(|masked| penalty(&masked.dark))?;
    Some(best.dark)
}

fn mask_applies(mask: u8, x: usize, y: usize) -> bool {
    match mask {
        0 => (x + y).is_multiple_of(2),
        1 => y.is_multiple_of(2),
        2 => x.is_multiple_of(3),
        3 => (x + y).is_multiple_of(3),
        4 => (y / 2 + x / 3).is_multiple_of(2),
        5 => (x * y).is_multiple_of(6),
        6 => ((x * y) % 2 + (x * y) % 3).is_multiple_of(2),
        _ => ((x + y) % 2 + (x * y) % 3).is_multiple_of(2),
    }
}

/// The 15 format bits for error level L and `mask`: BCH(15,5) remainder, masked with 0x5412.
fn format_bits(mask: u8) -> u16 {
    let data = (0b01 << 3) | u16::from(mask);
    let mut bits = data << 10;
    for shift in (0..5).rev() {
        if bits & (1 << (shift + 10)) != 0 {
            bits ^= 0x537 << shift;
        }
    }
    ((data << 10) | bits) ^ 0x5412
}

/// ISO/IEC 18004 mask evaluation: runs (N1), 2x2 blocks (N2), finder-like patterns (N3), balance (N4).
fn penalty(m: &Matrix) -> u32 {
    let mut score = 0;
    for transposed in [false, true] {
        let at = |line: usize, i: usize| if transposed { m[i][line] } else { m[line][i] };
        for line in 0..SIZE {
            let mut run = 1;
            for i in 1..=SIZE {
                if i < SIZE && at(line, i) == at(line, i - 1) {
                    run += 1;
                    continue;
                }
                if run >= 5 {
                    score += 3 + (run - 5);
                }
                run = 1;
            }
            for i in 0..=SIZE - 11 {
                for pattern in [0b10111010000u16, 0b00001011101] {
                    if (0..11).all(|k| at(line, i + k) == (pattern & (1 << (10 - k)) != 0)) {
                        score += 40;
                    }
                }
            }
        }
    }
    for y in 0..SIZE - 1 {
        for x in 0..SIZE - 1 {
            if m[y][x] == m[y][x + 1] && m[y][x] == m[y + 1][x] && m[y][x] == m[y + 1][x + 1] {
                score += 3;
            }
        }
    }
    let dark = m.iter().flatten().filter(|&&d| d).count();
    let total = SIZE * SIZE;
    score + 10 * (dark * 20).abs_diff(total * 10).div_euclid(total) as u32
}

struct Grid {
    dark: Matrix,
    reserved: Matrix,
}

impl Grid {
    fn new() -> Self {
        let mut grid = Self {
            dark: [[false; SIZE]; SIZE],
            reserved: [[false; SIZE]; SIZE],
        };
        for i in 0..SIZE {
            grid.set(6, i, i % 2 == 0);
            grid.set(i, 6, i % 2 == 0);
        }
        for (cx, cy) in [(3, 3), (SIZE - 4, 3), (3, SIZE - 4)] {
            for y in cy.saturating_sub(4)..=(cy + 4).min(SIZE - 1) {
                for x in cx.saturating_sub(4)..=(cx + 4).min(SIZE - 1) {
                    let distance = x.abs_diff(cx).max(y.abs_diff(cy));
                    grid.set(x, y, matches!(distance, 0..=1 | 3));
                }
            }
        }
        let center = SIZE - 7;
        for y in center - 2..=center + 2 {
            for x in center - 2..=center + 2 {
                grid.set(x, y, x.abs_diff(center).max(y.abs_diff(center)) != 1);
            }
        }
        grid.format(0);
        grid.set(8, SIZE - 8, true);
        grid
    }

    /// Copy with `mask` applied to the data modules and its format information written.
    fn masked(&self, mask: u8) -> Self {
        let mut grid = Self {
            dark: self.dark,
            reserved: self.reserved,
        };
        for y in 0..SIZE {
            for x in 0..SIZE {
                if !grid.reserved[y][x] && mask_applies(mask, x, y) {
                    grid.dark[y][x] ^= true;
                }
            }
        }
        grid.format(mask);
        grid
    }

    fn format(&mut self, mask: u8) {
        let bits = format_bits(mask);
        let bit = |i| bits & (1u16 << i) != 0;
        for i in 0..6 {
            self.set(8, i, bit(i));
        }
        self.set(8, 7, bit(6));
        self.set(8, 8, bit(7));
        self.set(7, 8, bit(8));
        for i in 9..15 {
            self.set(14 - i, 8, bit(i));
        }
        for i in 0..8 {
            self.set(SIZE - 1 - i, 8, bit(i));
        }
        for i in 8..15 {
            self.set(8, SIZE - 15 + i, bit(i));
        }
    }

    fn set(&mut self, x: usize, y: usize, dark: bool) {
        self.dark[y][x] = dark;
        self.reserved[y][x] = true;
    }
}

fn multiply(mut a: u8, mut b: u8) -> u8 {
    let mut product = 0;
    while b != 0 {
        if b & 1 != 0 {
            product ^= a;
        }
        // Reduce modulo the QR field polynomial x^8 + x^4 + x^3 + x^2 + 1.
        a = (a << 1) ^ if a & 0x80 == 0 { 0 } else { 0x1d };
        b >>= 1;
    }
    product
}

fn remainder(data: &[u8; DATA]) -> [u8; PARITY] {
    let mut divisor = [0; PARITY];
    divisor[PARITY - 1] = 1;
    let mut root = 1;
    for _ in 0..PARITY {
        for i in 0..PARITY {
            divisor[i] = multiply(divisor[i], root) ^ divisor.get(i + 1).copied().unwrap_or(0);
        }
        root = multiply(root, 2);
    }
    let mut remainder: [u8; PARITY] = [0; PARITY];
    for byte in data {
        let lead = byte ^ remainder[0];
        remainder.rotate_left(1);
        remainder[PARITY - 1] = 0;
        for (value, coefficient) in remainder.iter_mut().zip(divisor) {
            *value ^= multiply(coefficient, lead);
        }
    }
    remainder
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reads the 15 format bits back from both copies in the symbol.
    fn read_format(m: &Matrix) -> (u16, u16) {
        let mut first = 0;
        let mut second = 0;
        let spots = |i: usize| -> ((usize, usize), (usize, usize)) {
            let a = match i {
                0..=5 => (8, i),
                6 => (8, 7),
                7 => (8, 8),
                8 => (7, 8),
                _ => (14 - i, 8),
            };
            let b = if i < 8 {
                (SIZE - 1 - i, 8)
            } else {
                (8, SIZE - 15 + i)
            };
            (a, b)
        };
        for i in 0..15 {
            let ((ax, ay), (bx, by)) = spots(i);
            first |= u16::from(m[ay][ax]) << i;
            second |= u16::from(m[by][bx]) << i;
        }
        (first, second)
    }

    /// Unmasks the symbol and returns its 100 codewords in placement order.
    fn codewords(m: &Matrix, mask: u8) -> Vec<u8> {
        let reserved = Grid::new().reserved;
        let mut bits = Vec::new();
        let mut right = SIZE - 1;
        let mut upward = true;
        while right > 0 {
            if right == 6 {
                right -= 1;
            }
            for i in 0..SIZE {
                let y = if upward { SIZE - 1 - i } else { i };
                for x in [right, right - 1] {
                    if !reserved[y][x] {
                        bits.push(m[y][x] ^ mask_applies(mask, x, y));
                    }
                }
            }
            right = right.saturating_sub(2);
            upward = !upward;
        }
        bits.as_chunks::<8>()
            .0
            .iter()
            .map(|byte| {
                byte.iter()
                    .fold(0, |value, &bit| value << 1 | u8::from(bit))
            })
            .collect()
    }

    fn syndrome(codewords: &[u8], power: usize) -> u8 {
        let mut root = 1;
        for _ in 0..power {
            root = multiply(root, 2);
        }
        codewords
            .iter()
            .fold(0, |acc, &byte| multiply(acc, root) ^ byte)
    }

    #[test]
    fn format_bits_match_published_values() {
        assert_eq!(format_bits(0), 0x77c4);
        assert_eq!(format_bits(1), 0x72f3);
        assert_eq!(format_bits(6), 0x6c41);
        assert_eq!(format_bits(7), 0x6976);
    }

    #[test]
    fn symbols_carry_valid_format_codewords_and_text() {
        for len in [1, 20, 45, 62, 78] {
            let text: String = (0..len)
                .map(|i| char::from(b'a' + (i * 7 % 26) as u8))
                .collect();
            let m = encode(&text).unwrap();
            let (first, second) = read_format(&m);
            assert_eq!(first, second, "both format copies agree");
            let mask = (0..8).find(|&mask| format_bits(mask) == first).unwrap();
            let words = codewords(&m, mask);
            assert_eq!(words.len(), DATA + PARITY);
            for power in 0..PARITY {
                assert_eq!(syndrome(&words, power), 0, "length {len}, root {power}");
            }
            assert_eq!(words[0] >> 4, 0b0100, "byte mode");
            let size = usize::from(words[0] << 4 | words[1] >> 4);
            let decoded: Vec<u8> = (0..size)
                .map(|i| words[i + 1] << 4 | words[i + 2] >> 4)
                .collect();
            assert_eq!(decoded, text.as_bytes());
        }
    }

    #[test]
    fn the_chosen_mask_has_the_lowest_penalty() {
        let text = "http://192.168.10.77:65432/r/00112233445566778899aabbccddeeff/";
        let m = encode(text).unwrap();
        let mask = (0..8)
            .find(|&mask| format_bits(mask) == read_format(&m).0)
            .unwrap();
        let words = codewords(&m, mask);
        let mut grid = Grid::new();
        let mut index = 0;
        let mut right = SIZE - 1;
        let mut upward = true;
        while right > 0 {
            if right == 6 {
                right -= 1;
            }
            for i in 0..SIZE {
                let y = if upward { SIZE - 1 - i } else { i };
                for x in [right, right - 1] {
                    if !grid.reserved[y][x] {
                        // The 7 remainder bits after the last codeword stay light.
                        grid.dark[y][x] = words
                            .get(index / 8)
                            .is_some_and(|word| word & (0x80 >> (index % 8)) != 0);
                        index += 1;
                    }
                }
            }
            right = right.saturating_sub(2);
            upward = !upward;
        }
        let chosen = penalty(&m);
        for other in 0..8 {
            assert!(chosen <= penalty(&grid.masked(other).dark), "mask {other}");
        }
    }
}
