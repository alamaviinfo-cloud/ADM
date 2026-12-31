# Film izlemek

[English](player.md)

Bir film daha inerken izlenebilir. Oynatıcı isteğe bağlıdır ve şimdilik yalnız Mac içindir.

## Kurmak

*Eklentiler › ADM'nin eklentileri › Film oynatıcı › Kur*. ADM, VLC'nin motorunu yapımcısı
[VideoLAN](https://www.videolan.org)'dan ya da bir aynasından indirir (57 MB), gerçekten onların olduğunu denetler ve bir kez dener; bu
yaklaşık bir dakika sürer. Motor ADM'nin kendi klasörüne konur: *Uygulamalar*'daki VLC gerekmez, ona dokunulmaz.
*Kaldır* motoru siler; filmlerin ve kaldığın yerler durur. Yeni sürüm aynı yerde önerilir, kendiliğinden kurulmaz.

## İzlemek

*İzle*; indirmenin sağ tık menüsünde, ayrıntılarında ve bitince çıkan karttadır. Tek dosyalarda, görüntüsü ve sesi
ayrı inen videolarda (YouTube gibi), yayın akışlarında (HLS, DASH) ve torrentlerde vardır. İçinde birden çok film olan
torrent hangisini istediğini sorar; *Dosya seç…* penceresinde de her filmin yanında düğmesi vardır.

- Çizginin dolu yerleri, görüntüsü ve sesi inmiş yerlerdir. İstediğin yere atla: ADM önce orayı indirir.
- İndirme filmden yavaşsa pencere, kesilmeden izlemek için ne kadar bekleyeceğini söyler.
- İndirme duraklatılır ya da hata verirse inmiş kısım izlenir; *Sürdür* ya da *Yeniden dene* pencerededir.
- Altyazı filmin içindeki, yanındaki aynı adlı dosya (`Film.srt`, `Film.tr.srt`) ya da senin seçtiğin dosya olabilir.
- Sen izlerken indirme biterse film sürer. Sonunda birleştirilen video ve yayınların parçaları, pencereyi kapatana
  kadar biten dosyanın yanında yer kaplar.
- Bir dahaki sefere kaldığın yerden açılır. Son 200 film hatırlanır.

| Tuş | |
|---|---|
| Boşluk ya da görüntüye tıklamak | dur, sür |
| ← → | 10 saniye geri, ileri |
| ↑ ↓ | ses |
| M | sessiz |
| F ya da çift tıklamak | tam ekran |
| Esc | tam ekrandan çık |
| ⌘W | kapat |

## Henüz izlenemeyenler

Bunlarda *İzle* bitince çıkar, çünkü daha önce düzgün gösterilecek bir şeyleri yoktur:

- Bütünüyle yt-dlp'nin indirdiği videolar: canlı yayınlar, yalnız akış veren siteler ve *SponsorBlock › Kaldır*. Sesleri
  bütün görüntüden sonra gelir.
- Uzun bir videodan kesilen bölüm.
- WebM'li ya da tek parça DASH yayınları.

Ayrıca:

- Bazı siteler dosyayı yalnız başından yollar. O zaman inmiş kısımda gezebilirsin.
- Kopya korumalı (DRM) filmler açılmaz.

## Nasıl güvende tutulur

Pencere ayrı bir programdır. Bozuk bir film VLC'yi çökertirse indirmeler sürer. Mac'te ayrıca kilitlidir: dosyalarını
değiştiremez, program açamaz, başka bilgisayara ulaşamaz, altyazı dışında hiçbir dosyanı okuyamaz. Film ona, bu
bilgisayardaki, başka kimsenin bilmediği ve pencereyle birlikte biten bir adresten gelir.

VLC'nin motoru [LGPL](https://www.videolan.org/legal.html), bazı eklentileri GPL lisanslıdır. ADM onu değiştirmeden
yükler; kaynak kodu [VideoLAN'dadır](https://www.videolan.org/vlc/download-sources.html).
