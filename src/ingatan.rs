//! Ingatan desa. Setiap perilaku warga disimpan di SQLite, lalu diterjemahkan
//! menjadi sifat, tingkat, dan tempat favorit yang terlihat di peta.
use crate::kata::{Kamus, Tolak};
use rand::{seq::SliceRandom, Rng};
use rusqlite::{params, Connection, OptionalExtension, Result};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

pub const HARI: i64 = 86_400;
const PUDAR: i64 = 14 * HARI; // kata meredup penuh setelah 14 hari ditinggal
const PETAK: i64 = 192; // jumlah petak darat di peta
const PETAK_LAUT: i64 = 16;

const NAMA: [&str; 40] = [
    "sari", "bima", "olive", "raka", "maya", "theo", "dewi", "jonas", "putri", "elliot", "gilang", "nora", "wulan",
    "felix", "tama", "ivy", "laras", "hugo", "intan", "miles", "citra", "oscar", "bayu", "ruby", "kirana", "leo",
    "arum", "finn", "galih", "emma", "ratna", "noah", "yoga", "clara", "dimas", "lucy", "sinta", "owen", "fajar",
    "alice",
];

pub fn sekarang() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64
}
pub fn sidik(s: &str) -> String {
    hex::encode(Sha256::digest(s.as_bytes()))
}
fn token_baru() -> String {
    hex::encode(rand::rngs::OsRng.gen::<[u8; 24]>())
}

/// Hal yang dilakukan warga dan diingat desa.
#[derive(Clone, Copy, PartialEq)]
pub enum Aksi {
    Kunjungan,
    Komentar,
    Pesan,
    Story,
}

#[derive(Debug, PartialEq)]
pub enum Hasil {
    Baru { id: i64, kata: String },
    Milik { id: i64, kata: String, nama: String },
    Sudah { id: i64, kata: String },
    Ditolak(Tolak),
    Penuh,
}

pub struct Desa {
    pub db: Connection,
    pub kamus: Kamus,
    pub geser_jam: i64,
}

