# Panduan Praktis: Hidup di Lingkungan Git & GitHub (Vayulyn Learning Journal #00)

Dokumen ini adalah pegangan harian Anda untuk bekerja secara profesional di GitHub pada proyek **Vayulyn** (`DeAlNu/vayulyn`).

---

## 1. Peta Mental: 4 Area Kerja Git

Bayangkan Git punya 4 "meja kerja":
1. **Working Directory** (folder `d:\Projects\idmlikedownloader` di laptop Anda) — tempat Anda mengedit kode.
2. **Staging Area** (`git add`) — "keranjang belanja" berisi perubahan yang siap dikemas menjadi satu *commit*.
3. **Local Repository** (`git commit`) — brankas riwayat versi di laptop Anda (belum terkirim ke internet).
4. **Remote Repository** (`git push` ke `github.com/DeAlNu/vayulyn`) — salinan resmi di server GitHub.

---

## 2. Siklus Kerja Harian (Yang Akan Selalu Anda Pakai)

### A. Jangan Ngoding Langsung di `main` (Gunakan Branch!)
`main` selalu dijaga agar **selalu bisa di-build dan lulus test**. Setiap kali mau menambah fitur baru, buat cabang (*branch*) baru:

```powershell
# 1. Pastikan posisi di main dan versi terbaru
git checkout main
git pull origin main

# 2. Buat branch baru untuk fitur yang mau dikerjakan
git checkout -b feat/http-probe
```

### B. Cek Perubahan, Test, lalu Commit
```powershell
# Lihat file apa saja yang berubah
git status

# Lihat baris kode yang berubah secara detail
git diff

# Pastikan kode rapi & semua test lulus SEBELUM commit!
cargo fmt --all
cargo test --workspace

# Masukkan file yang ingin di-commit ke Staging Area
git add crates/core/src/probe.rs

# Simpan snapshot dengan format Conventional Commits (Bahasa Inggris)
git commit -m "feat(core): implement HTTP HEAD capability probe"
```

### C. Kirim ke GitHub & Buka Pull Request (PR)
```powershell
# Kirim branch Anda ke GitHub
git push -u origin feat/http-probe

# (Opsional via GitHub CLI) Buat Pull Request agar GitHub Actions CI otomatis mengecek kode Anda!
gh pr create --title "feat(core): implement HTTP HEAD capability probe" --body "Adds initial HTTP capability probing to vayulyn-core."
```
Setelah lampu **CI berwarna hijau** di GitHub, Anda klik **Merge Pull Request**, lalu kembali ke `main`:
```powershell
git checkout main
git pull origin main
git branch -d feat/http-probe
```

---

## 3. Kamus *Conventional Commits* (Standar Global)

Gunakan awalan berikut agar riwayat GitHub Anda terlihat rapi seperti proyek *open-source* papan atas:

| Prefix | Kapan Dipakai | Contoh |
| :--- | :--- | :--- |
| `feat:` | Menambah fitur baru | `feat(core): add dynamic in-half segment bisection` |
| `fix:` | Memperbaiki bug | `fix(sanitizer): strip trailing dots on Windows filenames` |
| `docs:` | Mengubah dokumentasi saja | `docs(readme): update Indonesian translation` |
| `refactor:` | Merapikan kode tanpa ubah perilaku | `refactor(core): extract segment state into dedicated module` |
| `test:` | Menambah/memperbaiki unit test | `test(core): add edge cases for tiny file segmentation` |
| `chore:` | Tugas tooling, CI, dependency | `chore(ci): add clippy and rustfmt checks` |

---

## 4. Aturan Identitas Solo Contributor (`DeAlNu`)

Pastikan seluruh commit hanya menggunakan akun GitHub Anda (`DeAlNu`):
```powershell
# Cek identitas Git yang aktif kapan saja:
git config --list | Select-String "user."
```
Harus selalu menampilkan:
- `user.name=DeAlNu`
- `user.email=129713355+DeAlNu@users.noreply.github.com`
