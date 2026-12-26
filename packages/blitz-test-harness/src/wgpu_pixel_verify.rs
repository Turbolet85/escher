//! Deterministic headless WGPU pixel digesting, exact versus bounded cross-adapter comparison,
//! and pre-flight DPR-scaled readback layout bounds.
//!
//! All verification is pure, deterministic, panic-free, and programmatic: zero process environment
//! variables are read, zero logging subscribers are installed, zero new external crates are
//! required, and every `Debug` and `Display` representation omits raw RGBA pixel bytes.

use std::error::Error;
use std::fmt;

use crate::headless_wgpu::{AdapterSummary, BackendKind};
use crate::offscreen_wgpu::{
    BYTES_PER_PIXEL, OffscreenLayout, OffscreenReadbackError, OffscreenTargetOptions,
    compute_offscreen_layout,
};
use crate::screenshot::Raster;

/// Domain-separation prefix hashed before dimensions and RGBA8 bytes in [`raster_pixel_digest`].
const RASTER_DIGEST_PREFIX: &[u8] = b"escher-rgba8-v1\0";

/// Lowercase hexadecimal digits used when formatting [`PixelDigest`].
const HEX_LOWER: &[u8; 16] = b"0123456789abcdef";

/// FIPS 180-4 SHA-256 initial hash state.
const SHA256_H0: [u32; 8] = [
    0x6a09_e667,
    0xbb67_ae85,
    0x3c6e_f372,
    0xa54f_f53a,
    0x510e_527f,
    0x9b05_688c,
    0x1f83_d9ab,
    0x5be0_cd19,
];

/// FIPS 180-4 SHA-256 round constants.
#[rustfmt::skip]
const SHA256_K: [u32; 64] = [
    0x428a_2f98, 0x7137_4491, 0xb5c0_fbcf, 0xe9b5_dba5,
    0x3956_c25b, 0x59f1_11f1, 0x923f_82a4, 0xab1c_5ed5,
    0xd807_aa98, 0x1283_5b01, 0x2431_85be, 0x550c_7dc3,
    0x72be_5d74, 0x80de_b1fe, 0x9bdc_06a7, 0xc19b_f174,
    0xe49b_69c1, 0xefbe_4786, 0x0fc1_9dc6, 0x240c_a1cc,
    0x2de9_2c6f, 0x4a74_84aa, 0x5cb0_a9dc, 0x76f9_88da,
    0x983e_5152, 0xa831_c66d, 0xb003_27c8, 0xbf59_7fc7,
    0xc6e0_0bf3, 0xd5a7_9147, 0x06ca_6351, 0x1429_2967,
    0x27b7_0a85, 0x2e1b_2138, 0x4d2c_6dfc, 0x5338_0d13,
    0x650a_7354, 0x766a_0abb, 0x81c2_c92e, 0x9272_2c85,
    0xa2bf_e8a1, 0xa81a_664b, 0xc24b_8b70, 0xc76c_51a3,
    0xd192_e819, 0xd699_0624, 0xf40e_3585, 0x106a_a070,
    0x19a4_c116, 0x1e37_6c08, 0x2748_774c, 0x34b0_bcb5,
    0x391c_0cb3, 0x4ed8_aa4a, 0x5b9c_ca4f, 0x682e_6ff3,
    0x748f_82ee, 0x78a5_636f, 0x84c8_7814, 0x8cc7_0208,
    0x90be_fffa, 0xa450_6ceb, 0xbef9_a3f7, 0xc671_78f2,
];

fn sha256_block_words(block: &[u8; 64]) -> [u32; 64] {
    let mut w = [0u32; 64];
    for (slot, chunk) in w[..16].iter_mut().zip(block.as_chunks::<4>().0) {
        *slot = u32::from_be_bytes(*chunk);
    }
    for i in 16..64 {
        let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
        let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16]
            .wrapping_add(s0)
            .wrapping_add(w[i - 7])
            .wrapping_add(s1);
    }
    w
}

