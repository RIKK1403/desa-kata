mod ingatan;
mod instagram;
mod kata;

use axum::{
    body::Bytes,
    extract::{ConnectInfo, Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{Html, IntoResponse, Redirect, Response},
    routing::{get, post},
    Json, Router,
};
use ingatan::{sekarang, sidik, Aksi, Desa, Hasil};
use kata::Tolak;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    net::SocketAddr,
    sync::{atomic::{AtomicI64, Ordering}, Arc, Mutex},
    time::Duration,
};

pub struct Atur {
    pub alamat: String,
    pub ig_api: String,
    pub ig_oauth: String,
    pub ig_token: Option<String>,
    pub ig_rahasia: Option<String>,
    pub ig_verifikasi: Option<String>,
    pub ig_nama: Option<String>,
    pub kata_kunci: Vec<String>,
    pub sapa_semua: bool,
    pub kepala_ip: Option<String>,
    pub kunci_admin: Option<String>,
    pub kontak: String,
}

pub struct Isi {
    pub desa: Mutex<Desa>,
    pub atur: Atur,
    pub http: reqwest::Client,
    versi: AtomicI64,
    laju: Mutex<HashMap<String, (i64, u32)>>,
}
pub type App = Arc<Isi>;

impl Isi {
    /// Memberi tahu halaman yang terbuka bahwa ada yang baru.
    pub fn berubah(&self) {
        self.versi.fetch_add(1, Ordering::Relaxed);
    }
    fn boleh(&self, kunci: String, batas: u32) -> bool {
        let jam = sekarang() / 3600;
        let mut m = self.laju.lock().unwrap();
        if m.len() > 20_000 {
            m.retain(|_, v| v.0 == jam);
        }
        let v = m.entry(kunci).or_insert((jam, 0));
        if v.0 != jam {
            *v = (jam, 0);
        }
        v.1 += 1;
        v.1 <= batas
    }
}

struct Galat(rusqlite::Error);
impl From<rusqlite::Error> for Galat {
    fn from(e: rusqlite::Error) -> Self {
        Self(e)
    }
}
impl IntoResponse for Galat {
    fn into_response(self) -> Response {
        eprintln!("Basis data: {}", self.0);
        (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"kode":"galat"}))).into_response()
    }
}
type R = Result<Response, Galat>;

fn kue(h: &HeaderMap) -> Option<String> {
    h.get(header::COOKIE)?.to_str().ok()?.split(';').find_map(|c| c.trim().strip_prefix("warga=").map(Into::into))
}
fn pasang_kue(app: &App, t: &str, umur: i64) -> String {
    let aman = if app.atur.alamat.starts_with("https") { "; Secure" } else { "" };
    format!("warga={t}; Path=/; HttpOnly; SameSite=Lax; Max-Age={umur}{aman}")
}
const SETAHUN: i64 = 365 * 86_400;

fn ip(app: &App, h: &HeaderMap, a: SocketAddr) -> String {
    let k = app.atur.kepala_ip.as_ref().and_then(|k| h.get(k)).and_then(|v| v.to_str().ok());
    k.and_then(|v| v.split(',').next_back()).map(|v| v.trim().to_string()).unwrap_or_else(|| a.ip().to_string())
}
fn terlalu_cepat() -> Response {
    (StatusCode::TOO_MANY_REQUESTS, Json(json!({"kode":"pelan"}))).into_response()
}

async fn halaman() -> impl IntoResponse {
    ([(header::CACHE_CONTROL, "no-cache"), (header::REFERRER_POLICY, "same-origin"), (header::X_FRAME_OPTIONS, "DENY")], Html(include_str!("../web/index.html")))
}

async fn privasi(State(app): State<App>) -> impl IntoResponse {
    let kontak = app.atur.kontak.replace('&', "&amp;").replace('<', "&lt;");
    Html(include_str!("../web/privasi.html").replace("{{KONTAK}}", &kontak))
}

