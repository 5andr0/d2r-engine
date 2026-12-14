// BitKnit2 decoder: a safe Rust port of pybg3 `rans.h`.
//
// pybg3
//
// Copyright (C) 2024 Mackenzie Straight.
//
// Permission is hereby granted, free of charge, to any person obtaining a copy
// of this software and associated documentation files (the "Software"), to deal
// in the Software without restriction, including without limitation the rights
// to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
// copies of the Software, and to permit persons to whom the Software is
// furnished to do so, subject to the following conditions:
//
// The above copyright notice and this permission notice shall be included in
// all copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
// AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
// OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
// SOFTWARE.

//! BitKnit2 decoder for compressed Granny (GR2) sections and relocation tables.
//!
//! This is a direct, safe Rust port of `rans.h` from
//! [pybg3](https://github.com/eiz/pybg3) by Mackenzie Straight (MIT, pinned
//! `3b02e59bb4484c27e49e51ee9d83e8a9d09df4ed`:
//! <https://github.com/eiz/pybg3/blob/3b02e59bb4484c27e49e51ee9d83e8a9d09df4ed/src/rans.h>).
//! The vendored copy (with MSVC force-inline/unreachable equivalents) was last
//! changed in `117f3e4c6` and removed on 2026-12-09 after the parity run; it stays in git
//! history. The MIT notice above and `codec/PYBG3-LICENSE` retain its copyright.
//! The C++ header's references
//! still describe the format:
//! <https://github.com/eiz/libbg3/blob/main/docs/bitknit2.txt>,
//! <https://fgiesen.wordpress.com/2015/12/21/rans-in-practice/>,
//! <https://fgiesen.wordpress.com/2016/03/07/repeated-match-offsets-in-bitknit/>,
//! <https://fgiesen.wordpress.com/2023/05/06/a-very-brief-bitknit-retrospective/>.
//!
//! The decoder writes the output in the same order as the C++ code, so even a
//! failing stream leaves the same prefix in the output buffer. Notes on the
//! places where the port must match C++ integer semantics exactly:
//!
//! * The C++ picks a model with `size_t(output_pointer) % 4`. Granny output
//!   buffers come from the heap (16-byte aligned on Windows x64), so this is the
//!   output position modulo 4; the port uses `pos & 3`. An oracle comparison
//!   must hand the C++ an output buffer aligned to 4 bytes.
//! * Model adaptation averages in `u32` with wrapping subtraction and keeps the
//!   low 16 bits (`sums[i] += (sum - sums[i]) / 2`).
//! * The LRU rotate mask `(16 << (index * 4)) - 1` is `0xFFFF_FFFF` for index 7.
//! * The second rANS state of a quantum is masked with `(1 << (16 + split)) - 1`
//!   computed in 32 bits.

use std::fmt;

/// First word of every BitKnit2 stream (`LIBBG3_BITKNIT2_MAGIC`).
pub const MAGIC: u16 = 0x75B1;
/// Size limit of the former C ABI wrapper for both input and output.
pub const MAX_LEN: usize = 128 * 1024 * 1024;

const FREQUENCY_BITS: u32 = 15;
const TOTAL_SUM: usize = 1 << FREQUENCY_BITS;
const LOOKUP_BITS: u32 = 10;
const LOOKUP_SHIFT: u32 = FREQUENCY_BITS - LOOKUP_BITS;
const ADAPTATION_INTERVAL: usize = 1024;
const MAX_VOCAB: usize = 300;
const REFILL_THRESHOLD: u32 = 1 << 16;
const QUANTUM: usize = 0x10000;