fn sha256_compress(state: &mut [u32; 8], block: &[u8; 64]) {
    let w = sha256_block_words(block);
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;

    for i in 0..64 {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ ((!e) & g);
        let temp1 = h
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(SHA256_K[i])
            .wrapping_add(w[i]);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let temp2 = s0.wrapping_add(maj);

        h = g;
        g = f;
        f = e;
        e = d.wrapping_add(temp1);
        d = c;
        c = b;
        b = a;
        a = temp1.wrapping_add(temp2);
    }

    state[0] = state[0].wrapping_add(a);
    state[1] = state[1].wrapping_add(b);
    state[2] = state[2].wrapping_add(c);
    state[3] = state[3].wrapping_add(d);
    state[4] = state[4].wrapping_add(e);
    state[5] = state[5].wrapping_add(f);
    state[6] = state[6].wrapping_add(g);
    state[7] = state[7].wrapping_add(h);
}

struct Sha256Hasher {
    state: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_bytes: u64,
}

impl Sha256Hasher {
    const fn new() -> Self {
        Self {
            state: SHA256_H0,
            buf: [0u8; 64],
            buf_len: 0,
            total_bytes: 0,
        }
    }

    fn update(&mut self, mut input: &[u8]) {
        self.total_bytes = self.total_bytes.wrapping_add(input.len() as u64);

        if self.buf_len != 0 {
            let need = 64 - self.buf_len;
            let take = need.min(input.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&input[..take]);
            self.buf_len += take;
            input = &input[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                sha256_compress(&mut self.state, &block);
                self.buf_len = 0;
            }
        }

        let (blocks, remainder) = input.as_chunks::<64>();
        for block in blocks {
            sha256_compress(&mut self.state, block);
        }

        if !remainder.is_empty() {
            self.buf[..remainder.len()].copy_from_slice(remainder);
            self.buf_len = remainder.len();
        }
    }

    fn finalize(mut self) -> [u8; 32] {
        let bit_len = u128::from(self.total_bytes).wrapping_mul(8) as u64;

        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;

        if self.buf_len > 56 {
            self.buf[self.buf_len..64].fill(0);
            let block = self.buf;
            sha256_compress(&mut self.state, &block);
            self.buf = [0u8; 64];
            self.buf_len = 0;
        }

        self.buf[self.buf_len..56].fill(0);
        self.buf[56..64].copy_from_slice(&bit_len.to_be_bytes());
        let final_block = self.buf;
        sha256_compress(&mut self.state, &final_block);

        let mut out = [0u8; 32];
        for (i, word) in self.state.iter().enumerate() {
            let off = i * 4;
            out[off..off + 4].copy_from_slice(&word.to_be_bytes());
        }
        out
    }
}

/// Computes the FIPS 180-4 SHA-256 digest of `data` using pure fixed-width arithmetic.
pub fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256Hasher::new();
    hasher.update(data);
    hasher.finalize()
}

const fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Cryptographic 256-bit SHA-256 digest of a canonical domain-separated RGBA8 raster frame.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PixelDigest([u8; 32]);

impl PixelDigest {
    /// Wraps a raw 32-byte SHA-256 digest.
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// Returns the underlying 32-byte SHA-256 digest.
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Formats this digest as 64 lowercase ASCII hexadecimal characters.
    pub fn to_hex(&self) -> String {
        let mut out = String::with_capacity(64);
        for &byte in &self.0 {
            out.push(char::from(HEX_LOWER[usize::from(byte >> 4)]));
            out.push(char::from(HEX_LOWER[usize::from(byte & 0x0f)]));
        }
        out
    }

    /// Parses a 64-character ASCII hexadecimal string into a [`PixelDigest`].
    pub fn from_hex(hex: &str) -> Result<Self, PixelVerifyError> {
        let raw = hex.as_bytes();
        if raw.len() != 64 {
            return Err(PixelVerifyError::InvalidDigestHex);
        }
        let mut bytes = [0u8; 32];
        for (slot, &[hi_byte, lo_byte]) in bytes.iter_mut().zip(raw.as_chunks::<2>().0) {
            let (Some(hi), Some(lo)) = (hex_nibble(hi_byte), hex_nibble(lo_byte)) else {
                return Err(PixelVerifyError::InvalidDigestHex);
            };
            *slot = (hi << 4) | lo;
        }
        Ok(Self(bytes))
    }
}

impl fmt::Display for PixelDigest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for &byte in &self.0 {
            let pair = [
                HEX_LOWER[usize::from(byte >> 4)],
                HEX_LOWER[usize::from(byte & 0x0f)],
            ];
            if let Ok(text) = std::str::from_utf8(&pair) {
                f.write_str(text)?;
            }
        }
        Ok(())
    }
}

impl fmt::Debug for PixelDigest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PixelDigest(\"")?;
        fmt::Display::fmt(self, f)?;
        f.write_str("\")")
    }
}