#[derive(Deserialize)]
struct Lihat {
    v: Option<i64>,
}
async fn desa_handler(State(app): State<App>, Query(q): Query<Lihat>) -> R {
    // Kata memudar pelan-pelan, jadi versi ikut maju tiap 10 menit.
    let v = app.versi.load(Ordering::Relaxed) * 1_000_000 + sekarang() / 600 % 1_000_000;
    if q.v == Some(v) {
        return Ok(StatusCode::NO_CONTENT.into_response());
    }
    let kata = app.desa.lock().unwrap().peta()?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(json!({"v": v, "kata": kata, "ig": app.atur.ig_nama}))).into_response())
}

async fn aku(State(app): State<App>, h: HeaderMap) -> R {
    let d = app.desa.lock().unwrap();
    let Some(id) = kue(&h).map(|t| d.dari_token(&t)).transpose()?.flatten() else {
        return Ok(Json(Value::Null).into_response());
    };
    let pergi = d.ingat(id, Aksi::Kunjungan)?;
    let mut v = d.ingatan(id)?;
    v["pergi"] = json!(pergi / 86_400);
    drop(d);
    app.berubah();
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(v)).into_response())
}

async fn hapus_aku(State(app): State<App>, h: HeaderMap) -> R {
    let d = app.desa.lock().unwrap();
    if let Some(id) = kue(&h).map(|t| d.dari_token(&t)).transpose()?.flatten() {
        d.hapus_warga(id)?;
    }
    drop(d);
    app.berubah();
    Ok(([(header::SET_COOKIE, pasang_kue(&app, "", 0))], Json(json!({"kode":"terhapus"}))).into_response())
}

#[derive(Deserialize)]
struct Sumbang {
    kata: String,
    nama: Option<String>,
}
async fn sumbang(State(app): State<App>, ConnectInfo(a): ConnectInfo<SocketAddr>, h: HeaderMap, Json(s): Json<Sumbang>) -> R {
    if !app.boleh(format!("kata:{}", ip(&app, &h, a)), 40) {
        return Ok(terlalu_cepat());
    }
    let d = app.desa.lock().unwrap();
    let lama = kue(&h).map(|t| d.dari_token(&t)).transpose()?.flatten();
    let mut baru = None;
    let hasil = match (lama, d.cek_kata(&s.kata)?) {
        (Some(w), _) => d.tambah_kata(w, &s.kata)?,
        (None, Some(x)) => x,
        (None, None) => {
            let nama = match s.nama.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
                None => None,
                Some(n) => match d.rapikan_nama(n) {
                    Some(n) => Some(n),
                    None => return Ok(Json(json!({"kode":"nama"})).into_response()),
                },
            };
            let w = d.warga_anonim(nama.as_deref())?;
            let r = d.tambah_kata(w, &s.kata)?;
            if matches!(r, Hasil::Baru { .. }) {
                d.ingat(w, Aksi::Kunjungan)?;
                baru = Some(d.token(w)?);
            } else {
                d.hapus_warga(w)?;
            }
            r
        }
    };
    if let (Some(w), Hasil::Milik { id, .. }) = (lama, &hasil) {
        d.jenguk(w, *id)?;
    }
    drop(d);
    app.berubah();
    let v = match hasil {
        Hasil::Baru { id, kata } => json!({"kode":"baru","id":id,"kata":kata}),
        Hasil::Milik { id, kata, nama } => json!({"kode":"milik","id":id,"kata":kata,"nama":nama}),
        Hasil::Sudah { id, kata } => json!({"kode":"sudah","id":id,"kata":kata}),
        Hasil::Penuh => json!({"kode":"penuh"}),
        Hasil::Ditolak(Tolak::Kasar) => json!({"kode":"kasar"}),
        Hasil::Ditolak(Tolak::Acak) => json!({"kode":"acak"}),
        Hasil::Ditolak(Tolak::Format) => json!({"kode":"format"}),
    };
    let mut r = Json(v).into_response();
    if let Some(t) = baru {
        r.headers_mut().insert(header::SET_COOKIE, pasang_kue(&app, &t, SETAHUN).parse().unwrap());
    }
    Ok(r)
}