/// Why a BitKnit2 stream was rejected. The C++ codec reported all of these as
/// one failure status; the variants only add diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// Odd input length, empty output or a size above [`MAX_LEN`]
    /// (the wrapper's preconditions; only [`decode`] checks them).
    Unsupported,
    /// The stream does not start with [`MAGIC`].
    BadMagic,
    /// The stream ended before the output was complete
    /// ("unexpected end of bitstream").
    UnexpectedEnd,
    /// The two rANS states did not return to their initial value at the end of
    /// a quantum ("rANS stream corrupted").
    StreamCorrupted,
    /// A match points before the start of the output ("invalid copy offset").
    InvalidCopyOffset,
    /// A match runs past the end of the output ("invalid copy length").
    InvalidCopyLength,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Error::Unsupported => "unsupported BitKnit2 stream size",
            Error::BadMagic => "missing BitKnit2 magic",
            Error::UnexpectedEnd => "unexpected end of bitstream",
            Error::StreamCorrupted => "rANS stream corrupted",
            Error::InvalidCopyOffset => "invalid copy offset",
            Error::InvalidCopyLength => "invalid copy length",
        })
    }
}

impl std::error::Error for Error {}

/// Decodes `input` into a new buffer of `expected` bytes.
///
/// Applies the preconditions of the former `d2r_bitknit_decode` C ABI: the
/// input length is even, `expected` is not zero and both are at most
/// [`MAX_LEN`].
pub fn decode(input: &[u8], expected: usize) -> Result<Vec<u8>, Error> {
    if expected == 0 || input.len() % 2 != 0 || input.len() > MAX_LEN || expected > MAX_LEN {
        return Err(Error::Unsupported);
    }
    let mut output = vec![0u8; expected];
    decode_into(input, &mut output)?;
    Ok(output)
}

/// Decodes `input` until `output` is full (pybg3 `bitknit2_state::decode`).
///
/// The input is read as little-endian 16-bit words; a trailing odd byte is
/// ignored, as in C++. On error, `output` holds the bytes decoded so far.
pub fn decode_into(input: &[u8], output: &mut [u8]) -> Result<(), Error> {
    let mut decoder = Box::new(Decoder::new(input));
    decoder.decode(output)
}

/// The decoder's word stream (pybg3 `bounded_stack<uint16_t>` used for reading).
struct Words<'a> {
    bytes: &'a [u8],
    cur: usize,
    end: usize,
}

impl Words<'_> {
    #[inline(always)]
    fn word(&self, index: usize) -> u16 {
        u16::from_le_bytes([self.bytes[2 * index], self.bytes[2 * index + 1]])
    }

    #[inline(always)]
    fn pop(&mut self) -> Result<u16, Error> {
        if self.cur == self.end {
            return Err(Error::UnexpectedEnd);
        }
        let word = self.word(self.cur);
        self.cur += 1;
        Ok(word)
    }
}

/// pybg3 `deferred_adaptive_model<uint16_t, 1024, V, NMin, 15, 10>` with its
/// `frequency_table`. The arrays are sized for the largest vocabulary (300).
#[derive(Clone)]
struct Model {
    vocab: usize,
    frequency_incr: u16,
    last_frequency_incr: u16,
    adaptation_counter: usize,
    /// `sums[i]` is the summed frequency of symbols below `i`; `sums[vocab]`
    /// stays `1 << 15`.
    sums: [u16; MAX_VOCAB + 1],
    lookup: [u16; 1 << LOOKUP_BITS],
    frequency_accumulator: [u16; MAX_VOCAB],
}

impl Model {
    fn new(vocab: usize, min_probable: usize) -> Self {
        debug_assert!(vocab <= MAX_VOCAB && min_probable < vocab);
        let equiprobable = vocab - min_probable;
        let frequency_incr = (TOTAL_SUM - vocab) / ADAPTATION_INTERVAL;
        let last_frequency_incr = 1 + TOTAL_SUM - vocab - frequency_incr * ADAPTATION_INTERVAL;
        let mut model = Model {
            vocab,
            frequency_incr: frequency_incr as u16,
            last_frequency_incr: last_frequency_incr as u16,
            adaptation_counter: 0,
            sums: [0; MAX_VOCAB + 1],
            lookup: [0; 1 << LOOKUP_BITS],
            frequency_accumulator: [0; MAX_VOCAB],
        };
        for i in 0..equiprobable {
            model.sums[i] = ((TOTAL_SUM - min_probable) * i / equiprobable) as u16;
        }
        for i in equiprobable..=vocab {
            model.sums[i] = (TOTAL_SUM - vocab + i) as u16;
        }
        for accumulator in &mut model.frequency_accumulator[..vocab] {
            *accumulator = 1;
        }
        model.finish_update();
        model
    }