/// Closed, host-sterile error type returned by deterministic pixel digesting and comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PixelVerifyError {
    /// Raster width or height was zero.
    EmptyRaster,
    /// Raster byte buffer length did not match `width * height * 4`.
    MalformedRaster,
    /// Two compared rasters had different dimensions.
    DimensionMismatch,
    /// Tolerance parameters were non-finite or outside documented bounds.
    InvalidTolerance,
    /// Digest hex string was not 64 valid ASCII hexadecimal characters.
    InvalidDigestHex,
}

impl PixelVerifyError {
    /// Returns the stable kebab-case identifier for this error variant.
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::EmptyRaster => "empty-raster",
            Self::MalformedRaster => "malformed-raster",
            Self::DimensionMismatch => "dimension-mismatch",
            Self::InvalidTolerance => "invalid-tolerance",
            Self::InvalidDigestHex => "invalid-digest-hex",
        }
    }

    /// Returns a fixed, host-sterile explanation of the error variant.
    pub const fn meaning(&self) -> &'static str {
        match self {
            Self::EmptyRaster => "raster dimensions must be non-zero for pixel verification",
            Self::MalformedRaster => {
                "raster byte buffer length does not match tightly packed RGBA8 dimensions"
            }
            Self::DimensionMismatch => "compared rasters do not share identical width and height",
            Self::InvalidTolerance => {
                "pixel comparison tolerance bounds must be finite and within valid ranges"
            }
            Self::InvalidDigestHex => {
                "pixel digest hex input must contain exactly 64 hexadecimal characters"
            }
        }
    }

    /// Returns a fixed, host-sterile remediation hint for the error variant.
    pub const fn remedy(&self) -> &'static str {
        match self {
            Self::EmptyRaster => "provide a raster with positive width and positive height",
            Self::MalformedRaster => {
                "ensure the RGBA8 buffer contains exactly width * height * 4 bytes"
            }
            Self::DimensionMismatch => {
                "render both reference and actual frames at the same physical pixel size"
            }
            Self::InvalidTolerance => {
                "keep mismatched pixel ratio in 0.0..=1.0 and max RMSE in 0.0..=255.0"
            }
            Self::InvalidDigestHex => {
                "supply a 64-character ASCII hex SHA-256 digest from PixelDigest::to_hex"
            }
        }
    }
}

impl fmt::Display for PixelVerifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}. {}", self.meaning(), self.remedy())
    }
}

impl Error for PixelVerifyError {}

/// Explicit verification discipline separating pinned exact equality from bounded cross-adapter
/// tolerance comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PixelComparisonMode {
    /// Bit-identical RGBA8 pixel and SHA-256 digest equality on a pinned software adapter.
    PinnedExact,
    /// Bounded channel-diff, mismatched-pixel-ratio, and RMSE tolerance across OSes or adapters.
    BoundedTolerance,
}

impl PixelComparisonMode {
    /// Returns the stable kebab-case identifier for this comparison mode.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PinnedExact => "pinned-exact",
            Self::BoundedTolerance => "bounded-tolerance",
        }
    }
}

impl fmt::Display for PixelComparisonMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Bounded numeric thresholds governing [`PixelComparisonMode::BoundedTolerance`] comparisons.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PixelTolerance {
    /// Maximum allowed absolute difference in any RGBA8 channel (`0..=255`).
    pub max_channel_diff: u8,
    /// Maximum allowed fraction of pixels with any differing channel (`0.0..=1.0`).
    pub max_mismatched_pixel_ratio: f64,
    /// Maximum allowed root-mean-square error across all RGBA8 channels (`0.0..=255.0`).
    pub max_rmse: f64,
}

impl PixelTolerance {
    /// Zero-tolerance configuration requiring bit-identical pixels.
    pub const fn exact() -> Self {
        Self {
            max_channel_diff: 0,
            max_mismatched_pixel_ratio: 0.0,
            max_rmse: 0.0,
        }
    }

    /// Conservative default tolerance for cross-OS or hardware-versus-software GPU comparisons.
    ///
    /// Permits small per-channel rasterization/UNORM rounding variance (`<= 4` LSB and `RMSE <= 2.0`)
    /// while rejecting structural rendering regressions.
    pub const fn cross_adapter_default() -> Self {
        Self {
            max_channel_diff: 4,
            max_mismatched_pixel_ratio: 1.0,
            max_rmse: 2.0,
        }
    }

