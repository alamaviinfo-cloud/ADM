<p align="center">
  <img src="docs/media/adm/streams.svg" width="150" alt="ADM: tek bir okta birleşen üç akış">
</p>

<h1 align="center">ADM</h1>

<p align="center">
  <b>Ücretsiz, açık kaynak indirme yöneticisi.</b><br>
  Dosya, video, torrent ve dünyanın açık arşivleri tek pencerede.
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/lisans-MIT-1f70dc" alt="MIT lisansı"></a>
  <img src="https://img.shields.io/badge/macOS%20%C2%B7%20Windows%20%C2%B7%20Linux-4b4b50" alt="macOS, Windows, Linux">
  <img src="https://img.shields.io/badge/dil-20-6fd3bb" alt="20 dil">
  <a href="https://github.com/FortoGraphy/prism-download-manager"><img src="https://img.shields.io/badge/temeli-Prism-ffab80" alt="Prism üzerine kuruldu"></a>
</p>

<p align="center">
  <a href="README.md">English</a> ·
  <a href="#neler-yapar">Neler yapar</a> ·
  <a href="#hangi-bilgisayarda-çalışır">Hangi bilgisayarda çalışır</a> ·
  <a href="#kendiniz-derleyin">Kendiniz derleyin</a> ·
  <a href="#prism-üzerine-kuruldu">Prism üzerine kuruldu</a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/adm-hero-dark.png">
    <img src="docs/screenshots/adm-hero-light.png" width="960" alt="ADM'nin ana penceresi ve on altı bağlantıyla inen bir dosyanın ayrıntıları">
  </picture>
</p>

Reklam yok, hesap yok, kullanım bilgisi toplanmaz. Kodu herkes kullanabilir, değiştirebilir ve üzerine ekleyebilir.

## Neler yapar

**Çabuk indirir, yarıda kalanı sürdürür.** Bir dosya 32 bağlantıya kadar bölünür. İş, her bağlantının hızına göre
paylaşılır; hızlısı da yavaşı da aynı anda biter. İnternet kesilse, bilgisayar kapansa bile kaldığı yerden devam eder.

<table>
<tr>
<td width="50%" valign="top">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/adm-video-dark.png">
  <img src="docs/screenshots/adm-video-light.png" alt="Bir videonun kalitesini seçme">
</picture>