    fn finish_update(&mut self) {
        let (mut code, mut sym, mut next) = (0usize, 0usize, self.sums[1] as usize);
        while code < TOTAL_SUM {
            if code < next {
                self.lookup[code >> LOOKUP_SHIFT] = sym as u16;
                code += 1 << LOOKUP_SHIFT;
            } else {
                sym += 1;
                next = self.sums[sym + 1] as usize;
            }
        }
    }

    #[inline(always)]
    fn find_symbol(&self, code: usize) -> usize {
        let mut sym = self.lookup[code >> LOOKUP_SHIFT] as usize;
        while code >= self.sums[sym + 1] as usize {
            sym += 1;
        }
        sym
    }

    #[inline(always)]
    fn observe_symbol(&mut self, symbol: usize) {
        let accumulator = &mut self.frequency_accumulator[symbol];
        *accumulator = accumulator.wrapping_add(self.frequency_incr);
        self.adaptation_counter = (self.adaptation_counter + 1) % ADAPTATION_INTERVAL;
        if self.adaptation_counter == 0 {
            let accumulator = &mut self.frequency_accumulator[symbol];
            *accumulator = accumulator.wrapping_add(self.last_frequency_incr);
            // Same arithmetic as C++: u32 sum, wrapping difference, unsigned halving,
            // truncation back to the u16 table entry.
            let mut sum: u32 = 0;
            for i in 1..=self.vocab {
                sum = sum.wrapping_add(self.frequency_accumulator[i - 1] as u32);
                let old = self.sums[i] as u32;
                self.sums[i] = old.wrapping_add(sum.wrapping_sub(old) / 2) as u16;
                self.frequency_accumulator[i - 1] = 1;
            }
            self.finish_update();
        }
    }
}

/// pybg3 `register_lru_cache<uint32_t>`: eight copy offsets with a 4-bit
/// slot permutation in one register.
struct LruCache {
    entries: [u32; 8],
    entry_order: u32,
}

impl LruCache {
    fn new() -> Self {
        LruCache {
            entries: [1; 8],
            entry_order: 0x7654_3210,
        }
    }

    #[inline(always)]
    fn insert(&mut self, value: u32) {
        let order = self.entry_order;
        self.entries[(order >> 28) as usize] = self.entries[((order >> 24) & 15) as usize];
        self.entries[((order >> 24) & 15) as usize] = value;
    }

    #[inline(always)]
    fn hit(&mut self, index: u32) -> u32 {
        let shift = index * 4;
        let slot = (self.entry_order >> shift) & 15;
        // (16 << 28) - 1 wraps to 0xFFFF_FFFF in the C++ code.
        let rotate_mask = ((16u64 << shift) - 1) as u32;
        let rotated_order = ((self.entry_order << 4) | slot) & rotate_mask;
        self.entry_order = (self.entry_order & !rotate_mask) | rotated_order;
        self.entries[slot as usize]
    }
}

/// The two interleaved rANS states of a quantum; `[0]` is the next to read.
type States = [u32; 2];

struct Decoder<'a> {
    src: Words<'a>,
    command_word_models: [Model; 4],
    cache_reference_models: [Model; 4],
    copy_offset_model: Model,
    copy_offset_cache: LruCache,
    delta_offset: usize,
}

impl<'a> Decoder<'a> {
    fn new(input: &'a [u8]) -> Self {
        let command = Model::new(300, 36);
        let cache_reference = Model::new(40, 0);
        Decoder {
            src: Words {
                bytes: input,
                cur: 0,
                end: input.len() / 2,
            },
            command_word_models: [command.clone(), command.clone(), command.clone(), command],
            cache_reference_models: [
                cache_reference.clone(),
                cache_reference.clone(),
                cache_reference.clone(),
                cache_reference,
            ],
            copy_offset_model: Model::new(21, 0),
            copy_offset_cache: LruCache::new(),
            delta_offset: 1,
        }
    }

