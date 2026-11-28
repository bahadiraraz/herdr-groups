# herdr-core (hc) ile Claude ajanlarını arka planda çalıştırma

Alp için kısa rehber. Amaç: ajanlar Herdr penceresinde değil, arka planda
(herdr-core'da) yaşasın. Ekranda yalnız baktığın ajan çizilir; makine daha az
ısınır, uygulamayı kapatsan da ajanlar çalışmaya devam eder.

## 1. Kurulum

```sh
curl -fsSL https://releases.herdr.dev/core/install.sh | sh
hc --version        # 0.1.20 ya da üstü
```

Core'u bir Claude oturumunun **içinden** başlatma (aşağıda neden). Herdr
uygulamasını açman ya da normal bir terminalde `hc ls` çalıştırman yeter.

## 2. Temel komutlar

```sh
hc ls                          # canlı terminaller
hc run --bg --name web bun dev # arka planda başlat
hc read web --lines 60         # ekranı + geçmişi oku
hc attach web                  # devral (çıkış: Ctrl+\)
hc send web "metin"            # yaz ve Enter
hc keys web ctrl+c             # tuş gönder
hc wait web                    # bitene/boşa düşene kadar bekle (sleep döngüsü yerine)
hc kill web && hc rm web       # kapat ve listeden sil
```

## 3. Claude Code'u hc'de çalıştırmak

```sh
hc run --bg --no-parent --name api --cwd ~/projeler/api -- \
  claude --dangerously-skip-permissions --model claude-opus-5-5 "İlk görev buraya"
```

- `--no-parent`: önemli. Bir ajanın içinden başlatırsan, varsayılanda başlatan
  bitince yeni ajan da ölür.
- `--dangerously-skip-permissions` her başlatmada verilmeli; `--resume` bunu
  geri getirmez.
- Durum (working / idle / done / blocked) Claude Code'dan kendiliğinden gelir:
  `hc get api` ya da `hc ls`.
- Klasörde ilk kez açılıyorsa "trust this folder" sorusu çıkar:
  `hc keys api down enter`.
- **Tuzak:** Core bir Claude oturumundan başlatılmışsa Claude, ortamdan gelen
  `CLAUDE_CODE_CHILD_SESSION` yüzünden konuşma kaydını **tutmaz** (ekranda
  "Transcript saving is off" yazar) ve `--resume` çalışmaz. Çözüm: core'u
  normal terminalden/Herdr uygulamasından başlat ya da komutun başına
  `env -u CLAUDE_CODE_CHILD_SESSION -u CLAUDECODE` ekle.

## 4. Herdr'daki mevcut ajanları taşımak

1. Oturum kimliğini al: `herdr agent list` → ajanın `agent_session.value` ve `cwd`.
2. Ajanı temiz kapat: boş giriş kutusunda **Ctrl+D iki kez** (ya da `/exit`).
3. hc'de aynı oturumla aç:

```sh
hc run --bg --no-parent --name api --cwd <cwd> -- \
  claude --resume <session-id> --dangerously-skip-permissions --model claude-opus-5-5
# ya da kısaca: hc-uyku tasi-herdr <ad>
```

Konuşma geçmişi aynen geri gelir (`~/.claude/projects/<proje>/<session-id>.jsonl`).

## 5. Uyku modu: `hc-uyku` (pakette)

Boştaki ajanı temiz kapatır (süreç yok, RAM sıfır), mesaj gelince aynı
konuşmayla uyandırır. Açık bir Claude MCP'leriyle 300 MB–1 GB yer; uyuyan sıfır.

Kurulum:

```sh
mkdir -p ~/.local/bin && cp hc-uyku ~/.local/bin/ && chmod +x ~/.local/bin/hc-uyku
```

Kuralları kendisi uygular, her başlatmada:
- `--dangerously-skip-permissions` ve `--model claude-opus-5-5`
  (başka model: `export HC_UYKU_MODEL=...`),
- `--no-parent` (başlatan ajan bitince ölmesin),
- konuşma kaydını kapatan ortam değişkenlerini temizler (3. bölümdeki tuzak).
- Uyutmadan önce: ajan boşta mı, oturum dosyası diskte mi, giriş kutusunda yarım
  yazı var mı, arkasında çalışan kabuk/izleme döngüsü var mı, bakar; varsa uyutmaz.

```sh
hc-uyku baslat api ~/projeler/api "İlk görev"   # yeni ajan, kurallı
hc-uyku gonder api "Şunu da yap"                 # uyuyorsa uyandırır, iletir
hc-uyku uyut api                                 # boştaysa uyut
hc-uyku uyut-bosta                               # boştakilerin hepsi
hc-uyku tasi-herdr api                           # Herdr'daki boş ajanı hc'ye taşı
hc-uyku durum                                    # liste + elle uyandırma komutları
# 30 dk boş kalanı kendiliğinden uyutsun (arka planda, ekransız):
hc run --bg --no-parent --keep --name hc-uyku-izle -- hc-uyku izle 30
```

Kayıt `~/.local/state/hc-uyku/kayit.json` dosyasında (yedekli). Kaybolsa bile
`hc-uyku durum` çıktısındaki "elle" komutuyla her ajan geri açılır.

Not: `--resume` ile açarken mesajı komutun sonuna yazma; Claude onu kutuya
koyar ama göndermez. Önce aç, hazır olunca `hc send` (hc-uyku böyle yapar).

## 6. Ajanlar arası iş

```sh
# yönetici ajan bir yardımcı başlatır, bitince haber vermesini ister
hc run --bg --name review --cwd . -- claude --dangerously-skip-permissions \
  "src/x.rs'i incele. Bitince: hc send $HC_TERMINAL_ID '<özet>'"
hc wait review
hc read review --lines 80
```

Gelen raporlar `<hc from="t7 review">…</hc>` etiketiyle düşer. Ajanların tam
kılavuzu tek komutta: `hc --skill`.

## 7. CLAUDE.md'ye eklenebilecek not

```md
# Ajan düzeni
Ajanlar herdr-core'da (hc) arka planda çalışır. Liste: `hc ls`, ekran:
`hc read <ad> --lines 60`, mesaj: `hc send <ad> "..."`, bekleme: `hc wait <ad>`
(sleep döngüsü kurma). Yeni ajan: `hc run --bg --no-parent --name <ad> --cwd <dizin>
-- claude --dangerously-skip-permissions --model claude-opus-5-5 "<görev>"`.
```

## Dikkat

- `hc server stop` / `restart` bütün terminalleri etkiler; gerekmedikçe yapma.
- hc 0.1.x: genç bir sürüm. Önce 2–3 ajanla dene, sonra hepsini taşı.
- Test etmek istersen ayrı oturum: `HC_SESSION=deneme hc ...`.
