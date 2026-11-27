//! Runtime zero-copy pour le code généré par `kaitai-codegen`.
//!
//! Contrairement au runtime officiel, rien n'est copié : les champs binaires
//! et les chaînes empruntent directement le buffer d'entrée (`&'a [u8]`,
//! `&'a str`), et il n'y a ni `Rc` ni `RefCell`.
#![forbid(unsafe_code)]

use core::fmt;

/// Erreur de parsing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Fin de flux atteinte avant d'avoir lu `requested` octets.
    UnexpectedEof { pos: usize, requested: usize, available: usize },
    /// Le contenu fixe (`contents:`) ne correspond pas.
    ContentsMismatch { pos: usize, expected: &'static [u8], actual: Vec<u8> },
    /// Terminateur introuvable alors que `eos-error` est vrai.
    TerminatorNotFound { pos: usize, terminator: u8 },
    /// Chaîne non valide en UTF-8.
    InvalidUtf8,
    /// Accès dans une expression à un champ conditionnel absent.
    MissingField(&'static str),
    /// Taille ou nombre de répétitions négatif / trop grand.
    InvalidSize(i64),
    /// Division ou modulo par zéro dans une expression.
    DivisionByZero,
    /// Index hors limites dans une expression.
    IndexOutOfBounds { index: i64, len: usize },
    /// Conversion chaîne → entier impossible.
    InvalidInteger,
    /// `seek` au-delà de la fin du flux.
    SeekOutOfBounds { pos: usize, size: usize },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::UnexpectedEof { pos, requested, available } => write!(
                f,
                "fin de flux inattendue à la position {pos} : {requested} octet(s) demandé(s), {available} disponible(s)"
            ),
            Error::ContentsMismatch { pos, expected, actual } => write!(
                f,
                "contenu fixe invalide à la position {pos} : attendu {expected:02x?}, lu {actual:02x?}"
            ),
            Error::TerminatorNotFound { pos, terminator } => write!(
                f,
                "terminateur 0x{terminator:02x} introuvable à partir de la position {pos}"
            ),
            Error::InvalidUtf8 => write!(f, "chaîne UTF-8 invalide"),
            Error::MissingField(name) => write!(f, "le champ `{name}` est absent"),
            Error::InvalidSize(v) => write!(f, "taille invalide : {v}"),
            Error::DivisionByZero => write!(f, "division par zéro"),
            Error::IndexOutOfBounds { index, len } => {
                write!(f, "index {index} hors limites (longueur {len})")
            }
            Error::InvalidInteger => write!(f, "entier invalide"),
            Error::SeekOutOfBounds { pos, size } => {
                write!(f, "position {pos} hors du flux (taille {size})")
            }
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T, E = Error> = core::result::Result<T, E>;

/// Flux de lecture sur un buffer en mémoire.
///
/// Le cloner ne coûte rien (une tranche et quelques entiers) : c'est ce qui
/// permet aux instances `pos:` de relire le flux sans état partagé.
#[derive(Clone, PartialEq, Eq)]
pub struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
    bits: u64,
    bits_left: u32,
}

macro_rules! read_prim {
    ($($name:ident => $t:ty, $from:ident;)*) => {
        $(
            #[inline]
            pub fn $name(&mut self) -> Result<$t> {
                self.align_to_byte();
                Ok(<$t>::$from(self.take_array()?))
            }
        )*
    };
}

impl fmt::Debug for Reader<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Ne pas afficher tout le buffer.
        f.debug_struct("Reader").field("pos", &self.pos).field("size", &self.data.len()).finish()
    }
}

impl<'a> Reader<'a> {
    #[inline]
    pub fn new(data: &'a [u8]) -> Self {
        Reader { data, pos: 0, bits: 0, bits_left: 0 }
    }

    /// Position courante (en octets).
    #[inline]
    pub fn pos(&self) -> usize {
        self.pos
    }

    /// Taille totale du flux.
    #[inline]
    pub fn size(&self) -> usize {
        self.data.len()
    }

    /// Vrai si plus rien n'est lisible.
    #[inline]
    pub fn is_eof(&self) -> bool {
        self.bits_left == 0 && self.pos >= self.data.len()
    }

    /// Se place à la position absolue `pos` (`pos == size` est permis).
    pub fn seek(&mut self, pos: usize) -> Result<()> {
        if pos > self.data.len() {
            return Err(Error::SeekOutOfBounds { pos, size: self.data.len() });
        }
        self.align_to_byte();
        self.pos = pos;
        Ok(())
    }

    /// Abandonne les bits restants de l'octet en cours.
    #[inline]
    pub fn align_to_byte(&mut self) {
        self.bits = 0;
        self.bits_left = 0;
    }