#[derive(Deserialize)]
struct Pilih {
    id: i64,
}
async fn jenguk(State(app): State<App>, h: HeaderMap, Json(p): Json<Pilih>) -> R {
    let d = app.desa.lock().unwrap();
    let Some(w) = kue(&h).map(|t| d.dari_token(&t)).transpose()?.flatten() else {
        return Ok(Json(json!({"kode":"tamu"})).into_response());
    };
    let ok = d.jenguk(w, p.id)?;
    drop(d);
    app.berubah();
    Ok(Json(json!({"kode": if ok {"segar"} else {"nanti"}})).into_response())
}
async fn lapor(State(app): State<App>, ConnectInfo(a): ConnectInfo<SocketAddr>, h: HeaderMap, Json(p): Json<Pilih>) -> R {
    let i = ip(&app, &h, a);
    if !app.boleh(format!("lapor:{i}"), 10) {
        return Ok(terlalu_cepat());
    }
    // Satu alamat hanya dihitung sekali per kata per jam.
    if app.boleh(format!("lapor:{i}:{}", p.id), 1) {
        app.desa.lock().unwrap().lapor(p.id)?;
    }
    Ok(Json(json!({"kode":"dicatat"})).into_response())
}

fn admin(app: &App, h: &HeaderMap) -> bool {
    let kirim = h.get("x-kunci-admin").and_then(|v| v.to_str().ok()).unwrap_or_default();
    app.atur.kunci_admin.as_ref().is_some_and(|k| sidik(k) == sidik(kirim))
}
async fn laporan(State(app): State<App>, h: HeaderMap) -> R {
    if !admin(&app, &h) {
        return Ok(StatusCode::NOT_FOUND.into_response());
    }
    Ok(Json(app.desa.lock().unwrap().daftar_laporan()?).into_response())
}
async fn larang(State(app): State<App>, h: HeaderMap, Json(p): Json<Pilih>) -> R {
    if !admin(&app, &h) {
        return Ok(StatusCode::NOT_FOUND.into_response());
    }
    let ok = app.desa.lock().unwrap().larang(p.id)?;
    app.berubah();
    Ok(Json(json!({"terhapus": ok})).into_response())
}

/// Link pribadi dari DM.
async fn masuk(State(app): State<App>, Path(t): Path<String>, h: HeaderMap) -> R {
    let d = app.desa.lock().unwrap();
    let Some(w) = d.dari_token(&t)? else { return Ok(Redirect::to("/#kedaluwarsa").into_response()) };
    if let Some(a) = kue(&h).map(|t| d.dari_token(&t)).transpose()?.flatten() {
        d.gabung(a, w)?;
    }
    drop(d);
    app.berubah();
    Ok(([(header::SET_COOKIE, pasang_kue(&app, &t, SETAHUN)), (header::REFERRER_POLICY, "no-referrer".into())], Redirect::to("/")).into_response())
}

async fn jabat(State(app): State<App>, Query(q): Query<HashMap<String, String>>) -> Response {
    let cocok = app.atur.ig_verifikasi.is_some() && q.get("hub.verify_token") == app.atur.ig_verifikasi.as_ref();
    match (cocok, q.get("hub.challenge")) {
        (true, Some(c)) => c.clone().into_response(),
        _ => StatusCode::FORBIDDEN.into_response(),
    }
}
async fn webhook(State(app): State<App>, h: HeaderMap, b: Bytes) -> StatusCode {
    let Some(r) = &app.atur.ig_rahasia else { return StatusCode::SERVICE_UNAVAILABLE };
    let tanda = h.get("x-hub-signature-256").and_then(|v| v.to_str().ok()).unwrap_or_default();
    if !instagram::tanda_sah(r, &b, tanda) {
        return StatusCode::FORBIDDEN;
    }
    let Ok(v) = serde_json::from_slice(&b) else { return StatusCode::BAD_REQUEST };
    tokio::spawn(instagram::terima(app, v));
    StatusCode::OK
}

