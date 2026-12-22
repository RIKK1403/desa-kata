# Desa Kata

Satu orang, satu kata, dan desa mengingat perilaku warganya. Server Rust + SQLite, satu program untuk halaman, desa bersama, dan bot DM Instagram.

## 1. Coba di laptop

1. Pasang Rust dari https://rustup.rs
2. Di folder ini jalankan `cargo run --release`
3. Buka http://localhost:8080

Instagram boleh dikosongkan. Desanya tetap jalan.

## 2. Pasang online

Butuh hosting yang bisa menjalankan Docker atau program sendiri, **punya disk permanen**, dan HTTPS. Netlify tidak bisa, karena hanya untuk halaman statis.

- Pasang disk di `/data`. Tanpa itu, semua ingatan hilang tiap kali server dibuat ulang.
- Jalankan satu server saja, karena SQLite tidak dibagi antar server.
- Isi variabel dari `.env.example` di pengaturan hosting. `ALAMAT` diisi alamat https-nya.
- Kalau hosting memakai proxy, isi `KEPALA_IP` dengan nama header IP pengunjung.

## 3. Sambungkan Instagram

Menu di Meta bisa berubah, jadi ikuti dokumentasinya kalau namanya berbeda.

1. Ubah akun Instagram jadi Professional (Business atau Creator) dan pastikan publik.
2. Buat aplikasi di https://developers.facebook.com lalu tambahkan Instagram API with Instagram Login.
3. Izin yang dipakai: `instagram_business_basic`, `instagram_business_manage_messages`, `instagram_business_manage_comments`.
4. Buat token untuk akunmu. Isi `IG_TOKEN`, `IG_APP_SECRET`, dan `IG_USERNAME`.
5. Webhook: alamat `https://ALAMATMU/webhook/instagram`, token verifikasi sama dengan `IG_VERIFY_TOKEN`, langganan `messages` dan `comments`.
6. Isi alamat kebijakan privasi: `https://ALAMATMU/privasi`. Baca dulu isinya dan sesuaikan.
7. Ubah aplikasi ke mode Live, lalu ajukan App Review.

Token berlaku 60 hari dan diperpanjang otomatis tiap minggu.

## Alur

- DM `desa` atau `village`: bot membalas dengan link masuk pribadi.
- DM `desa hujan`: katanya langsung jadi, link masuk ikut dikirim.
- DM lain diabaikan bot, supaya obrolan bisnis tidak terganggu.
- Bot tidak bisa menyapa follower baru duluan. Instagram tidak mengirim notifikasi follow ke aplikasi.

## Yang diingat

| Perilaku | Akibat di desa |
|---|---|
| Komentar 5 kali | Terkenal: berbintang, sebagian warga mengikutinya |
| Balas Story 2 kali | Dermawan: ada tanda hati |
| Datang 3 hari beruntun, atau 7 hari total | Rajin |
| Tiap 3 hari berkunjung | Bangunannya membesar, sampai 3 tingkat |
| Sering datang jam 22 sampai 4 | Suka begadang: hanya jalan-jalan saat malam |
| Menjenguk kata yang sama 2 kali | Warganya sering berjalan ke sana |
| Menjenguk 10 kali | Peduli |
| Menghilang lebih dari 7 hari | Dirindukan: warga lain menyebut namanya |
| Menghilang 14 hari | Katanya hampir pudar, hidup lagi saat pemiliknya kembali |

## Mengurus kata yang dilaporkan

    curl -H "x-kunci-admin: KUNCIMU" https://ALAMATMU/api/admin/laporan
    curl -X POST -H "x-kunci-admin: KUNCIMU" -H "content-type: application/json" -d '{"id":12}' https://ALAMATMU/api/admin/larang

Perintah kedua menghapus kata itu dan melarangnya muncul lagi.

## Batas

192 kata di darat dan 16 di laut. Kata warga contoh boleh diambil pengunjung.

Tes: `cargo test`