    /// Validates that ratio and RMSE bounds are finite and within their documented ranges.
    pub fn validate(&self) -> Result<(), PixelVerifyError> {
        let ratio_ok = self.max_mismatched_pixel_ratio.is_finite()
            && (0.0..=1.0).contains(&self.max_mismatched_pixel_ratio);
        let rmse_ok = self.max_rmse.is_finite() && (0.0..=255.0).contains(&self.max_rmse);
        if !ratio_ok || !rmse_ok {
            return Err(PixelVerifyError::InvalidTolerance);
        }
        Ok(())
    }
}

/// Pixel-free summary metrics computed between two same-size RGBA8 [`Raster`] frames.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PixelDiffMetrics {
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// Total pixel count (`width * height`).
    pub total_pixels: u64,
    /// Canonical SHA-256 digest of the reference frame.
    pub reference_digest: PixelDigest,
    /// Canonical SHA-256 digest of the actual frame.
    pub actual_digest: PixelDigest,
    /// `true` when every pixel and channel matched identically.
    pub exact_match: bool,
    /// Number of pixels with at least one differing RGBA channel.
    pub mismatched_pixels: u64,
    /// Fraction of mismatched pixels (`mismatched_pixels / total_pixels`).
    pub mismatched_pixel_ratio: f64,
    /// Maximum absolute per-channel difference observed across the frame.
    pub max_channel_diff: u8,
    /// Root-mean-square error across all RGBA8 channels.
    pub rmse: f64,
}

impl fmt::Display for PixelDiffMetrics {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}x{} exact={} mismatched={} total={} ratio={:.6} max_diff={} rmse={:.4} ref={} actual={}",
            self.width,
            self.height,
            self.exact_match,
            self.mismatched_pixels,
            self.total_pixels,
            self.mismatched_pixel_ratio,
            self.max_channel_diff,
            self.rmse,
            self.reference_digest,
            self.actual_digest,
        )
    }
}

/// Pixel-free verification report for raster-to-raster comparison.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PixelComparisonReport {
    /// Comparison discipline applied (`PinnedExact` or `BoundedTolerance`).
    pub mode: PixelComparisonMode,
    /// `true` when the comparison satisfied its mode contract.
    pub passed: bool,
    /// Computed pixel-free diff metrics and SHA-256 digests.
    pub metrics: PixelDiffMetrics,
    /// Optional host-sterile adapter summary associated with the run.
    pub adapter: Option<AdapterSummary>,
}

impl fmt::Display for PixelComparisonReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "mode={} passed={}", self.mode, self.passed)?;
        if let Some(adapter) = self.adapter {
            write!(f, " adapter={adapter}")?;
        }
        write!(f, " {}", self.metrics)
    }
}

/// Pixel-free verification report for pinned SHA-256 digest comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PinnedDigestReport {
    /// Actual frame width in pixels.
    pub width: u32,
    /// Actual frame height in pixels.
    pub height: u32,
    /// Pinned reference SHA-256 digest.
    pub reference_digest: PixelDigest,
    /// Computed SHA-256 digest of the actual frame.
    pub actual_digest: PixelDigest,
    /// `true` when `reference_digest == actual_digest`.
    pub passed: bool,
    /// Optional host-sterile adapter summary associated with the run.
    pub adapter: Option<AdapterSummary>,
}

impl fmt::Display for PinnedDigestReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "mode=pinned-exact passed={} {}x{}",
            self.passed, self.width, self.height
        )?;
        if let Some(adapter) = self.adapter {
            write!(f, " adapter={adapter}")?;
        }
        write!(
            f,
            " ref={} actual={}",
            self.reference_digest, self.actual_digest
        )
    }
}

/// Validates that `raster` has positive dimensions and a tightly packed RGBA8 buffer of exact
/// length `width * height * 4`, returning the total pixel count (`width * height`).
///
/// Rejects zero dimensions with [`PixelVerifyError::EmptyRaster`] and mismatched or overflowing
/// byte lengths with [`PixelVerifyError::MalformedRaster`] without panicking or leaking pixel
/// bytes.
pub fn validate_raster(raster: &Raster) -> Result<u64, PixelVerifyError> {
    if raster.width == 0 || raster.height == 0 {
        return Err(PixelVerifyError::EmptyRaster);
    }
    let pixel_count = u64::from(raster.width) * u64::from(raster.height);
    let required_len = pixel_count
        .checked_mul(u64::from(BYTES_PER_PIXEL))
        .and_then(|bytes| usize::try_from(bytes).ok());
    match required_len {
        Some(len) if raster.rgba.len() == len => Ok(pixel_count),
        _ => Err(PixelVerifyError::MalformedRaster),
    }
}