/// Membaca .env sederhana (KUNCI=nilai) tanpa menimpa variabel yang sudah ada.
fn muat_env() {
    for b in std::fs::read_to_string(".env").unwrap_or_default().lines() {
        if let Some((k, v)) = b.trim().split_once('=').filter(|x| !x.0.starts_with('#')) {
            if std::env::var_os(k.trim()).is_none() {
                std::env::set_var(k.trim(), v.trim().trim_matches('"'));
            }
        }
    }
}

fn main() {
    muat_env();
    tokio::runtime::Runtime::new().unwrap().block_on(jalan());
}

async fn jalan() {
    let e = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let port = e("PORT").unwrap_or("8080".into());
    let atur = Atur {
        alamat: e("ALAMAT").unwrap_or(format!("http://localhost:{port}")).trim_end_matches('/').into(),
        ig_api: e("IG_API").unwrap_or("https://graph.instagram.com/v25.0".into()),
        ig_oauth: e("IG_OAUTH").unwrap_or("https://graph.instagram.com".into()),
        ig_token: e("IG_TOKEN"),
        ig_rahasia: e("IG_APP_SECRET"),
        ig_verifikasi: e("IG_VERIFY_TOKEN"),
        ig_nama: e("IG_USERNAME"),
        kata_kunci: e("KATA_KUNCI").unwrap_or("desa,village".into()).split(',').map(|x| x.trim().to_lowercase()).collect(),
        sapa_semua: e("SAPA_SEMUA").as_deref() == Some("1"),
        kepala_ip: e("KEPALA_IP"),
        kunci_admin: e("KUNCI_ADMIN").filter(|k| k.len() >= 12),
        kontak: e("KONTAK").unwrap_or("(isi KONTAK di .env)".into()),
    };
    let desa = Desa::buka(
        &e("BASIS_DATA").unwrap_or("desa.db".into()),
        e("GESER_JAM").and_then(|x| x.parse().ok()).unwrap_or(7),
        e("WARGA_CONTOH").as_deref() != Some("0"),
    )
    .expect("basis data tidak bisa dibuka");
    let app: App = Arc::new(Isi {
        desa: Mutex::new(desa),
        http: reqwest::Client::builder().timeout(Duration::from_secs(15)).build().unwrap(),
        versi: AtomicI64::new(sekarang()),
        laju: Default::default(),
        atur,
    });
    println!("Instagram: {}", if app.atur.ig_token.is_some() && app.atur.ig_rahasia.is_some() { "tersambung" } else { "belum diatur, desa tetap jalan" });
    tokio::spawn(instagram::rawat(app.clone()));
    let r = Router::new()
        .route("/", get(halaman))
        .route("/privasi", get(privasi))
        .route("/m/{t}", get(masuk))
        .route("/api/desa", get(desa_handler))
        .route("/api/aku", get(aku).delete(hapus_aku))
        .route("/api/kata", post(sumbang))
        .route("/api/jenguk", post(jenguk))
        .route("/api/lapor", post(lapor))
        .route("/api/admin/laporan", get(laporan))
        .route("/api/admin/larang", post(larang))
        .route("/webhook/instagram", get(jabat).post(webhook))
        .with_state(app);
    let l = tokio::net::TcpListener::bind(format!("0.0.0.0:{port}")).await.expect("port sudah dipakai");
    println!("Desa Kata berjalan di http://localhost:{port}");
    axum::serve(l, r.into_make_service_with_connect_info::<SocketAddr>())
        .with_graceful_shutdown(async { let _ = tokio::signal::ctrl_c().await; })
        .await
        .unwrap();
}
