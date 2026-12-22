//! Pintu masuk Instagram. Semuanya berawal dari DM: orang mengirim "desa",
//! bot membalas dengan link pribadi. Instagram tidak pernah memberi tahu
//! aplikasi soal follower baru, jadi bot tidak bisa menyapa duluan.
use crate::{ingatan::{sekarang, sidik, Aksi, Hasil, HARI}, kata::Tolak, App};
use hmac::{Hmac, Mac};
use serde_json::{json, Value};
use sha2::Sha256;
use std::time::Duration;

pub fn tanda_sah(rahasia: &str, badan: &[u8], kepala: &str) -> bool {
    let Some(h) = kepala.strip_prefix("sha256=").and_then(|h| hex::decode(h).ok()) else { return false };
    let mut m = Hmac::<Sha256>::new_from_slice(rahasia.as_bytes()).unwrap();
    m.update(badan);
    m.verify_slice(&h).is_ok()
}

#[derive(Debug, PartialEq)]
enum Maksud {
    Masuk { inggris: bool },
    Beri { inggris: bool, kata: String },
    Lain,
}

/// "desa" minta link, "desa hujan" langsung memberi kata. Kalimat biasa diabaikan
/// supaya obrolan bisnis di DM tidak diganggu bot.
fn baca(teks: &str, kunci: &[String]) -> Maksud {
    let t: Vec<&str> = teks
        .split_whitespace()
        .map(|x| x.trim_matches(|c: char| !c.is_alphanumeric()))
        .filter(|x| !x.is_empty())
        .collect();
    let Some(a) = t.first().map(|a| a.to_lowercase()) else { return Maksud::Lain };
    if !kunci.contains(&a) || t.len() > 2 {
        return Maksud::Lain;
    }
    let inggris = a != "desa";
    match t.get(1) {
        Some(k) => Maksud::Beri { inggris, kata: k.to_string() },
        None => Maksud::Masuk { inggris },
    }
}

fn balasan(h: &Hasil, en: bool, link: &str) -> String {
    let p = |i: String, e: String| if en { e } else { i };
    let inti = match h {
        Hasil::Baru { kata, .. } => p(format!("\"{kata}\" sekarang milikmu dan sudah hidup di desa."), format!("\"{kata}\" is yours now, and it is alive in the village.")),
        Hasil::Sudah { kata, .. } => p(format!("Kamu sudah punya kata \"{kata}\". Satu orang satu kata."), format!("You already own \"{kata}\". One word per person.")),
        Hasil::Milik { kata, nama, .. } => p(format!("\"{kata}\" sudah milik @{nama}. Pilih kata lain, balas dengan: desa (katamu)"), format!("\"{kata}\" already belongs to @{nama}. Pick another one, reply with: village (your word)")),
        Hasil::Ditolak(Tolak::Kasar) => p("Kata itu kena filter. Coba kata lain yang ramah untuk semua warga.".into(), "That word was filtered out. Try one that is kind to every resident.".into()),
        Hasil::Ditolak(_) => p("Cukup satu kata yang ada artinya, tanpa angka.".into(), "Just one meaningful word, no numbers.".into()),
        Hasil::Penuh => p("Desanya sedang penuh.".into(), "The village is full right now.".into()),
    };
    p(format!("{inti}\n\nMasuk ke desa: {link}\nLink ini khusus untukmu, jangan dibagikan."), format!("{inti}\n\nEnter the village: {link}\nThis link is only for you, please don't share it."))
}

fn sambutan(en: bool, link: &str, basis: &str, punya: Option<&str>) -> String {
    match (en, punya) {
        (false, Some(k)) => format!("Selamat pulang! \"{k}\" hidup lagi di desa.\n\nMasuk: {link}\nLink ini khusus untukmu, jangan dibagikan."),
        (true, Some(k)) => format!("Welcome home! \"{k}\" is alive again in the village.\n\nEnter: {link}\nThis link is only for you, please don't share it."),
        (false, None) => format!("Selamat datang di Desa Kata! Satu orang satu kata, dan kata itu jadi nyata di desa.\n\nMasuk tanpa password: {link}\nLink ini khusus untukmu, jangan dibagikan.\n\nAtau langsung balas: desa hujan\n\nUsername kamu tampil sebagai nama warga, dan kunjunganmu diingat. Info dan hapus data: {basis}/privasi"),
        (true, None) => format!("Welcome to Wordhaven! One person, one word, and the word becomes real in the village.\n\nEnter, no password: {link}\nThis link is only for you, please don't share it.\n\nOr just reply: village rain\n\nYour username shows as your resident name, and your visits are remembered. Info and deletion: {basis}/privasi"),
    }
}