**İstediğiniz kalitede video.** YouTube ve
[yt-dlp'nin bildiği öteki siteler](https://github.com/yt-dlp/yt-dlp/blob/master/supportedsites.md): videonun tamamı,
bir bölümü ya da yalnızca sesi.
</td>
<td width="50%" valign="top">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/adm-discover-dark.png">
  <img src="docs/screenshots/adm-discover-light.png" alt="Keşfet'te program bulma">
</picture>

**Bağlantı yerine istediğinizi yazın.** Keşfet, açık arşivlerde ve program kataloglarında arar, lisansın neye izin
verdiğini gösterir, bilgisayarınıza uyan dosyayı seçer. Bir konuyu takip ederseniz yenileri kendiliğinden iner.
</td>
</tr>
</table>

<table>
<tr><td width="24%"><b>Tarayıcıda</b></td><td>Videoların üstünde küçük bir damla belirir. Eklenti indirmeleri devralır, PDF'leri ve kitapları yakalar, çevresini çizdiğiniz bağlantıları birlikte indirir. <a href="docs/guide/browser-extension.md">Rehber</a></td></tr>
<tr><td width="24%"><b>Yayın ve torrent</b></td><td>HLS, DASH, FTP, BitTorrent ve magnet bağlantıları.</td></tr>
<tr><td width="24%"><b>İnerken izleyin</b></td><td>Mac'te isteğe bağlı bir oynatıcı, filmin ilk parçası gelir gelmez açar: tek dosyalar, YouTube videoları, HLS ve DASH akışları ve torrentler. <a href="docs/guide/player.tr.md">Rehber</a></td></tr>
<tr><td width="24%"><b>Eklentiler</b></td><td>Eklentiyi herkes yazabilir. Kodu, dosyalarınıza ulaşamadığı kapalı bir kutuda çalışır. <a href="docs/guide/addons.tr.md">Rehber</a></td></tr>
<tr><td width="24%"><b>Videoların içinde arama</b></td><td>Bir sözün söylendiği saniyeyi bulun, kanalları takip edin, bir gönderinin resimlerini kaydedin.</td></tr>
<tr><td width="24%"><b>Yüzen damla</b></td><td>Dosyalar inerken öteki pencerelerin üstünde dolar, inen bir şey yokken gizlenir.</td></tr>
<tr><td width="24%"><b>Sayfaları saklayın</b></td><td>Bir web sayfasını internetsiz açılan tek bir dosyaya dondurur.</td></tr>
<tr><td width="24%"><b>Sıralar ve sınırlar</b></td><td>Zamanlı indirme, hız sınırı, kategoriler, toplu liste, bitince bilgisayarı uyutma.</td></tr>
<tr><td width="24%"><b>Betikler ve yapay zekâ</b></td><td>Bir komut satırı ve MCP sunucusu; siz açana kadar kapalıdır. <a href="docs/guide/agents-and-command-line.md">Rehber</a></td></tr>
</table>

Lütfen yalnızca indirmeye hakkınız olan şeyleri indirin.

## Hangi bilgisayarda çalışır

ADM henüz genç. İlk hazır sürüm yolda; o gelene kadar [kendiniz derlersiniz](#kendiniz-derleyin).

| | Bugünkü durumu |
|---|---|
| **macOS**, Apple silicon | Her gün kullanılıyor. |
| **macOS**, Intel | Otomatik testlerde kuruluyor ve açılıyor. Kullananlardan haber bekliyoruz. |
| **Windows** (x64) | Kurulum, güncelleme ve kaldırma otomatik testlerden geçiyor. Henüz her gün kullanılmıyor. |
| **Linux** (deb, rpm, AppImage) | Windows gibi. |
| **Android** | Yapılıyor: içinde kendi tarayıcısı olan bir uygulama. |

## Kendiniz derleyin

[Rust](https://rustup.rs), Node.js 24 ve [BUILD.md](BUILD.md) (Windows, Linux) ya da
[docs/BUILD_MACOS.md](docs/BUILD_MACOS.md) içinde yazan araçlar gerekir.

```bash
git clone https://github.com/alamaviinfo-cloud/ADM
cd ADM
npm ci --prefix app && npm ci --prefix extension
npm run build --prefix extension
cd app && npm run tauri:build
```

## Prism üzerine kuruldu

ADM, Jan Sechovec ile Prism'e katkı verenlerin yaptığı
**[Prism Download Manager](https://github.com/FortoGraphy/prism-download-manager)** 1.4.4'ten türedi. İndirme motoru,
video, torrent ve tarayıcı parçaları ile özelliklerin çoğu onların emeği. Teşekkür ederiz. ADM hoşunuza gittiyse
[onların deposuna da bir yıldız bırakın](https://github.com/FortoGraphy/prism-download-manager).

ADM'nin eklediği başlıca şeyler: sade, Mac'e yakışan yeni bir arayüz, videoların üstünde damlasıyla kendi tarayıcı
eklentisi, işi bağlantıların hızına göre paylaşma, Keşfet ve takip edilen konular, eklentiler, film oynatıcı,
dondurulmuş sayfalar, telefondan gelen bağlantılar ve yüzen damla.

İki proje birbirinden ayrıdır: ADM'nin sorunlarını lütfen Prism'e değil, [buraya](https://github.com/alamaviinfo-cloud/ADM/issues) yazın.

## Katkı verin

Hata bildirimi, çeviri, eklenti ve kod: hepsine açığız. [CONTRIBUTING.md](CONTRIBUTING.md) ile başlayın, parçaların
nasıl bir araya geldiği [ARCHITECTURE.md](ARCHITECTURE.md) içinde. Güvenlik açıklarını [SECURITY.md](SECURITY.md)
üzerinden gizlice bildirin.

## Lisans

[MIT](LICENSE): kullanın, değiştirin, satın; yeter ki telif notu kalsın. İçindeki ve sonradan indirdiği parçaların kendi
lisansları geçerlidir, bkz. [THIRD_PARTY.md](THIRD_PARTY.md).