fn hash_validated_raster(raster: &Raster) -> PixelDigest {
    let mut hasher = Sha256Hasher::new();
    hasher.update(RASTER_DIGEST_PREFIX);
    hasher.update(&raster.width.to_le_bytes());
    hasher.update(&raster.height.to_le_bytes());
    hasher.update(&raster.rgba);
    PixelDigest::from_bytes(hasher.finalize())
}

/// Computes the canonical domain-separated SHA-256 [`PixelDigest`] of `raster`.
///
/// The hashed framing is `b"escher-rgba8-v1\0" || width_le_u32 || height_le_u32 || rgba`, ensuring
/// frames with different dimensions never collide even when their flat byte buffers match.
pub fn raster_pixel_digest(raster: &Raster) -> Result<PixelDigest, PixelVerifyError> {
    let _pixels = validate_raster(raster)?;
    Ok(hash_validated_raster(raster))
}

/// Computes pixel-free [`PixelDiffMetrics`] and SHA-256 digests between `reference` and `actual`.
pub fn compare_rasters(
    reference: &Raster,
    actual: &Raster,
) -> Result<PixelDiffMetrics, PixelVerifyError> {
    let total_pixels = validate_raster(reference)?;
    let _actual_pixels = validate_raster(actual)?;
    if reference.width != actual.width || reference.height != actual.height {
        return Err(PixelVerifyError::DimensionMismatch);
    }

    let reference_digest = hash_validated_raster(reference);
    let actual_digest = hash_validated_raster(actual);

    let mut mismatched_pixels = 0u64;
    let mut max_channel_diff = 0u8;
    let mut sum_sq_diff = 0u128;

    for (ref_px, act_px) in reference
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(actual.rgba.as_chunks::<4>().0.iter())
    {
        let mut px_diff = false;
        for idx in 0..4 {
            let diff = ref_px[idx].abs_diff(act_px[idx]);
            if diff > 0 {
                px_diff = true;
                max_channel_diff = max_channel_diff.max(diff);
                let d = u128::from(diff);
                sum_sq_diff += d * d;
            }
        }
        if px_diff {
            mismatched_pixels += 1;
        }
    }

    let exact_match = mismatched_pixels == 0;
    let mismatched_pixel_ratio = (mismatched_pixels as f64) / (total_pixels as f64);
    let channel_count = (total_pixels as f64) * f64::from(BYTES_PER_PIXEL);
    let rmse = ((sum_sq_diff as f64) / channel_count).sqrt();

    Ok(PixelDiffMetrics {
        width: reference.width,
        height: reference.height,
        total_pixels,
        reference_digest,
        actual_digest,
        exact_match,
        mismatched_pixels,
        mismatched_pixel_ratio,
        max_channel_diff,
        rmse,
    })
}

fn pinned_exact_passed(exact_match: bool, reference: PixelDigest, actual: PixelDigest) -> bool {
    exact_match && reference == actual
}

/// Verifies bit-identical pixel and SHA-256 digest equality under [`PixelComparisonMode::PinnedExact`].
pub fn verify_pinned_exact(
    reference: &Raster,
    actual: &Raster,
    adapter: Option<AdapterSummary>,
) -> Result<PixelComparisonReport, PixelVerifyError> {
    let metrics = compare_rasters(reference, actual)?;
    let passed = pinned_exact_passed(
        metrics.exact_match,
        metrics.reference_digest,
        metrics.actual_digest,
    );
    Ok(PixelComparisonReport {
        mode: PixelComparisonMode::PinnedExact,
        passed,
        metrics,
        adapter,
    })
}

/// Verifies that `actual` hashes to the pinned `reference` [`PixelDigest`].
pub fn verify_pinned_digest(
    reference: PixelDigest,
    actual: &Raster,
    adapter: Option<AdapterSummary>,
) -> Result<PinnedDigestReport, PixelVerifyError> {
    let actual_digest = raster_pixel_digest(actual)?;
    Ok(PinnedDigestReport {
        width: actual.width,
        height: actual.height,
        reference_digest: reference,
        actual_digest,
        passed: reference == actual_digest,
        adapter,
    })
}