/// Menerima satu kiriman webhook yang tanda tangannya sudah dicek.
pub async fn terima(app: App, v: Value) {
    for e in v["entry"].as_array().into_iter().flatten() {
        let akun = e["id"].as_str().unwrap_or_default();
        for m in e["messaging"].as_array().into_iter().flatten() {
            if let Err(x) = pesan(&app, akun, m).await {
                eprintln!("DM gagal diproses: {x}");
            }
        }
        for c in e["changes"].as_array().into_iter().flatten().filter(|c| c["field"] == "comments") {
            if let Err(x) = komentar(&app, akun, &c["value"]) {
                eprintln!("Komentar gagal diproses: {x}");
            }
        }
    }
}

type Galat = Box<dyn std::error::Error + Send + Sync>;

/// Komentar tidak membuka pintu. Ia hanya diingat kalau orangnya sudah jadi warga.
fn komentar(app: &App, akun: &str, v: &Value) -> Result<(), Galat> {
    let (Some(id), Some(dari)) = (v["id"].as_str(), v["from"]["id"].as_str()) else { return Ok(()) };
    let d = app.desa.lock().unwrap();
    if dari == akun || !d.peristiwa_baru(&format!("k:{id}"))? {
        return Ok(());
    }
    if let Some(w) = d.cari_ig(dari)? {
        d.ingat(w, Aksi::Komentar)?;
        drop(d);
        app.berubah();
    }
    Ok(())
}

async fn pesan(app: &App, akun: &str, m: &Value) -> Result<(), Galat> {
    let (p, Some(dari)) = (&m["message"], m["sender"]["id"].as_str()) else { return Ok(()) };
    let Some(mid) = p["mid"].as_str() else { return Ok(()) };
    if dari == akun || p["is_echo"] == true || p["is_deleted"] == true {
        return Ok(());
    }
    let story = p["reply_to"]["story"].is_object();
    let teks = p["text"].as_str().unwrap_or_default();
    let mut maksud = baca(teks, &app.atur.kata_kunci);
    let kenal = {
        let d = app.desa.lock().unwrap();
        if !d.peristiwa_baru(&format!("m:{mid}"))? {
            return Ok(());
        }
        let k = d.cari_ig(dari)?;
        if let Some(w) = k {
            d.ingat(w, if story { Aksi::Story } else { Aksi::Pesan })?;
        }
        k
    };
    if kenal.is_some() {
        app.berubah();
    } else if maksud == Maksud::Lain && app.atur.sapa_semua && !story {
        maksud = Maksud::Masuk { inggris: false };
    }
    if maksud == Maksud::Lain {
        return Ok(());
    }
    let nama = if kenal.is_none() { username(app, dari).await } else { None };
    let teks = {
        let d = app.desa.lock().unwrap();
        let w = d.warga_ig(dari, nama.as_deref())?;
        if kenal.is_none() {
            d.ingat(w, Aksi::Pesan)?;
        }
        let link = format!("{}/m/{}", app.atur.alamat, d.token(w)?);
        match maksud {
            Maksud::Beri { inggris, kata } => balasan(&d.tambah_kata(w, &kata)?, inggris, &link),
            Maksud::Masuk { inggris } => sambutan(inggris, &link, &app.atur.alamat, d.kata_milik(w)?.map(|k| k.1).as_deref()),
            Maksud::Lain => return Ok(()),
        }
    };
    app.berubah();
    kirim(app, dari, &teks).await
}

fn kunci_akses(app: &App) -> Option<String> {
    let awal = app.atur.ig_token.clone()?;
    let d = app.desa.lock().unwrap();
    // Token hasil perpanjangan dipakai selama berasal dari token .env yang sama.
    Some(match (d.catatan("token_asal"), d.catatan("token")) {
        (Some(a), Some(t)) if a == sidik(&awal) => t,
        _ => awal,
    })
}

