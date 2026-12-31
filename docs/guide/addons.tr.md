# ADM için eklenti yazmak

[English](addons.md)

Eklenti, ADM'nin bir siteyi daha ya da senin kendi arşivini aramasını sağlar. Bulduğu şeyler *Keşfet*'te çıkar;
istersen sol panelde kendi sayfaları da olur. Eklenti, herkesin hazırlayabildiği tek bir `.admaddon` dosyasıdır (zip).

- [Kendi arşivin, kod yazmadan](#kendi-arşivin-kod-yazmadan)
- [Beş dakikada kodlu ilk eklentin](#beş-dakikada-kodlu-ilk-eklentin)
- [Kimlik kartı](#kimlik-kartı) · [Kodun kullanabildikleri](#kodun-kullanabildikleri) · [Sayfalar](#sayfalar) · [Sınırlar](#sınırlar)
- [Yayınlamak](#yayınlamak)

## Kendi arşivin, kod yazmadan

1. Dosyalarının bir listesini yaz ve dosyaların yanına, `https` ile açılan bir adrese koy:

   ```json
   [
     { "title": "Kaşgar'dan mektuplar", "by": "Ayşe", "year": "1962", "file": "https://archive.example.org/letters-1962.pdf" }
   ]
   ```

2. ADM'de *Keşfet › Kaynaklar › Kaynak ekle*'yi aç, listenin adresini yapıştır; hangi alanın başlık, hangisinin dosya
   olduğunu seç. Artık Keşfet orada da arar.
3. Kaynağın yanındaki *Eklenti olarak paketle* bir ad ve yazan sorar, başkalarının kurabileceği dosyayı yazar.

Liste değişince yeni paket gerekmez. Böyle bir dosyanın içi [örnekte](../../examples/addons/own-archive) görülür.

## Beş dakikada kodlu ilk eklentin

1. [json-site](../../examples/addons/json-site) klasörünü kopyala. Eserlerini herkese veren bir müzede arar.
2. ADM'de *Eklentiler › Geliştirici › Klasör yükle…* ile kopyanı seç. *Keşfet*'te "cat" ara: sonuçları orada.
3. `main.js` içinde bir şey değiştir ve yeniden ara. ADM klasörü kendiliğinden yeniden okur. *Geliştirici* altında her
   istek, `adm.log(…)` ile yazdıkların ve hatanın satırı görünür.
4. Şimdi senin olsun: `adm-addon.json` içinde başka bir `id`, `name`, `home` ve `hosts`, `main.js` içinde de sitenin
   adresi.
5. *Paketle…* `.admaddon` dosyasını yazar.

JSON vermeyen site CSS seçicilerle okunur: [html-site](../../examples/addons/html-site/main.js). Düzenleyicinin
tamamlaması için [adm.d.ts](../../examples/addons/adm.d.ts) dosyasını `main.js`'in yanına koy.

## Kimlik kartı

`adm-addon.json` eklentinin ne olduğunu söyler. Tanınmayan alan hatadır; böylece yazım yanlışı gözden kaçmaz.

| Alan | |
|---|---|
| `id` | 2-40 harf: `a-z`, `0-9` ve `-`. Hiç değiştirme: ADM yeni sürümü bundan tanır. |
| `name`, `author`, `license` | İnsanlar kurmadan önce bunları görür. |
| `version` | Noktayla ayrılmış 1-3 sayı; `1.10`, `1.9`'dan yenidir. |
| `api` | `1` |
| `home` | Sitenin ya da senin sayfan. |
| `about` | Dile göre bir cümle; `en` zorunlu. |
| `hosts` | Eklentinin sorabildiği tek siteler, alt alanlarıyla. Resimler de bunlarda olmalı; dosyalar başka yerde olabilir. |
| `source` | Keşfet için arıyorsa `{ "kinds": [...] }`: `video`, `picture`, `audio`, `document`. |
| `screens` | Sayfaları: `id` ve dile göre `title`. |
| `settings` | Kullanıcının seçebildikleri: `id`, dile göre `label` ve `type`: `text`, `options` ile `choice`, `switch` ya da `secret`. |

`source` ya da `screens` alanlarından en az biri gerekir.

## Kodun kullanabildikleri

`main.js` bir modüldür; klasördeki öteki `.js` dosyalarını içe alabilir (`./oku.js`). ADM şunları çağırır:

```js
export async function search({ kind, words, page }) { return [ /* eserler */ ]; }
export async function files(work) { return [ /* dosyalar */ ]; }   // eser dosyalarıyla geldiyse çağrılmaz
export async function screen(id, { state }) { return { parts: [ /* aşağıda */ ] }; }
```

Eserde `id` ve `title` olur; `by`, `year`, `note`, `license`, `thumb`, `page` ve `files` olabilir. Dosyada `url` olur;
`name`, `size`, `seconds`, `height` ve `checksum` (`sha256:…`, ADM karşılaştırır) olabilir.

Kodun elinde JavaScript ve `adm` vardır, başka bir şey yoktur: `fetch`, dosya ve zamanlayıcı yok.

| | |
|---|---|
| `adm.get(url, { headers })`, `adm.post(url, { json ya da form, headers })` | `status`, `ok`, `url`, `headers`, `text()`, `json()` |
| `adm.html(metin)` | Okunacak sayfa: `all(seçici)`, `one(seçici)`, `text()`, `attr(ad)` |
| `adm.link(adres, sayfa)` | Sayfadaki bağlantının tam adresi |
| `adm.store.get`, `set`, `remove` | Kalıcı küçük bir kutu |
| `adm.settings` | Kullanıcının seçtikleri |
| `adm.lang`, `adm.log(…)` | Pencerenin dili; *Geliştirici* altındaki günlük |

Kod yalnız biri ADM'de bir şey yapınca çalışır. İndirme başlatamaz, çerezi yoktur: giriş ya da CAPTCHA isteyen site
kapalı kalır.

## Sayfalar

`screen(id, { state })` bir parça listesi verir, ADM onları çizer. Her tıklamadan sonra yeni `state` ile yeniden
çağrılır. Parçaların tablosu [Keşfet rehberindedir](discover.md#making-one) (İngilizce);
[with-page](../../examples/addons/with-page/main.js) çoğunu kullanır.

## Sınırlar

| | |
|---|---|
| Paket | 2 MB, 100 dosya, açılınca 8 MB |
| Bellek | 64 MB |
| Bir çağrı | 2 saniye çalışma, toplam 30 saniye, 20 istek, aynı anda 4 |
| Sitenin bir yanıtı | 16 MB; `adm.html` için sayfa 4 MB |
| Eser, dosya, parça | 200, 500, 500 |
| `adm.store` | 1 MB |

Eklentiler hiçbir zaman program sunamaz. Kodlu eklentiler Mac'te, Linux'ta ve Windows'ta çalışır. Bunun için sistemin
kutuyu kilitleyebilmesi gerekir; kilitleyemeyende (ARM işlemcili Windows, sistem çağrılarını süzemeyen Linux
çekirdeği) ADM onları almaz. Kodsuzlar her yerde çalışır.

## Yayınlamak

Dosyayı sonu `.admaddon` olan bir `https` adresine koy. Böyle bir bağlantıya tıklayınca ADM kartını açar. Bağlantıdan
kuranlara yeni sürüm aynı bağlantıdan önerilir; bu yüzden en yeni dosya hep aynı adreste dursun. Topluluk listesi
farklıdır: her sürüm için ayrı bir adres ister (`eklentim-1.0.0.admaddon`), eski dosya da liste yenisini alana kadar
yerinde kalmalıdır.

ADM [kendi listesini](../../community/list.json) *Eklentiler › Topluluk* altında gösterir, günde en çok bir kez bakar.
Listeye girmek için [kurallar](../../community/RULES.md) ve [nasıl eklenir](../../community/README.md) (İngilizce).
