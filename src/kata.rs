//! Semua urusan kata: kamus, akar kata, filter kasar, huruf acak.
//! Aturannya sama persis dengan yang ada di web/index.html.
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

#[derive(Deserialize)]
pub struct Kamus {
    idx: HashMap<String, String>,
    laut: HashSet<String>,
    kasar_isi: Vec<String>,
    kasar_utuh: HashSet<String>,
}

/// Hasil pemeriksaan kata yang lolos.
#[derive(Debug, PartialEq)]
pub struct Bentuk {
    /// Penanda unik di desa: kunci kamus, atau "~kata" untuk kata di luar kamus.
    pub kunci: String,
    /// Kata dasar yang bentuknya dipinjam, misalnya "berlari" meminjam "run".
    pub akar: Option<String>,
    pub laut: bool,
}

#[derive(Debug, PartialEq)]
pub enum Tolak {
    Format,
    Kasar,
    Acak,
}

fn rapat(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        if o.chars().last() != Some(c) {
            o.push(c)
        }
    }
    o
}

fn polos(w: &str) -> String {
    w.to_lowercase()
        .nfkd()
        .filter(|c| !is_combining_mark(*c))
        .map(|c| match c {
            '0' => 'o',
            '4' | '@' => 'a',
            '1' | '!' => 'i',
            '3' => 'e',
            '5' | '$' => 's',
            '7' => 't',
            c => c,
        })
        .filter(|c| c.is_alphabetic())
        .collect()
}

impl Kamus {
    pub fn muat() -> Self {
        serde_json::from_str(include_str!("../web/kamus.json")).expect("kamus.json rusak")
    }

    pub fn kasar(&self, w: &str) -> bool {
        let a = polos(w);
        [rapat(&a), a].iter().any(|x| {
            self.kasar_utuh.contains(x)
                || self
                    .kasar_isi
                    .iter()
                    .any(|s| x.contains(s.as_str()) || s.len() > 4 && x.contains(&rapat(s)))
        })
    }

    fn acak(w: &str) -> bool {
        let a = w.to_lowercase();
        let c: Vec<char> = a.chars().collect();
        if c.windows(3).any(|t| t[0] == t[1] && t[1] == t[2]) {
            return true;
        }
        if !a.chars().all(|c| c.is_ascii_lowercase() || c == '\'' || c == '-') {
            return false;
        }
        if !a.contains(|c| "aeiouy".contains(c)) {
            return true;
        }
        let inti = a.strip_suffix("ngths").or(a.strip_suffix("ngth")).unwrap_or(&a);
        let mut deret = 0;
        for c in inti.chars() {
            deret = if c.is_ascii_lowercase() && !"aeiouy".contains(c) { deret + 1 } else { 0 };
            if deret >= 5 {
                return true;
            }
        }
        ["asdf", "qwer", "zxcv", "hjkl"].iter().any(|p| a.starts_with(p))
    }

    /// Mengembalikan (kunci, sama): sama=true untuk "kucingku", false untuk "berlari".
    fn akar(&self, w: &str) -> Option<(&String, bool)> {
        let a = w.to_lowercase();
        let t = |x: &str, n: usize| if x.chars().count() >= n { self.idx.get(x) } else { None };
        if let Some((p, q)) = a.split_once('-') {
            if p == q {
                if let Some(k) = t(p, 3) {
                    return Some((k, true));
                }
            }
        }
        for q in ["nya", "ku", "mu", "es", "s"] {
            if let Some(k) = a.strip_suffix(q).and_then(|b| t(b, 3)) {
                return Some((k, true));
            }
        }
        let mut pangkal = vec![a.as_str()];
        pangkal.extend(["kan", "an", "i", "ing", "ed", "er", "lah"].iter().filter_map(|q| a.strip_suffix(q)));
        const AWALAN: [(&str, &str); 16] = [
            ("meny", "s"), ("meng", "k"), ("mem", "p"), ("men", "t"),
            ("peny", "s"), ("peng", "k"), ("pem", "p"), ("pen", "t"),
            ("ber", ""), ("ter", ""), ("per", ""), ("me", ""),
            ("pe", ""), ("di", ""), ("ke", ""), ("se", ""),
        ];
        for b in pangkal {
            if let Some(k) = t(b, 4) {
                return Some((k, false));
            }
            for (p, h) in AWALAN {
                if let Some(c) = b.strip_prefix(p) {
                    if let Some(k) = t(c, 4) {
                        return Some((k, false));
                    }
                    if !h.is_empty() {
                        if let Some(k) = t(&format!("{h}{c}"), 4) {
                            return Some((k, false));
                        }
                    }
                }
            }
        }
        None
    }

    pub fn periksa(&self, w: &str) -> Result<Bentuk, Tolak> {
        let w = w.trim();
        if self.kasar(w) {
            return Err(Tolak::Kasar);
        }
        let kecil = w.to_lowercase();
        if let Some(k) = self.idx.get(&kecil) {
            return Ok(Bentuk { kunci: k.clone(), akar: None, laut: self.laut.contains(k) });
        }
        let n = w.chars().count();
        if !(2..=20).contains(&n) || !w.chars().all(|c| c.is_alphabetic() || is_combining_mark(c) || c == '\'' || c == '-') {
            return Err(Tolak::Format);
        }
        match self.akar(w) {
            Some((k, true)) => Ok(Bentuk { kunci: k.clone(), akar: None, laut: self.laut.contains(k) }),
            Some((k, false)) => Ok(Bentuk { kunci: format!("~{kecil}"), akar: Some(k.clone()), laut: self.laut.contains(k) }),
            None if Self::acak(w) => Err(Tolak::Acak),
            None => Ok(Bentuk { kunci: format!("~{kecil}"), akar: None, laut: false }),
        }
    }
}

#[cfg(test)]
mod tes {
    use super::*;

    /// contoh.json dibuat dari kode JavaScript di halaman, jadi keduanya wajib sepakat.
    #[test]
    fn sama_dengan_halaman() {
        let k = Kamus::muat();
        let c: Vec<(String, String)> = serde_json::from_str(include_str!("../web/contoh.json")).unwrap();
        assert!(c.len() > 40);
        for (w, harap) in c {
            let hasil = match k.periksa(&w) {
                Ok(b) => format!("{}|{}", b.kunci, b.akar.unwrap_or_default()),
                Err(e) => format!("{e:?}"),
            };
            assert_eq!(hasil, harap, "kata: {w}");
        }
    }
}
