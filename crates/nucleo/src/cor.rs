use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Cor RGB de 8 bits. No JSON aparece como "#rrggbb".
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct Cor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Cor {
    pub const PRETO: Cor = Cor::nova(0, 0, 0);
    pub const BRANCO: Cor = Cor::nova(255, 255, 255);

    pub const fn nova(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub fn hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }

    pub fn de_hex(texto: &str) -> Option<Self> {
        let t = texto.trim().trim_start_matches('#');
        if t.len() != 6 || !t.bytes().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let v = u32::from_str_radix(t, 16).ok()?;
        Some(Self::nova((v >> 16) as u8, (v >> 8) as u8, v as u8))
    }

    /// Interpola de `self` ate `outra`; `t` e limitado a 0..=1.
    pub fn misturar(self, outra: Cor, t: f32) -> Cor {
        let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 };
        let m = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
        Cor::nova(m(self.r, outra.r), m(self.g, outra.g), m(self.b, outra.b))
    }

    /// Multiplica a intensidade; `fator` e limitado a 0..=1.
    pub fn escalar(self, fator: f32) -> Cor {
        Cor::PRETO.misturar(self, fator)
    }

    /// Matiz em voltas (0..1), saturacao e valor em 0..=1.
    pub fn de_hsv(h: f32, s: f32, v: f32) -> Cor {
        let h = h.rem_euclid(1.0) * 6.0;
        let (s, v) = (s.clamp(0.0, 1.0), v.clamp(0.0, 1.0));
        let c = v * s;
        let x = c * (1.0 - (h % 2.0 - 1.0).abs());
        let (r, g, b) = match h as u32 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        let m = v - c;
        let p = |f: f32| ((f + m) * 255.0).round().clamp(0.0, 255.0) as u8;
        Cor::nova(p(r), p(g), p(b))
    }

    pub fn para_hsv(self) -> (f32, f32, f32) {
        let (r, g, b) = (self.r as f32 / 255.0, self.g as f32 / 255.0, self.b as f32 / 255.0);
        let max = r.max(g).max(b);
        let d = max - r.min(g).min(b);
        let h = if d == 0.0 {
            0.0
        } else if max == r {
            ((g - b) / d).rem_euclid(6.0) / 6.0
        } else if max == g {
            ((b - r) / d + 2.0) / 6.0
        } else {
            ((r - g) / d + 4.0) / 6.0
        };
        (h, if max == 0.0 { 0.0 } else { d / max }, max)
    }
}

impl Serialize for Cor {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.hex())
    }
}

impl<'de> Deserialize<'de> for Cor {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let t = String::deserialize(d)?;
        Cor::de_hex(&t).ok_or_else(|| serde::de::Error::custom("cor invalida; use #rrggbb"))
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn hex_ida_e_volta() {
        for c in [Cor::nova(255, 0, 18), Cor::PRETO, Cor::BRANCO] {
            assert_eq!(Cor::de_hex(&c.hex()), Some(c));
        }
        for ruim in ["", "#12345", "#gggggg", "#1234567", "vermelho", "#é234"] {
            assert_eq!(Cor::de_hex(ruim), None, "{ruim}");
        }
    }

    #[test]
    fn hsv_ida_e_volta() {
        for c in [Cor::nova(255, 0, 0), Cor::nova(0, 128, 255), Cor::nova(12, 200, 33), Cor::nova(90, 90, 90)] {
            let (h, s, v) = c.para_hsv();
            let d = Cor::de_hsv(h, s, v);
            assert!((c.r as i32 - d.r as i32).abs() <= 1 && (c.g as i32 - d.g as i32).abs() <= 1 && (c.b as i32 - d.b as i32).abs() <= 1);
        }
    }
}