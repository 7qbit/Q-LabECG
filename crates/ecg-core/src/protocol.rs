//! KardiaMobile 6L, M2-Modus (inoffiziell, aus öffentlichem Reverse Engineering).
use sha2::{Digest, Sha256};

pub const COMMAND_UUID: u128 = 0xac060002_328c_a28f_9846_5a8aa212661b;
pub const ECG_UUID: u128 = 0xac060003_328c_a28f_9846_5a8aa212661b;
pub const BATTERY_UUID: u128 = 0x00002a19_0000_1000_8000_00805f9b34fb;
pub const SAMPLE_RATE_HZ: u32 = 300;
pub const LEADS: [&str; 6] = ["I", "II", "III", "aVR", "aVL", "aVF"];

/// "M2 K" + erste 8 Bytes von SHA-256("Triangle" + Gerätename) als Hex.
pub fn start_command(device_name: &str) -> Vec<u8> {
    let digest = Sha256::digest(format!("Triangle{device_name}"));
    let hex: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
    format!("M2 K{hex}").into_bytes()
}

/// Notification -> (I, II)-Paare, int16 LE. `None` bei unerwarteter Länge.
pub fn decode(payload: &[u8]) -> Option<Vec<(i16, i16)>> {
    if payload.is_empty() || payload.len() % 4 != 0 {
        return None;
    }
    let pair = |c: &[u8]| (i16::from_le_bytes([c[0], c[1]]), i16::from_le_bytes([c[2], c[3]]));
    Some(payload.chunks_exact(4).map(pair).collect())
}

/// Reihenfolge wie `LEADS` (Einthoven/Goldberger).
pub fn derive(i: f32, ii: f32) -> [f32; 6] {
    [i, ii, ii - i, -(i + ii) / 2.0, i - ii / 2.0, ii - i / 2.0]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_command_public_vector() {
        assert_eq!(start_command("Kardia6L"), b"M2 Kd8a179a137775575");
    }

    #[test]
    fn decode_signed_little_endian() {
        let bytes = [0x00, 0x80, 0xff, 0x7f, 0x01, 0x00, 0xfe, 0xff];
        assert_eq!(decode(&bytes), Some(vec![(-32768, 32767), (1, -2)]));
        assert_eq!(decode(&[0; 35]), None);
        assert_eq!(decode(&[]), None);
    }

    #[test]
    fn derived_leads() {
        assert_eq!(derive(2.0, 6.0), [2.0, 6.0, 4.0, -4.0, -1.0, 5.0]);
    }
}