    fn decode(&mut self, dst: &mut [u8]) -> Result<(), Error> {
        if self.src.cur == self.src.end || self.src.word(self.src.cur) != MAGIC {
            return Err(Error::BadMagic);
        }
        self.src.cur += 1;
        let mut pos = 0usize;
        while pos < dst.len() {
            if self.src.cur == self.src.end {
                return Err(Error::UnexpectedEnd);
            }
            self.decode_quantum(dst, &mut pos)?;
        }
        Ok(())
    }

    fn decode_quantum(&mut self, dst: &mut [u8], pos: &mut usize) -> Result<(), Error> {
        let quantum_end = dst.len().min((*pos & !(QUANTUM - 1)) + QUANTUM);
        // A NUL word at the start of the quantum stores the bytes uncompressed.
        if self.src.word(self.src.cur) == 0 {
            self.src.cur += 1;
            let copy_len = ((self.src.end - self.src.cur) * 2).min(quantum_end - *pos);
            let from = self.src.cur * 2;
            dst[*pos..*pos + copy_len].copy_from_slice(&self.src.bytes[from..from + copy_len]);
            *pos += copy_len;
            self.src.cur += copy_len / 2;
            return Ok(());
        }
        let mut states = self.decode_initial_state()?;
        if *pos == 0 {
            dst[0] = self.pop_bits(8, &mut states)? as u8;
            *pos = 1;
        }
        let mut cur = *pos;
        while cur < quantum_end {
            let model_index = cur & 3;
            let command = self.pop_command(model_index, &mut states)?;
            if command >= 256 {
                self.decode_copy(command, &mut states, dst, &mut cur)?;
            } else {
                dst[cur] = (command as u8).wrapping_add(dst[cur - self.delta_offset]);
                cur += 1;
            }
        }
        *pos = cur;
        if states[0] != REFILL_THRESHOLD || states[1] != REFILL_THRESHOLD {
            return Err(Error::StreamCorrupted);
        }
        Ok(())
    }

    fn decode_copy(
        &mut self,
        command: u32,
        states: &mut States,
        dst: &mut [u8],
        cur: &mut usize,
    ) -> Result<(), Error> {
        let model_index = *cur & 3;
        let copy_length = if command < 288 {
            // Minimum match length 2, so this form covers 2..=33.
            command - 254
        } else {
            let copy_length_length = command - 287;
            let copy_length_bits = self.pop_bits(copy_length_length, states)?;
            (1 << copy_length_length) + copy_length_bits + 32
        };
        let cache_ref = self.pop_cache_reference(model_index, states)?;
        let copy_offset = if cache_ref < 8 {
            self.copy_offset_cache.hit(cache_ref)
        } else {
            let copy_offset_length = self.pop_copy_offset_length(states)?;
            let mut copy_offset_bits = self.pop_bits(copy_offset_length % 16, states)?;
            if copy_offset_length >= 16 {
                copy_offset_bits = (copy_offset_bits << 16) | self.src.pop()? as u32;
            }
            // 32 << 0 == 32, so offsets below 32 are biased by -32: cache_ref 8 with
            // length 0 is offset 1.
            let copy_offset = (32u32 << copy_offset_length)
                .wrapping_add(copy_offset_bits << 5)
                .wrapping_sub(32)
                .wrapping_add(cache_ref - 7);
            self.copy_offset_cache.insert(copy_offset);
            copy_offset
        };
        let copy_offset = copy_offset as usize;
        let copy_length = copy_length as usize;
        if copy_offset > *cur {
            return Err(Error::InvalidCopyOffset);
        }
        if copy_length > dst.len() - *cur {
            return Err(Error::InvalidCopyLength);
        }
        self.delta_offset = copy_offset;
        // Byte by byte: matches may overlap their own output.
        for _ in 0..copy_length {
            dst[*cur] = dst[*cur - copy_offset];
            *cur += 1;
        }
        Ok(())
    }