/// Verifies `actual` against `reference` under [`PixelComparisonMode::BoundedTolerance`].
pub fn verify_bounded_tolerance(
    reference: &Raster,
    actual: &Raster,
    tolerance: PixelTolerance,
    adapter: Option<AdapterSummary>,
) -> Result<PixelComparisonReport, PixelVerifyError> {
    tolerance.validate()?;
    let metrics = compare_rasters(reference, actual)?;
    let passed = metrics.max_channel_diff <= tolerance.max_channel_diff
        && metrics.mismatched_pixel_ratio <= tolerance.max_mismatched_pixel_ratio
        && metrics.rmse <= tolerance.max_rmse;
    Ok(PixelComparisonReport {
        mode: PixelComparisonMode::BoundedTolerance,
        passed,
        metrics,
        adapter,
    })
}

const fn same_backend(lhs: BackendKind, rhs: BackendKind) -> bool {
    matches!(
        (lhs, rhs),
        (BackendKind::Vulkan, BackendKind::Vulkan)
            | (BackendKind::Metal, BackendKind::Metal)
            | (BackendKind::Dx12, BackendKind::Dx12)
            | (BackendKind::Gl, BackendKind::Gl)
            | (BackendKind::BrowserWebGpu, BackendKind::BrowserWebGpu)
            | (BackendKind::Noop, BackendKind::Noop)
            | (BackendKind::Other, BackendKind::Other)
    )
}

/// Selects the appropriate [`PixelComparisonMode`] for comparing frames from `reference` and
/// `actual` adapters.
///
/// Returns [`PixelComparisonMode::PinnedExact`] strictly when both summaries identify the same
/// software adapter backend; returns [`PixelComparisonMode::BoundedTolerance`] for hardware GPUs,
/// hardware-versus-software pairs, or cross-OS/cross-backend pairs.
pub const fn recommend_verification_mode(
    reference: AdapterSummary,
    actual: AdapterSummary,
) -> PixelComparisonMode {
    if reference.class.is_software()
        && actual.class.is_software()
        && same_backend(reference.backend, actual.backend)
    {
        PixelComparisonMode::PinnedExact
    } else {
        PixelComparisonMode::BoundedTolerance
    }
}

fn scale_logical_axis(logical: f64, dpr: f64, max_dim: u32) -> Result<u32, OffscreenReadbackError> {
    let scaled = logical * dpr;
    if !scaled.is_finite() {
        return Err(OffscreenReadbackError::DimensionsTooLarge);
    }
    let rounded = scaled.round();
    if rounded < 1.0 {
        return Err(OffscreenReadbackError::EmptyDimensions);
    }
    if rounded > f64::from(max_dim) {
        return Err(OffscreenReadbackError::DimensionsTooLarge);
    }
    Ok(rounded as u32)
}

/// Validates logical viewport dimensions and device pixel ratio (`dpr`) and computes the checked
/// physical [`OffscreenLayout`] before any GPU texture or CPU staging buffer is allocated.
pub fn compute_scaled_offscreen_layout(
    logical_width: f64,
    logical_height: f64,
    dpr: f64,
    options: &OffscreenTargetOptions,
    device_max_dimension: u32,
    device_max_buffer_size: u64,
) -> Result<OffscreenLayout, OffscreenReadbackError> {
    options.validate()?;
    let dims_valid = logical_width.is_finite()
        && logical_height.is_finite()
        && logical_width >= 0.0
        && logical_height >= 0.0;
    let dpr_valid = dpr.is_finite() && dpr > 0.0;
    if !dims_valid || !dpr_valid {
        return Err(OffscreenReadbackError::InvalidConfig);
    }
    if logical_width == 0.0 || logical_height == 0.0 {
        return Err(OffscreenReadbackError::EmptyDimensions);
    }

    let max_dim = options.max_dimension.min(device_max_dimension);
    let phys_width = scale_logical_axis(logical_width, dpr, max_dim)?;
    let phys_height = scale_logical_axis(logical_height, dpr, max_dim)?;

    compute_offscreen_layout(
        phys_width,
        phys_height,
        options,
        device_max_dimension,
        device_max_buffer_size,
    )
}

#[cfg(test)]
#[path = "wgpu_pixel_verify_tests.rs"]
mod tests;