async fn username(app: &App, id: &str) -> Option<String> {
    let t = kunci_akses(app)?;
    let v: Value = app.http.get(format!("{}/{id}?fields=username", app.atur.ig_api)).bearer_auth(t).send().await.ok()?.json().await.ok()?;
    v["username"].as_str().map(Into::into)
}

async fn kirim(app: &App, ke: &str, teks: &str) -> Result<(), Galat> {
    let Some(t) = kunci_akses(app) else { return Err("IG_TOKEN belum diisi".into()) };
    let badan = json!({"recipient": {"id": ke}, "message": {"text": teks}});
    for coba in 0..3 {
        let r = app.http.post(format!("{}/me/messages", app.atur.ig_api)).bearer_auth(&t).json(&badan).send().await;
        match r {
            Ok(r) if r.status().is_success() => return Ok(()),
            // Hanya coba ulang kalau pesannya pasti belum terkirim.
            Ok(r) if r.status().as_u16() == 503 || r.status().as_u16() == 429 => {}
            Ok(r) => return Err(format!("Instagram menolak ({}): {}", r.status(), r.text().await.unwrap_or_default()).into()),
            Err(e) if e.is_connect() => {}
            Err(e) => return Err(e.without_url().into()),
        }
        tokio::time::sleep(Duration::from_secs(1 << coba)).await;
    }
    Err("Instagram tidak bisa dihubungi".into())
}

/// Dijalankan di latar: mendaftarkan webhook dan memperpanjang token 60 hari tiap minggu.
pub async fn rawat(app: App) {
    let Some(awal) = app.atur.ig_token.clone() else { return };
    let t = kunci_akses(&app).unwrap();
    match app.http.post(format!("{}/me/subscribed_apps?subscribed_fields=messages,comments", app.atur.ig_api)).bearer_auth(&t).send().await {
        Ok(r) if r.status().is_success() => println!("Webhook Instagram terdaftar (messages, comments)."),
        Ok(r) => eprintln!("Webhook belum terdaftar ({}): {}", r.status(), r.text().await.unwrap_or_default()),
        Err(e) => eprintln!("Instagram tidak bisa dihubungi: {}", e.without_url()),
    }
    loop {
        let (sama, akhir) = {
            let d = app.desa.lock().unwrap();
            (d.catatan("token_asal") == Some(sidik(&awal)), d.catatan("token_pada").and_then(|x| x.parse().ok()).unwrap_or(0))
        };
        if !sama {
            let d = app.desa.lock().unwrap();
            let _ = d.catat("token", &awal).and_then(|_| d.catat("token_asal", &sidik(&awal))).and_then(|_| d.catat("token_pada", &sekarang().to_string()));
        } else if sekarang() - akhir > 7 * HARI {
            let t = kunci_akses(&app).unwrap();
            let r = app.http.get(format!("{}/refresh_access_token", app.atur.ig_oauth)).query(&[("grant_type", "ig_refresh_token"), ("access_token", &t)]).send().await;
            if let Ok(v) = match r { Ok(r) => r.json::<Value>().await, Err(e) => Err(e) } {
                if let Some(baru) = v["access_token"].as_str() {
                    let d = app.desa.lock().unwrap();
                    let _ = d.catat("token", baru).and_then(|_| d.catat("token_pada", &sekarang().to_string()));
                    println!("Token Instagram diperpanjang.");
                } else {
                    eprintln!("Token Instagram gagal diperpanjang: {}", v["error"]["message"]);
                }
            }
        }
        tokio::time::sleep(Duration::from_secs(6 * 3600)).await;
    }
}

#[cfg(test)]
mod tes {
    use super::*;
    #[test]
    fn maksud_dm() {
        let k = vec!["desa".to_string(), "village".to_string()];
        assert_eq!(baca("Desa!", &k), Maksud::Masuk { inggris: false });
        assert_eq!(baca("village  Rain ☔", &k), Maksud::Beri { inggris: true, kata: "Rain".into() });
        for x in ["halo, berapa harga bikin website?", "desa saya bagus banget", "", "🔥"] {
            assert_eq!(baca(x, &k), Maksud::Lain, "{x}");
        }
    }
    #[test]
    fn balasan_muat() {
        let link = format!("https://desa.vibebuild.store/m/{}", "a".repeat(48));
        for en in [true, false] {
            assert!(sambutan(en, &link, "https://desa.vibebuild.store", None).len() <= 1000);
        }
    }
}