    /// pybg3 `rans_state<uint32_t>::maybe_refill`.
    #[inline(always)]
    fn refill(&mut self, bits: &mut u32) -> Result<(), Error> {
        if *bits < REFILL_THRESHOLD {
            *bits = (*bits << 16) | self.src.pop()? as u32;
        }
        Ok(())
    }

    /// pybg3 `rans_state<uint32_t>::pop_bits` on one state.
    #[inline(always)]
    fn state_pop_bits(&mut self, bits: &mut u32, nbits: u32) -> Result<u32, Error> {
        let sym = *bits & ((1u32 << nbits) - 1);
        *bits >>= nbits;
        self.refill(bits)?;
        Ok(sym)
    }

    /// `bitknit2_state::pop_bits`: read from the first state, then swap.
    #[inline(always)]
    fn pop_bits(&mut self, nbits: u32, states: &mut States) -> Result<u32, Error> {
        let mut bits = states[0];
        let result = self.state_pop_bits(&mut bits, nbits)?;
        *states = [states[1], bits];
        Ok(result)
    }

    #[inline(always)]
    fn pop_command(&mut self, index: usize, states: &mut States) -> Result<u32, Error> {
        let (sym, bits) = pop_cdf(&self.command_word_models[index], states[0]);
        self.command_word_models[index].observe_symbol(sym);
        self.finish_pop(sym, bits, states)
    }

    #[inline(always)]
    fn pop_cache_reference(&mut self, index: usize, states: &mut States) -> Result<u32, Error> {
        let (sym, bits) = pop_cdf(&self.cache_reference_models[index], states[0]);
        self.cache_reference_models[index].observe_symbol(sym);
        self.finish_pop(sym, bits, states)
    }

    #[inline(always)]
    fn pop_copy_offset_length(&mut self, states: &mut States) -> Result<u32, Error> {
        let (sym, bits) = pop_cdf(&self.copy_offset_model, states[0]);
        self.copy_offset_model.observe_symbol(sym);
        self.finish_pop(sym, bits, states)
    }

    /// Refill the state that produced `sym`, then swap the states
    /// (`bitknit2_state::pop_model`).
    #[inline(always)]
    fn finish_pop(&mut self, sym: usize, mut bits: u32, states: &mut States) -> Result<u32, Error> {
        self.refill(&mut bits)?;
        *states = [states[1], bits];
        Ok(sym as u32)
    }

    /// Unpacks the two rANS states stored in three words at the start of a
    /// quantum ("tying the knot").
    fn decode_initial_state(&mut self) -> Result<States, Error> {
        let init_0 = self.src.pop()? as u32;
        let init_1 = self.src.pop()? as u32;
        let mut merged = (init_0 << 16) | init_1;
        // The index of the highest set bit in the second state.
        let split_point = self.state_pop_bits(&mut merged, 4)?;
        let mut state1 = merged >> split_point;
        self.refill(&mut state1)?;
        // High bits from the merged state, low bits from the stream.
        let mut state2 = (merged << 16) | self.src.pop()? as u32;
        // Mask off the high bits that went to the first state, then set the top bit.
        state2 &= (1u32 << (16 + split_point)).wrapping_sub(1);
        state2 |= 1u32 << (16 + split_point);
        Ok([state1, state2])
    }
}