impl Desa {
    pub fn buka(berkas: &str, geser_jam: i64, contoh: bool) -> Result<Self> {
        let db = Connection::open(berkas)?;
        db.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON; PRAGMA busy_timeout=4000; PRAGMA secure_delete=ON;
             CREATE TABLE IF NOT EXISTS warga(
               id INTEGER PRIMARY KEY, ig_id TEXT UNIQUE, nama TEXT NOT NULL UNIQUE, npc INTEGER NOT NULL DEFAULT 0,
               dibuat INTEGER NOT NULL, terlihat INTEGER NOT NULL, hari_akhir INTEGER NOT NULL DEFAULT 0,
               hari INTEGER NOT NULL DEFAULT 0, beruntun INTEGER NOT NULL DEFAULT 0, kunjungan INTEGER NOT NULL DEFAULT 0,
               malam INTEGER NOT NULL DEFAULT 0, komentar INTEGER NOT NULL DEFAULT 0, pesan INTEGER NOT NULL DEFAULT 0,
               story INTEGER NOT NULL DEFAULT 0);
             CREATE TABLE IF NOT EXISTS kata(
               id INTEGER PRIMARY KEY, warga INTEGER NOT NULL UNIQUE REFERENCES warga(id) ON DELETE CASCADE,
               kunci TEXT NOT NULL UNIQUE, tulis TEXT NOT NULL, akar TEXT, laut INTEGER NOT NULL, petak INTEGER NOT NULL,
               dirawat INTEGER NOT NULL, laporan INTEGER NOT NULL DEFAULT 0, UNIQUE(laut, petak));
             CREATE TABLE IF NOT EXISTS token(
               sidik TEXT PRIMARY KEY, warga INTEGER NOT NULL REFERENCES warga(id) ON DELETE CASCADE, dibuat INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS jenguk(
               warga INTEGER NOT NULL REFERENCES warga(id) ON DELETE CASCADE,
               kata INTEGER NOT NULL REFERENCES kata(id) ON DELETE CASCADE,
               jumlah INTEGER NOT NULL, akhir INTEGER NOT NULL, PRIMARY KEY(warga, kata));
             CREATE TABLE IF NOT EXISTS peristiwa(id TEXT PRIMARY KEY, pada INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS catatan(k TEXT PRIMARY KEY, v TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS terlarang(kunci TEXT PRIMARY KEY);",
        )?;
        let d = Self { db, kamus: Kamus::muat(), geser_jam };
        if contoh && d.db.query_row("SELECT count(*) FROM warga", [], |r| r.get::<_, i64>(0))? == 0 {
            d.isi_contoh()?;
        }
        Ok(d)
    }

    /// Warga contoh supaya desa tidak kosong. Kata mereka boleh diambil pengunjung.
    fn isi_contoh(&self) -> Result<()> {
        let t = sekarang();
        for (i, w) in ["rumah", "pohon", "aku", "bunga", "burung", "lentera", "suka", "sekolah", "ikan", "bangun", "periksa", "kolam"]
            .iter()
            .enumerate()
        {
            self.db.execute("INSERT INTO warga(nama,npc,dibuat,terlihat) VALUES(?1,1,?2,?2)", params![format!("contoh.{}", NAMA[i]), t])?;
            self.tambah_kata(self.db.last_insert_rowid(), w)?;
        }
        Ok(())
    }

    pub fn catatan(&self, k: &str) -> Option<String> {
        self.db.query_row("SELECT v FROM catatan WHERE k=?1", [k], |r| r.get(0)).optional().ok().flatten()
    }
    pub fn catat(&self, k: &str, v: &str) -> Result<()> {
        self.db.execute("INSERT INTO catatan VALUES(?1,?2) ON CONFLICT(k) DO UPDATE SET v=?2", [k, v]).map(|_| ())
    }

    /// true kalau peristiwa ini baru pertama kali diterima. Meta kadang mengirim ulang.
    pub fn peristiwa_baru(&self, id: &str) -> Result<bool> {
        let t = sekarang();
        self.db.execute("DELETE FROM peristiwa WHERE pada<?1", [t - 30 * HARI])?;
        Ok(self.db.execute("INSERT OR IGNORE INTO peristiwa VALUES(?1,?2)", params![id, t])? > 0)
    }

    // ---------- warga ----------

    pub fn rapikan_nama(&self, n: &str) -> Option<String> {
        let n: String = n.trim().trim_start_matches('@').to_lowercase();
        let sah = (2..=30).contains(&n.len()) && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_') && !n.starts_with("contoh.");
        (sah && !self.kamus.kasar(&n)).then_some(n)
    }

    fn nama_terpakai(&self, n: &str) -> Result<Option<i64>> {
        self.db.query_row("SELECT id FROM warga WHERE nama=?1", [n], |r| r.get(0)).optional()
    }

    fn nama_bebas(&self, dasar: Option<&str>) -> Result<String> {
        let mut r = rand::thread_rng();
        let dasar = dasar.unwrap_or_else(|| NAMA.choose(&mut r).unwrap()).to_string();
        let mut n = dasar.clone();
        while self.nama_terpakai(&n)?.is_some() {
            n = format!("{dasar}{}", r.gen_range(2..10_000));
        }
        Ok(n)
    }

    pub fn warga_anonim(&self, nama: Option<&str>) -> Result<i64> {
        let n = self.nama_bebas(nama)?;
        self.db.execute("INSERT INTO warga(nama,dibuat,terlihat) VALUES(?1,?2,?2)", params![n, sekarang()])?;
        Ok(self.db.last_insert_rowid())
    }

    pub fn cari_ig(&self, ig: &str) -> Result<Option<i64>> {
        self.db.query_row("SELECT id FROM warga WHERE ig_id=?1", [ig], |r| r.get(0)).optional()
    }

    pub fn warga_ig(&self, ig: &str, nama: Option<&str>) -> Result<i64> {
        if let Some(id) = self.cari_ig(ig)? {
            return Ok(id);
        }
        let mut n = nama.and_then(|n| self.rapikan_nama(n));
        if let Some(x) = &n {
            // Pemilik akun Instagram lebih berhak atas namanya daripada warga anonim.
            if let Some(lain) = self.nama_terpakai(x)? {
                let anonim: bool = self.db.query_row("SELECT ig_id IS NULL FROM warga WHERE id=?1", [lain], |r| r.get(0))?;
                if anonim {
                    let ganti = self.nama_bebas(Some(x))?;
                    self.db.execute("UPDATE warga SET nama=?1 WHERE id=?2", params![ganti, lain])?;
                } else {
                    n = None;
                }
            }
        }
        let n = match n {
            Some(n) => n,
            None => self.nama_bebas(None)?,
        };
        self.db.execute("INSERT INTO warga(ig_id,nama,dibuat,terlihat) VALUES(?1,?2,?3,?3)", params![ig, n, sekarang()])?;
        Ok(self.db.last_insert_rowid())
    }

    pub fn token(&self, warga: i64) -> Result<String> {
        let t = token_baru();
        self.db.execute("INSERT INTO token VALUES(?1,?2,?3)", params![sidik(&t), warga, sekarang()])?;
        // Simpan 5 kunci terakhir saja per warga.
        self.db.execute("DELETE FROM token WHERE warga=?1 AND rowid NOT IN (SELECT rowid FROM token WHERE warga=?1 ORDER BY rowid DESC LIMIT 5)", [warga])?;
        Ok(t)
    }

    pub fn dari_token(&self, t: &str) -> Result<Option<i64>> {
        self.db.query_row("SELECT warga FROM token WHERE sidik=?1", [sidik(t)], |r| r.get(0)).optional()
    }

    pub fn nama(&self, id: i64) -> Result<String> {
        self.db.query_row("SELECT nama FROM warga WHERE id=?1", [id], |r| r.get(0))
    }

    pub fn hapus_warga(&self, id: i64) -> Result<()> {
        self.db.execute("DELETE FROM warga WHERE id=?1", [id]).map(|_| ())
    }

    /// Pengunjung anonim yang kemudian masuk lewat DM membawa kata dan ingatannya.
    pub fn gabung(&self, anonim: i64, ig: i64) -> Result<()> {
        let boleh: bool = self.db.query_row(
            "SELECT ig_id IS NULL AND NOT EXISTS(SELECT 1 FROM kata WHERE warga=?2) FROM warga WHERE id=?1",
            [anonim, ig],
            |r| r.get(0),
        )?;
        if !boleh || anonim == ig {
            return Ok(());
        }
        let tx = self.db.unchecked_transaction()?;
        tx.execute("UPDATE kata SET warga=?2 WHERE warga=?1", [anonim, ig])?;
        tx.execute("UPDATE OR IGNORE jenguk SET warga=?2 WHERE warga=?1", [anonim, ig])?;
        tx.execute(
            "UPDATE warga SET (hari_akhir,hari,beruntun,kunjungan,malam)=
             (SELECT max(warga.hari_akhir,a.hari_akhir),max(warga.hari,a.hari),max(warga.beruntun,a.beruntun),warga.kunjungan+a.kunjungan,warga.malam+a.malam FROM warga a WHERE a.id=?1) WHERE id=?2",
            [anonim, ig],
        )?;
        tx.execute("DELETE FROM warga WHERE id=?1", [anonim])?;
        tx.commit()
    }

    /// Mencatat satu perilaku. Mengembalikan berapa detik warga ini menghilang sebelumnya.
    pub fn ingat(&self, id: i64, a: Aksi) -> Result<i64> {
        let t = sekarang();
        let lokal = t + self.geser_jam * 3600;
        let (hari, jam) = (lokal / HARI, lokal % HARI / 3600);
        let (terlihat, akhir, kunjungan): (i64, i64, i64) =
            self.db.query_row("SELECT terlihat,hari_akhir,kunjungan FROM warga WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        let pergi = t - terlihat;
        if akhir != hari {
            self.db.execute(
                "UPDATE warga SET hari=hari+1, beruntun=CASE WHEN hari_akhir=?2-1 THEN beruntun+1 ELSE 1 END, hari_akhir=?2 WHERE id=?1",
                [id, hari],
            )?;
        }
        // Membuka halaman berkali-kali dalam setengah jam dihitung satu kunjungan.
        let kolom = match a {
            Aksi::Kunjungan if pergi > 1800 || kunjungan == 0 => "kunjungan=kunjungan+1,",
            Aksi::Kunjungan => "",
            Aksi::Komentar => "komentar=komentar+1,",
            Aksi::Pesan => "pesan=pesan+1,",
            Aksi::Story => "story=story+1,",
        };
        let malam = (a == Aksi::Kunjungan && !kolom.is_empty() && (jam >= 22 || jam < 4)) as i64;
        self.db.execute(&format!("UPDATE warga SET {kolom} malam=malam+?2, terlihat=?3 WHERE id=?1"), params![id, malam, t])?;
        self.db.execute("UPDATE kata SET dirawat=?2 WHERE warga=?1", [id, t])?;
        Ok(pergi)
    }

    // ---------- kata ----------

    pub fn kata_milik(&self, warga: i64) -> Result<Option<(i64, String)>> {
        self.db.query_row("SELECT id,tulis FROM kata WHERE warga=?1", [warga], |r| Ok((r.get(0)?, r.get(1)?))).optional()
    }

    /// Memeriksa tanpa menyimpan, supaya kata yang ditolak tidak meninggalkan warga kosong.
    pub fn cek_kata(&self, w: &str) -> Result<Option<Hasil>> {
        let b = match self.kamus.periksa(w) {
            Ok(b) => b,
            Err(e) => return Ok(Some(Hasil::Ditolak(e))),
        };
        if self.db.query_row("SELECT 1 FROM terlarang WHERE kunci=?1", [&b.kunci], |_| Ok(())).optional()?.is_some() {
            return Ok(Some(Hasil::Ditolak(Tolak::Kasar)));
        }
        self.db
            .query_row(
                "SELECT k.id,k.tulis,w.nama FROM kata k JOIN warga w ON w.id=k.warga WHERE k.kunci=?1 AND w.npc=0",
                [&b.kunci],
                |r| Ok(Hasil::Milik { id: r.get(0)?, kata: r.get(1)?, nama: r.get(2)? }),
            )
            .optional()
    }

    pub fn tambah_kata(&self, warga: i64, w: &str) -> Result<Hasil> {
        if let Some((id, kata)) = self.kata_milik(warga)? {
            return Ok(Hasil::Sudah { id, kata });
        }
        if let Some(h) = self.cek_kata(w)? {
            return Ok(h);
        }
        let Ok(b) = self.kamus.periksa(w) else { return Ok(Hasil::Ditolak(Tolak::Format)) };
        let tx = self.db.unchecked_transaction()?;
        tx.execute("DELETE FROM warga WHERE npc=1 AND id=(SELECT warga FROM kata WHERE kunci=?1)", [&b.kunci])?;
        let batas = if b.laut { PETAK_LAUT } else { PETAK };
        let cari = |tx: &rusqlite::Transaction| -> Result<Option<i64>> {
            let mut s = tx.prepare("SELECT petak FROM kata WHERE laut=?1 ORDER BY petak")?;
            let isi: std::collections::HashSet<i64> = s.query_map([b.laut], |r| r.get(0))?.collect::<Result<_>>()?;
            Ok((0..batas).find(|p| !isi.contains(p)))
        };
        let mut petak = cari(&tx)?;
        if petak.is_none() {
            // Desa penuh: warga contoh mengalah lebih dulu.
            tx.execute("DELETE FROM warga WHERE id=(SELECT w.id FROM warga w JOIN kata k ON k.warga=w.id WHERE w.npc=1 AND k.laut=?1 LIMIT 1)", [b.laut])?;
            petak = cari(&tx)?;
        }
        let Some(petak) = petak else { return Ok(Hasil::Penuh) };
        let tulis = w.trim().to_lowercase();
        tx.execute(
            "INSERT INTO kata(warga,kunci,tulis,akar,laut,petak,dirawat) VALUES(?1,?2,?3,?4,?5,?6,?7)",
            params![warga, b.kunci, tulis, b.akar, b.laut, petak, sekarang()],
        )?;
        let id = tx.last_insert_rowid();
        tx.commit()?;
        Ok(Hasil::Baru { id, kata: tulis })
    }

    /// Menjenguk kata orang lain: katanya sedikit segar, dan desa ingat siapa yang peduli.
    pub fn jenguk(&self, warga: i64, kata: i64) -> Result<bool> {
        let t = sekarang();
        let baru = self.db.execute(
            "INSERT INTO jenguk SELECT ?1,id,1,?3 FROM kata WHERE id=?2 AND warga<>?1
             ON CONFLICT(warga,kata) DO UPDATE SET jumlah=jumlah+1, akhir=?3 WHERE akhir<?3-600",
            params![warga, kata, t],
        )? > 0;
        if baru {
            self.db.execute("UPDATE kata SET dirawat=min(?2,dirawat+?3) WHERE id=?1", params![kata, t, HARI])?;
        }
        Ok(baru)
    }

    pub fn lapor(&self, kata: i64) -> Result<()> {
        self.db.execute("UPDATE kata SET laporan=laporan+1 WHERE id=?1", [kata]).map(|_| ())
    }

    pub fn daftar_laporan(&self) -> Result<Vec<Value>> {
        let mut s = self.db.prepare("SELECT k.id,k.tulis,w.nama,k.laporan FROM kata k JOIN warga w ON w.id=k.warga WHERE k.laporan>0 ORDER BY k.laporan DESC")?;
        let v = s.query_map([], |r| Ok(json!({"id":r.get::<_,i64>(0)?,"kata":r.get::<_,String>(1)?,"nama":r.get::<_,String>(2)?,"laporan":r.get::<_,i64>(3)?})))?.collect();
        v
    }

    /// Pemilik desa menghapus kata dan melarangnya muncul lagi.
    pub fn larang(&self, kata: i64) -> Result<bool> {
        self.db.execute("INSERT OR IGNORE INTO terlarang SELECT kunci FROM kata WHERE id=?1", [kata])?;
        Ok(self.db.execute("DELETE FROM kata WHERE id=?1", [kata])? > 0)
    }

    // ---------- yang terlihat di peta ----------

    pub fn peta(&self) -> Result<Vec<Value>> {
        let t = sekarang();
        let mut s = self.db.prepare(
            "SELECT k.id,k.tulis,k.kunci,k.akar,k.petak,k.dirawat,w.nama,w.npc,w.ig_id IS NOT NULL,w.terlihat,w.hari,w.beruntun,w.kunjungan,w.malam,w.komentar,w.story,
               (SELECT j.kata FROM jenguk j WHERE j.warga=w.id AND j.jumlah>=2 ORDER BY j.jumlah DESC,j.akhir DESC LIMIT 1),
               (SELECT coalesce(sum(j.jumlah),0) FROM jenguk j WHERE j.warga=w.id)
             FROM kata k JOIN warga w ON w.id=k.warga ORDER BY k.id",
        )?;
        let v = s
            .query_map([], |r| {
                let (kunci, npc): (String, bool) = (r.get(2)?, r.get(7)?);
                let n = |i| r.get::<_, i64>(i);
                let (terlihat, hari, beruntun, kunjungan, malam, komentar, story, peduli) = (n(9)?, n(10)?, n(11)?, n(12)?, n(13)?, n(14)?, n(15)?, n(17)?);
                let mut sifat = vec![];
                if !npc {
                    let ada = [
                        ("terkenal", komentar >= 5),
                        ("dermawan", story >= 2),
                        ("rajin", beruntun >= 3 || hari >= 7),
                        ("begadang", malam >= 3 && malam * 2 >= kunjungan),
                        ("peduli", peduli >= 10),
                        ("dirindukan", t - terlihat > 7 * HARI),
                    ];
                    sifat.extend(ada.iter().filter(|x| x.1).map(|x| x.0));
                }
                Ok(json!({
                    "id": n(0)?, "w": r.get::<_,String>(1)?, "k": if kunci.starts_with('~') { None } else { Some(&kunci) },
                    "r": r.get::<_,Option<String>>(3)?, "p": n(4)?,
                    "l": if npc { 100 } else { (100 - (t - n(5)?) * 92 / PUDAR).clamp(8, 100) },
                    "o": r.get::<_,String>(6)?, "npc": npc, "ig": r.get::<_,bool>(8)?,
                    "s": sifat, "lv": (hari / 3).min(3), "f": r.get::<_,Option<i64>>(16)?
                }))
            })?
            .collect();
        v
    }

    /// Semua yang diingat desa tentang satu warga. Hanya dikirim ke warga itu sendiri.
    pub fn ingatan(&self, id: i64) -> Result<Value> {
        let kata = self.kata_milik(id)?;
        let fav: Option<String> = self
            .db
            .query_row("SELECT k.tulis FROM jenguk j JOIN kata k ON k.id=j.kata WHERE j.warga=?1 ORDER BY j.jumlah DESC,j.akhir DESC LIMIT 1", [id], |r| r.get(0))
            .optional()?;
        self.db.query_row("SELECT nama,ig_id IS NOT NULL,hari,beruntun,kunjungan,malam,komentar,pesan,story FROM warga WHERE id=?1", [id], |r| {
            let n = |i| r.get::<_, i64>(i);
            Ok(json!({"o":r.get::<_,String>(0)?,"ig":r.get::<_,bool>(1)?,"hari":n(2)?,"beruntun":n(3)?,"kunjungan":n(4)?,"malam":n(5)?,
              "komentar":n(6)?,"pesan":n(7)?,"story":n(8)?,"id":kata.as_ref().map(|k|k.0),"w":kata.as_ref().map(|k|&k.1),"fav":fav}))
        })
    }
}

#[cfg(test)]
mod tes {
    use super::*;
    fn desa() -> Desa {
        Desa::buka(":memory:", 7, true).unwrap()
    }
    fn mundur(d: &Desa, id: i64, hari: i64) {
        d.db.execute("UPDATE warga SET terlihat=terlihat-?2, hari_akhir=hari_akhir-?3 WHERE id=?1", [id, hari * HARI, hari]).unwrap();
        d.db.execute("UPDATE kata SET dirawat=dirawat-?2 WHERE warga=?1", [id, hari * HARI]).unwrap();
    }
    fn lihat(d: &Desa, id: i64) -> Value {
        d.peta().unwrap().into_iter().find(|x| x["id"] == id).unwrap()
    }

    #[test]
    fn satu_orang_satu_kata() {
        let d = desa();
        let (a, b) = (d.warga_anonim(None).unwrap(), d.warga_anonim(None).unwrap());
        assert!(matches!(d.tambah_kata(a, "hujan").unwrap(), Hasil::Baru { .. }));
        assert!(matches!(d.tambah_kata(a, "kopi").unwrap(), Hasil::Sudah { .. }));
        assert!(matches!(d.tambah_kata(b, "rain").unwrap(), Hasil::Milik { .. }));
        // Kata milik warga contoh boleh diambil.
        assert!(matches!(d.tambah_kata(b, "rumah").unwrap(), Hasil::Baru { .. }));
    }

    #[test]
    fn pudar_lalu_hidup_lagi() {
        let d = desa();
        let a = d.warga_anonim(None).unwrap();
        d.ingat(a, Aksi::Kunjungan).unwrap();
        let Hasil::Baru { id, .. } = d.tambah_kata(a, "hujan").unwrap() else { panic!() };
        mundur(&d, a, 10);
        let x = lihat(&d, id);
        assert!(x["l"].as_i64().unwrap() < 40 && x["s"].to_string().contains("dirindukan"));
        assert!(d.ingat(a, Aksi::Kunjungan).unwrap() >= 10 * HARI);
        assert_eq!(lihat(&d, id)["l"], 100);
        assert_eq!(d.ingatan(a).unwrap()["beruntun"], 1);
    }

    #[test]
    fn perilaku_menjadi_sifat() {
        let d = desa();
        let a = d.warga_ig("9", Some("Raka.S")).unwrap();
        let Hasil::Baru { id, .. } = d.tambah_kata(a, "hujan").unwrap() else { panic!() };
        for _ in 0..3 {
            mundur(&d, a, 1);
            d.ingat(a, Aksi::Kunjungan).unwrap();
        }
        for _ in 0..5 {
            d.ingat(a, Aksi::Komentar).unwrap();
        }
        let x = lihat(&d, id);
        assert_eq!(x["o"], "raka.s");
        let s = x["s"].to_string();
        assert!(s.contains("terkenal") && s.contains("rajin"), "{s}");
    }

    #[test]
    fn favorit_dan_batas_jenguk() {
        let d = desa();
        let (a, b) = (d.warga_anonim(None).unwrap(), d.warga_anonim(None).unwrap());
        let Hasil::Baru { id: ka, .. } = d.tambah_kata(a, "hujan").unwrap() else { panic!() };
        let Hasil::Baru { id: kb, .. } = d.tambah_kata(b, "kopi").unwrap() else { panic!() };
        assert!(d.jenguk(a, kb).unwrap());
        assert!(!d.jenguk(a, kb).unwrap(), "belum 10 menit");
        assert!(!d.jenguk(a, ka).unwrap(), "kata sendiri");
        d.db.execute("UPDATE jenguk SET akhir=akhir-700", []).unwrap();
        assert!(d.jenguk(a, kb).unwrap());
        assert_eq!(lihat(&d, ka)["f"], kb);
    }

    #[test]
    fn anonim_bergabung_dan_hapus() {
        let d = desa();
        let a = d.warga_anonim(Some("raka")).unwrap();
        d.tambah_kata(a, "hujan").unwrap();
        let ig = d.warga_ig("7", Some("raka")).unwrap();
        assert_eq!(d.nama(ig).unwrap(), "raka");
        d.gabung(a, ig).unwrap();
        assert_eq!(d.kata_milik(ig).unwrap().unwrap().1, "hujan");
        let t = d.token(ig).unwrap();
        assert_eq!(d.dari_token(&t).unwrap(), Some(ig));
        d.hapus_warga(ig).unwrap();
        assert_eq!(d.dari_token(&t).unwrap(), None);
        assert!(d.cek_kata("hujan").unwrap().is_none());
    }

    #[test]
    fn desa_penuh() {
        let d = desa();
        let huruf = |n: usize| format!("kata{}{}", (b'a' + (n / 26) as u8) as char, (b'a' + (n % 26) as u8) as char);
        let mut penuh = 0;
        for i in 0..210 {
            let a = d.warga_anonim(None).unwrap();
            penuh += (d.tambah_kata(a, &huruf(i)).unwrap() == Hasil::Penuh) as i32;
        }
        let darat: i64 = d.db.query_row("SELECT count(*) FROM kata WHERE laut=0", [], |r| r.get(0)).unwrap();
        assert!(penuh > 0);
        assert_eq!(darat, PETAK);
    }
}