    #[inline]
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let available = self.data.len() - self.pos;
        if n > available {
            return Err(Error::UnexpectedEof { pos: self.pos, requested: n, available });
        }
        let s = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    #[inline]
    fn take_array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let available = self.data.len() - self.pos;
        match self.data[self.pos..].first_chunk::<N>() {
            Some(a) => {
                self.pos += N;
                Ok(*a)
            }
            None => Err(Error::UnexpectedEof { pos: self.pos, requested: N, available }),
        }
    }

    #[inline]
    pub fn read_u1(&mut self) -> Result<u8> {
        self.align_to_byte();
        Ok(self.take_array::<1>()?[0])
    }

    #[inline]
    pub fn read_s1(&mut self) -> Result<i8> {
        Ok(self.read_u1()? as i8)
    }

    read_prim! {
        read_u2le => u16, from_le_bytes;
        read_u2be => u16, from_be_bytes;
        read_u4le => u32, from_le_bytes;
        read_u4be => u32, from_be_bytes;
        read_u8le => u64, from_le_bytes;
        read_u8be => u64, from_be_bytes;
        read_s2le => i16, from_le_bytes;
        read_s2be => i16, from_be_bytes;
        read_s4le => i32, from_le_bytes;
        read_s4be => i32, from_be_bytes;
        read_s8le => i64, from_le_bytes;
        read_s8be => i64, from_be_bytes;
        read_f4le => f32, from_le_bytes;
        read_f4be => f32, from_be_bytes;
        read_f8le => f64, from_le_bytes;
        read_f8be => f64, from_be_bytes;
    }

    /// Lit un entier de `n` bits (1..=64), bits de poids fort d'abord.
    pub fn read_bits_int_be(&mut self, n: u32) -> Result<u64> {
        debug_assert!((1..=64).contains(&n));
        let bits_needed = n as i32 - self.bits_left as i32;
        let new_bits_left = (-bits_needed).rem_euclid(8) as u32;
        let res = if bits_needed > 0 {
            let bytes_needed = ((bits_needed - 1) / 8 + 1) as usize;
            let buf = self.take(bytes_needed)?;
            let acc = buf.iter().fold(0u128, |acc, &b| (acc << 8) | b as u128);
            let r = (acc >> new_bits_left) | ((self.bits as u128) << bits_needed);
            self.bits = (acc & ((1u128 << new_bits_left) - 1)) as u64;
            r as u64
        } else {
            let r = self.bits >> (-bits_needed) as u32;
            self.bits &= (1u64 << new_bits_left) - 1;
            r
        };
        self.bits_left = new_bits_left;
        Ok(res)
    }

    /// Lit `n` octets sans copie.
    #[inline]
    pub fn read_bytes(&mut self, n: usize) -> Result<&'a [u8]> {
        self.align_to_byte();
        self.take(n)
    }

    /// Lit tout ce qui reste.
    #[inline]
    pub fn read_bytes_full(&mut self) -> &'a [u8] {
        self.align_to_byte();
        let s = &self.data[self.pos..];
        self.pos = self.data.len();
        s
    }

    /// Lit jusqu'au terminateur `term`.
    pub fn read_bytes_term(
        &mut self,
        term: u8,
        include: bool,
        consume: bool,
        eos_error: bool,
    ) -> Result<&'a [u8]> {
        self.align_to_byte();
        let rest = &self.data[self.pos..];
        match rest.iter().position(|&b| b == term) {
            Some(i) => {
                self.pos += if consume { i + 1 } else { i };
                Ok(&rest[..if include { i + 1 } else { i }])
            }
            None if eos_error => Err(Error::TerminatorNotFound { pos: self.pos, terminator: term }),
            None => {
                self.pos = self.data.len();
                Ok(rest)
            }
        }
    }

    /// Vérifie un contenu fixe (signature, « magic »).
    pub fn ensure_fixed_contents(&mut self, expected: &'static [u8]) -> Result<&'a [u8]> {
        self.align_to_byte();
        let pos = self.pos;
        let actual = self.take(expected.len())?;
        if actual != expected {
            return Err(Error::ContentsMismatch { pos, expected, actual: actual.to_vec() });
        }
        Ok(actual)
    }

    /// Sous-flux de `n` octets (pour les types utilisateurs avec `size`).
    #[inline]
    pub fn substream(&mut self, n: usize) -> Result<Reader<'a>> {
        Ok(Reader::new(self.read_bytes(n)?))
    }

    /// Sous-flux contenant tout ce qui reste (`size-eos`).
    #[inline]
    pub fn substream_full(&mut self) -> Reader<'a> {
        Reader::new(self.read_bytes_full())
    }
}

/// Décode des octets en `&str` (UTF-8 ou ASCII).
#[inline]
pub fn bytes_to_str(b: &[u8]) -> Result<&str> {
    core::str::from_utf8(b).map_err(|_| Error::InvalidUtf8)
}

/// Retire les octets `pad` en fin de buffer.
#[inline]
pub fn bytes_strip_right(b: &[u8], pad: u8) -> &[u8] {
    let end = b.iter().rposition(|&x| x != pad).map_or(0, |i| i + 1);
    &b[..end]
}