/// The table lookup half of pybg3 `rans_state::pop_cdf`, before the refill.
#[inline(always)]
fn pop_cdf(model: &Model, bits: u32) -> (usize, u32) {
    let code = (bits & ((1u32 << FREQUENCY_BITS) - 1)) as usize;
    let sym = model.find_symbol(code);
    let sum_below = model.sums[sym];
    let frequency = model.sums[sym + 1].wrapping_sub(sum_below) as u32;
    let bits = (bits >> FREQUENCY_BITS)
        .wrapping_mul(frequency)
        .wrapping_add(code as u32)
        .wrapping_sub(sum_below as u32);
    (sym, bits)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(words: &[u16]) -> Vec<u8> {
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    #[test]
    fn model_constants_match_rans_h() {
        let command = Model::new(300, 36);
        assert_eq!((command.frequency_incr, command.last_frequency_incr), (31, 725));
        assert_eq!(command.sums[264], 32732);
        assert_eq!(command.sums[300], 32768);
        assert_eq!(command.sums[1], 32732 / 264);
        let cache = Model::new(40, 0);
        assert_eq!((cache.frequency_incr, cache.last_frequency_incr), (31, 985));
        let offset = Model::new(21, 0);
        assert_eq!((offset.frequency_incr, offset.last_frequency_incr), (31, 1004));
        assert_eq!(offset.sums[21], 32768);
    }

    #[test]
    fn adaptation_keeps_total_and_order() {
        let mut model = Model::new(300, 36);
        for i in 0..ADAPTATION_INTERVAL * 5 {
            model.observe_symbol((i * 7) % 3);
        }
        assert_eq!(model.sums[300], 32768);
        assert!(model.sums[..=300].windows(2).all(|w| w[0] < w[1]));
        for code in [0usize, 1, 100, 5000, 32767] {
            let sym = model.find_symbol(code);
            assert!(model.sums[sym] as usize <= code && code < model.sums[sym + 1] as usize);
        }
    }

    #[test]
    fn lru_hit_index_seven_rotates_all_slots() {
        let mut cache = LruCache::new();
        cache.entries = [10, 11, 12, 13, 14, 15, 16, 17];
        assert_eq!(cache.hit(7), 17);
        assert_eq!(cache.entry_order, 0x6543_2107);
        assert_eq!(cache.hit(0), 17);
        assert_eq!(cache.entry_order, 0x6543_2107);
        // Order 0x6543_2107: the oldest slot (6) takes slot 5's value, slot 5 the new one.
        cache.insert(99);
        assert_eq!(cache.entries[6], 15);
        assert_eq!(cache.entries[5], 99);
    }

    #[test]
    fn raw_quanta_copy_words() {
        let input = words(&[MAGIC, 0, 0x2211, 0x4433]);
        assert_eq!(decode(&input, 4).unwrap(), [0x11, 0x22, 0x33, 0x44]);
        // An odd output length takes one byte of the last word.
        assert_eq!(decode(&input, 3).unwrap(), [0x11, 0x22, 0x33]);
        // A raw quantum stops at the 64 KiB boundary; the next quantum continues.
        let mut stream = vec![MAGIC, 0];
        stream.extend(std::iter::repeat_n(0x0101, QUANTUM / 2));
        stream.extend([0, 0x0302]);
        let out = decode(&words(&stream), QUANTUM + 2).unwrap();
        assert!(out[..QUANTUM].iter().all(|&b| b == 1));
        assert_eq!(out[QUANTUM..], [2, 3]);
    }

    #[test]
    fn rejects_like_the_wrapper() {
        assert_eq!(decode(&[], 1), Err(Error::BadMagic));
        assert_eq!(decode(&words(&[0x1234]), 1), Err(Error::BadMagic));
        assert_eq!(decode(&words(&[MAGIC]), 1), Err(Error::UnexpectedEnd));
        assert_eq!(decode(&words(&[MAGIC]), 0), Err(Error::Unsupported));
        assert_eq!(decode(&[0xB1, 0x75, 0], 1), Err(Error::Unsupported));
        // Raw quantum shorter than the output: decoded prefix, then end of stream.
        let mut out = [0u8; 6];
        assert_eq!(
            decode_into(&words(&[MAGIC, 0, 0x0201]), &mut out),
            Err(Error::UnexpectedEnd)
        );
        assert_eq!(out, [1, 2, 0, 0, 0, 0]);
        // A rANS quantum whose initial state needs more words than remain.
        assert_eq!(decode(&words(&[MAGIC, 0x8000]), 4), Err(Error::UnexpectedEnd));
    }
}
