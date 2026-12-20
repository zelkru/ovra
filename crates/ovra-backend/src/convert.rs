//! Sample format conversion between device byte formats and interleaved `f32`.
//!
//! Integer formats use the symmetric-in-range convention: decoding divides by
//! `2^(bits-1)`, encoding multiplies by the same factor, rounds to nearest and
//! clamps. A decode followed by an encode is therefore lossless.
//! WASAPI "24 bit in a 32 bit container" is left-justified, so it is handled by
//! [`DeviceFormat::I32`].

/// Sample encoding of a device buffer (little endian).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceFormat {
    /// 32-bit IEEE float.
    F32,
    /// 16-bit signed integer.
    I16,
    /// 24-bit signed integer, packed in 3 bytes.
    I24,
    /// 32-bit signed integer (also 24 valid bits left-justified in 32).
    I32,
}

impl DeviceFormat {
    /// Bytes occupied by one sample.
    pub const fn bytes_per_sample(self) -> usize {
        match self {
            DeviceFormat::F32 | DeviceFormat::I32 => 4,
            DeviceFormat::I16 => 2,
            DeviceFormat::I24 => 3,
        }
    }

    /// Container bits per sample.
    pub const fn store_bits(self) -> usize {
        self.bytes_per_sample() * 8
    }

    /// True for floating point.
    pub const fn is_float(self) -> bool {
        matches!(self, DeviceFormat::F32)
    }
}

/// Exclusive-mode formats as `(format, valid_bits)` in order of preference.
/// Many devices only accept 24 valid bits in a 32-bit container.
pub const EXCLUSIVE_PREFERENCE: [(DeviceFormat, u16); 5] = [
    (DeviceFormat::F32, 32),
    (DeviceFormat::I32, 32),
    (DeviceFormat::I32, 24),
    (DeviceFormat::I24, 24),
    (DeviceFormat::I16, 16),
];

/// Decodes `src` bytes into `dst` samples. Converts `min(dst.len(), whole
/// samples in src)` samples and returns the count.
pub fn bytes_to_f32(format: DeviceFormat, src: &[u8], dst: &mut [f32]) -> usize {
    let bps = format.bytes_per_sample();
    let n = dst.len().min(src.len() / bps);
    for (out, chunk) in dst[..n].iter_mut().zip(src.chunks_exact(bps)) {
        *out = match format {
            DeviceFormat::F32 => f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]),
            DeviceFormat::I16 => i16::from_le_bytes([chunk[0], chunk[1]]) as f32 / 32_768.0,
            DeviceFormat::I24 => {
                // Sign-extend by placing the 24 bits in the top of an i32.
                let v = i32::from_le_bytes([0, chunk[0], chunk[1], chunk[2]]) >> 8;
                v as f32 / 8_388_608.0
            }
            DeviceFormat::I32 => {
                i32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]) as f32
                    / 2_147_483_648.0
            }
        };
    }
    n
}

/// Encodes `src` samples into `dst` bytes. Converts
/// `min(src.len(), whole samples in dst)` samples and returns the count.
/// Non-finite input encodes as silence; integer output is clamped.
pub fn f32_to_bytes(format: DeviceFormat, src: &[f32], dst: &mut [u8]) -> usize {
    let bps = format.bytes_per_sample();
    let n = src.len().min(dst.len() / bps);
    for (&x, out) in src[..n].iter().zip(dst.chunks_exact_mut(bps)) {
        let x = if x.is_finite() { x } else { 0.0 };
        match format {
            DeviceFormat::F32 => out.copy_from_slice(&x.to_le_bytes()),
            DeviceFormat::I16 => {
                let v = (x * 32_768.0).round().clamp(-32_768.0, 32_767.0) as i16;
                out.copy_from_slice(&v.to_le_bytes());
            }
            DeviceFormat::I24 => {
                let v = (x * 8_388_608.0).round().clamp(-8_388_608.0, 8_388_607.0) as i32;
                out.copy_from_slice(&v.to_le_bytes()[..3]);
            }
            DeviceFormat::I32 => {
                // f64 keeps the full 32-bit range exact.
                let v = (x as f64 * 2_147_483_648.0)
                    .round()
                    .clamp(-2_147_483_648.0, 2_147_483_647.0) as i32;
                out.copy_from_slice(&v.to_le_bytes());
            }
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [DeviceFormat; 4] = [
        DeviceFormat::F32,
        DeviceFormat::I16,
        DeviceFormat::I24,
        DeviceFormat::I32,
    ];

    #[test]
    fn roundtrip_within_quantization() {
        let src: Vec<f32> = (0..64).map(|i| (i as f32 / 32.0) - 1.0).collect();
        for f in ALL {
            let mut bytes = vec![0u8; src.len() * f.bytes_per_sample()];
            assert_eq!(f32_to_bytes(f, &src, &mut bytes), src.len());
            let mut back = vec![0.0; src.len()];
            assert_eq!(bytes_to_f32(f, &bytes, &mut back), src.len());
            let tol = match f {
                DeviceFormat::F32 | DeviceFormat::I32 => 1e-7,
                DeviceFormat::I24 => 1.0 / 8_388_608.0,
                DeviceFormat::I16 => 1.0 / 32_768.0,
            };
            for (a, b) in src.iter().zip(&back) {
                assert!((a - b).abs() <= tol, "{f:?}: {a} vs {b}");
            }
        }
    }

    #[test]
    fn integer_decode_encode_is_lossless() {
        let raw: Vec<u8> = vec![0x00, 0x80, 0xFF, 0x7F, 0x01, 0x00, 0x00, 0x00];
        let mut f = [0.0f32; 4];
        bytes_to_f32(DeviceFormat::I16, &raw, &mut f);
        let mut again = [0u8; 8];
        f32_to_bytes(DeviceFormat::I16, &f, &mut again);
        assert_eq!(raw, again);
        assert_eq!(f[0], -1.0);
    }

    #[test]
    fn i24_sign_extension() {
        // -1 in 24-bit two's complement.
        let mut out = [0.0f32; 1];
        bytes_to_f32(DeviceFormat::I24, &[0xFF, 0xFF, 0xFF], &mut out);
        assert!((out[0] + 1.0 / 8_388_608.0).abs() < 1e-12);
        bytes_to_f32(DeviceFormat::I24, &[0x00, 0x00, 0x80], &mut out);
        assert_eq!(out[0], -1.0);
    }

    #[test]
    fn clamps_and_handles_nan() {
        let src = [2.0f32, -2.0, f32::NAN, f32::INFINITY];
        let mut b = [0u8; 8];
        f32_to_bytes(DeviceFormat::I16, &src, &mut b);
        assert_eq!(i16::from_le_bytes([b[0], b[1]]), 32_767);
        assert_eq!(i16::from_le_bytes([b[2], b[3]]), -32_768);
        assert_eq!(i16::from_le_bytes([b[4], b[5]]), 0);
        assert_eq!(i16::from_le_bytes([b[6], b[7]]), 0);
        let mut b32 = [0u8; 4];
        f32_to_bytes(DeviceFormat::I32, &[1.0], &mut b32);
        assert_eq!(i32::from_le_bytes(b32), i32::MAX);
    }

    #[test]
    fn partial_buffers_convert_whole_samples_only() {
        let mut out = [9.0f32; 4];
        assert_eq!(bytes_to_f32(DeviceFormat::I16, &[0, 0, 0], &mut out), 1);
        assert_eq!(out[1], 9.0);
        let mut bytes = [0u8; 5];
        assert_eq!(f32_to_bytes(DeviceFormat::I16, &[0.5; 4], &mut bytes), 2);
    }
}