/// Coupe le buffer au premier terminateur.
#[inline]
pub fn bytes_terminate(b: &[u8], term: u8, include: bool) -> &[u8] {
    match b.iter().position(|&x| x == term) {
        Some(i) => &b[..if include { i + 1 } else { i }],
        None => b,
    }
}

/// Convertit le résultat d'une expression en taille.
#[inline]
pub fn to_usize(v: i64) -> Result<usize> {
    usize::try_from(v).map_err(|_| Error::InvalidSize(v))
}

/// `a[i]` dans une expression.
#[inline]
pub fn index<T>(s: &[T], i: i64) -> Result<&T> {
    usize::try_from(i)
        .ok()
        .and_then(|u| s.get(u))
        .ok_or(Error::IndexOutOfBounds { index: i, len: s.len() })
}

/// `a.first` dans une expression.
#[inline]
pub fn first<T>(s: &[T]) -> Result<&T> {
    index(s, 0)
}

/// `a.last` dans une expression.
#[inline]
pub fn last<T>(s: &[T]) -> Result<&T> {
    index(s, s.len() as i64 - 1)
}

/// `s.to_i(radix)` dans une expression.
pub fn str_to_i(s: &str, radix: u32) -> Result<i64> {
    i64::from_str_radix(s, radix).map_err(|_| Error::InvalidInteger)
}

/// Opérateurs arithmétiques avec la sémantique Kaitai.
pub mod ops {
    use super::{Error, Result};

    /// Division entière (tronquée), erreur si diviseur nul.
    #[inline]
    pub fn div(a: i64, b: i64) -> Result<i64> {
        if b == 0 {
            Err(Error::DivisionByZero)
        } else {
            Ok(a.wrapping_div(b))
        }
    }

    /// Modulo Kaitai : résultat toujours positif pour un diviseur positif.
    #[inline]
    pub fn modulo(a: i64, b: i64) -> Result<i64> {
        if b == 0 {
            Err(Error::DivisionByZero)
        } else {
            Ok(a.wrapping_rem(b).wrapping_add(b).wrapping_rem(b))
        }
    }
}

/// Inclut le code généré par `kaitai_codegen::build` depuis `OUT_DIR`.
///
/// ```ignore
/// mod png { kaitai_rt::include_ksy!("png"); }
/// ```
#[macro_export]
macro_rules! include_ksy {
    ($name:literal) => {
        include!(concat!(env!("OUT_DIR"), "/", $name, ".rs"));
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primitives() {
        let mut r = Reader::new(&[0x01, 0x02, 0x03, 0x04, 0x05]);
        assert_eq!(r.read_u2le().unwrap(), 0x0201);
        assert_eq!(r.read_u2be().unwrap(), 0x0304);
        assert!(matches!(r.read_u2le(), Err(Error::UnexpectedEof { pos: 4, .. })));
        assert_eq!(r.read_u1().unwrap(), 5);
        assert!(r.is_eof());
    }

    #[test]
    fn bits_be() {
        // 1010_1100 0101_0011
        let mut r = Reader::new(&[0b1010_1100, 0b0101_0011]);
        assert_eq!(r.read_bits_int_be(1).unwrap(), 1);
        assert_eq!(r.read_bits_int_be(3).unwrap(), 0b010);
        assert_eq!(r.read_bits_int_be(6).unwrap(), 0b11_0001);
        assert_eq!(r.read_bits_int_be(6).unwrap(), 0b01_0011);
        assert!(r.is_eof());
    }

    #[test]
    fn bits_then_aligned() {
        let mut r = Reader::new(&[0xff, 0x42]);
        assert_eq!(r.read_bits_int_be(4).unwrap(), 0xf);
        assert_eq!(r.read_u1().unwrap(), 0x42);
    }

    #[test]
    fn bits_64() {
        let mut r = Reader::new(&[0xab; 9]);
        assert_eq!(r.read_bits_int_be(4).unwrap(), 0xa);
        assert_eq!(r.read_bits_int_be(64).unwrap(), 0xbabababababababa);
    }

    #[test]
    fn terminators() {
        let mut r = Reader::new(b"abc\0def");
        assert_eq!(r.read_bytes_term(0, false, true, true).unwrap(), b"abc");
        assert_eq!(r.read_bytes_term(0, false, true, false).unwrap(), b"def");
        assert_eq!(bytes_strip_right(b"ab  ", b' '), b"ab");
        assert_eq!(bytes_terminate(b"ab\0cd", 0, true), b"ab\0");
    }

    #[test]
    fn seek() {
        let mut r = Reader::new(&[1, 2, 3]);
        r.seek(2).unwrap();
        assert_eq!(r.read_u1().unwrap(), 3);
        r.seek(3).unwrap();
        assert!(r.seek(4).is_err());
        assert_eq!(format!("{r:?}"), "Reader { pos: 3, size: 3 }");
    }

    #[test]
    fn modulo() {
        assert_eq!(ops::modulo(-7, 3).unwrap(), 2);
        assert_eq!(ops::modulo(7, 3).unwrap(), 1);
        assert!(ops::div(1, 0).is_err());
    }
}
