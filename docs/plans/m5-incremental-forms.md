# Erk Engine M5 (Artımlı render ve formlar) Uygulama Planı

**Hedef:** Değişikliğin maliyeti değişenle orantılı olur: bir harf, bütün
belgenin yeniden stillenmesini, yerleşmesini ve boyanmasını değil, kendi
paragrafını ister. Bunun üstüne formlar gelir: metin alanları (imleç, seçim,
pano, Türkçe ve CJK IME), onay kutusu, radyo, düğme, `select`; davranışı olan
standart elemanlar (`<details>`, `<dialog>`, `popover`), temel geçişler ve
erişilebilirlik. Kabul: 10 bin düğümlü bir belgede bir metin alanına
yazarken p95 kare süresi hedefi (sayı M5.0'ın ölçümünden) tutuyor; B1–B11
tabana karşı yayımlı; kısmi kare ile tam kare piksel piksel aynı; Türkçe ve
CJK IME çalışıyor; bir ekran okuyucu form etiketlerini okuyor.

**Mimari:** [p2-incremental.md](../design/p2-incremental.md) (Erk
Invalidation Core), nihai; bu plan onun §5'ini adımlara çevirir. Tek
değişiklik yolu: transaction → `MutationJournal` → kare sınırında uygulama →
kirlenme bitleri (yeni `erk-invalidation` crate'i, yalnızca `erk-dom`'a
bağımlı) → kalıcı stil (Stylo'nun invalidation'ı), kalıcı layout (Taffy'nin
önbelleği, sınırlar, erken kesme), kalıcı metin, display list parçaları ve
hasar bölgesi. M2'den beri her karede yapılan tam yeniden hesap gitmez:
**doğruluk kâhini** olarak kalır, her artımlı yol onunla aynı display list'i
vermek zorundadır. p1-contract'ın sınırı değişmez: belge UI iş
parçacığında, raster kendi iş parçacığında, aralarında düz veri.

**Teknoloji:** M4'teki sürümler. Yeni bağımlılık adayları, her biri kendi
adımında lisans ve boyut ölçümüyle karar: AccessKit ve winit bağdaştırıcısı
(M5.11), platform panosu (M5.8). Stil invalidation'ı ve geçişler Stylo'nun
kendi makinesiyle (snapshot'lar, yeniden stil ipuçları, `animation`
modülü); ikinci bir seçici ya da animasyon motoru yazılmaz.

## Kararlar

1. **Önce ölçüm ve kâhin, sonra artımlılık, sonra formlar.** Tasarımın
   sırası korunur (M5.0–M5.6). Formlar artımlılığın üstüne kurulur:
   kabul ölçütü bir metin alanına yazarken kare süresi, ve metin alanının
   her tuşu bir değişiklik. Formları öne almak, onları tam yeniden hesabın
   üstüne yazıp M5.3–M5.6'da yeniden bağlamak demek olurdu. Bedeli:
   görünür ilk form M5.8'de geliyor; o zamana kadar her adımın çıktısı
   ölçüm tablosu.
2. **Tasarımın M5.8'i dört adıma bölünür** (M5.7–M5.10), çünkü
   formlar, metin düzenleme, IME, odak ve davranışlı elemanlar tek bir
   PR'a sığmaz ve her birinin kendi referans sayfası ve muhafızı var.
   Tasarımın "dokuz adım" kararı artımlı çekirdek içindi; bu bölme mimariyi
   değiştirmez.
3. **Erişilebilirlik formlardan sonra** (M5.11, tasarımda M5.7). Kabul
   ölçütü bir ekran okuyucunun form etiketlerini okuması; okunacak form
   olmadan ölçülemez. AccessKit ağacı etkinleşmeyle kurulur, sonra
   yalnızca kirli düğümler gönderilir (tasarım §3.8).
4. **Formlar motorun içinde, görünümleri CSS'te.** Kontrollerin davranışı
   (imleç, seçim, değer, işaretlenme) motorun; görünümleri UA stil
   sayfasında, yazar CSS'iyle değiştirilebilir. Varsayılan görünüm Chrome'a
   yakın ama birebir hedeflenmez: Chrome referans sayfaları kontrolleri
   `appearance: none` ve CSS'le stillenmiş hâlde ölçer (yerleşim ve
   davranış), varsayılan görünüm altın görüntüyle korunur.
5. **G/Ç yine host'un.** Pano bir G/Ç'dir: çekirdek panoya erişmez. C-ABI ve
   ekransız kipte pano host'un geri çağrısıyla (kaynak sağlayıcı gibi);
   pencere kipinde `erk` platform panosunu kullanır (bağımlılık kararı
   M5.8'de). İmlecin yanıp sönmesi ve geçişler host'un saatiyle
   (`now_ns`, p1-contract §7); çekirdek saat okumaz.
6. **IME pencere katmanında, kompozisyon motorda.** winit'in IME olayları
   (ön düzenleme, onay) `erk`'te motorun girdi türlerine çevrilir; C-ABI'de
   yeni `ERK_INPUT_*` türleri olarak. Motor kompozisyon metnini alanın
   içinde altı çizili gösterir, onaylanınca değere yazar. Windows'ta TSF
   winit üzerinden. **Motor imlecin dikdörtgenini dışarı verir:** işletim
   sisteminin aday penceresini doğru yere koyabilmesi için odaktaki
   alanın imleci (kompozisyon sürerken kompozisyonun başı), görüntü alanı
   koordinatlarında, CSS ve cihaz pikseliyle, dönüşümlerden geçmiş
   sınırlayıcı kutu olarak. `erk`'te bir sorgu ve kare başına değişince
   bir bildirim; pencere kipinde `erk` onu winit'in `set_ime_cursor_area`'sına
   verir, C-ABI'de bir sorgu (`erk_caret_rect`) ve olay. Kendi penceresini
   süren bir host (oyun motoru) IME'yi bununla konumlar.
7. **Varsayılan eylem iptal edilebilir.** `Event`'e `prevent_default`
   (C-ABI'de bir çağrı) gelir: bir tuşun, tıklamanın ya da gönderimin
   varsayılan işi host bir abonelikte iptal ederse yapılmaz. Bugün
   varsayılan iş olaydan bağımsız sürüyor (M4.1 notu).
8. **Girdi, değişiklik ve gönderim olayları formlarla gelir** (M4'ün kararı
   3): `erk_on`'un bugün reddettiği `ERK_EVENT_INPUT`, `CHANGE`, `SUBMIT`
   M5.7'den itibaren kabul edilir. Değer okuma ve yazma (`value`,
   `checked`, seçili seçenek) API'ye ve C-ABI'ye.
9. **Kâhin bir muhafızdır.** M5.0'dan itibaren `Mutation` fuzz'ı ve sabit
   tohumlu testi her diziyi iki yoldan geçirir: artımlı ve tam yeniden
   hesap, display list'ler eşit (proje kurallarının M5 satırı). Kısmi
   kare ile tam karenin piksel eşitliği M5.6'nın muhafızı.
10. **Kirlenme düzeyleri ayrı ve sayaçlarla kanıtlı.** Tek bir "kirli"
    bayrağı yok; tasarımın bit kümesi en az şu ayrımları yapar ve her biri
    M5.0'ın sayaçlarıyla test edilir:
    - **yalnızca boyama** (renk, arka plan, `visibility`, `opacity`):
      yerleşim ve şekillendirme hiç çalışmaz (`laid_out` ve `shaped` 0);
    - **yerleşim** (genişlik, kenar boşluğu, konum): yeniden yerleşim,
      ama metin yeniden **şekillendirilmez**, yalnızca satırlara yeniden
      bölünür (`shaped` 0); şekillendirme yalnızca metin ya da font
      değişince;
    - **stil** (sınıf, öznitelik, seçiciyi etkileyen durum): etkilenen
      elemanlar yeniden stillenir, sonra ne olacağını **hesaplanan stil
      farkı** söyler: renkten başka bir şey değişmediyse yine yalnızca
      boyama. "Sınıf değişti, her şey çalışır" olmaz.
    B13 (satır içi renk) ve B12 (tek karakter) bu düzeylerin ölçüsü.

## Açık sorular

- **p95 hedefinin sayısı:** M5.0'ın taban ölçümünden konur (proje kuralı:
  sayı ölçümden). Makine yine i7-10750H ve GTX 1650; M3'ün tablosu
  (`nodes-1000` tam kare 66,49 ms) başlangıç noktası. **Çözüldü (M5.0):**
  p95 ≤ 16,7 ms; gerekçe yürütme notlarında.
- **Tasarımın §9'u** (Stylo snapshot'ı `erk-style`'ın beş `unsafe fn`
  yüzeyini değiştiriyor mu; kalıcı layout yan tablosu arena silmesi ve
  nesillerle nasıl eşleşir; `vello_hybrid`'de kısmi sunum; `contain`'in
  hangi değerleri). **Çözüldü (M5.0)**, cevaplar yürütme notlarında.
- **Transaction'ın C-ABI'deki yüzü:** `erk_apply` zaten toplu; iç içe
  transaction'ın bir `begin`/`commit` çifti mi yoksa `erk_apply`'ın bir
  bayrağı mı olacağı M5.1'de. **Çözüldü (M5.1):** `erk_transaction_begin`
  ve `erk_transaction_commit` çifti; gerekçe yürütme notlarında.
- **`select`'in açılır listesi:** sayfanın içinde bir katman mı (popover
  gibi), ayrı bir işletim sistemi penceresi mi? **Çözüldü (2026-10-08):
  sayfa içi katman**, `popover`'ın üst katmanıyla (top layer). Erk
  gömülü bir motor: ikinci bir işletim sistemi penceresi istemek C-ABI'yi
  ve kendi penceresini süren host'ları (oyun motorları) zorlar, ekransız
  kipte ve testlerde de yoktur. Bedeli: liste pencerenin dışına taşamaz,
  sığmazsa yukarı açılır ve kayar. Bu yüzden davranışlı elemanlar artık
  kontrollerden önce (M5.9 ve M5.10'un sırası değişti).
- **Geçişler ve artımlılık:** her karede geçişteki düğümlerin yeniden
  stillenmesi artımlı yolda nasıl maliyetlenir; Stylo'nun `animation`
  modülünün Erk'in `TElement`'iyle ne kadarı kullanılabilir. M5.12'de.

## Genel kısıtlar

- **Sözleşme önce:** C-ABI'ye giren her şey (yeni olaylar, `prevent_default`,
  değer çağrıları, IME girdi türleri, pano geri çağrısı, transaction) önce
  p1-contract'ta, gerekçesiyle; ABI sürümü her kırıcı değişiklikte artar.
- **Adım başına PR**, `main`'den (`m5/...`). Render'ı değiştiren her adım
  Chrome skor tablosunu commit gövdesine yazar; her yeni görsel özellik
  (kontroller, imleç, seçim, davranışlı elemanlar) kendi referans sayfasıyla
  gelir. WPT her adımda yerelde de koşar.
- **Her artımlı yol kâhinle:** artımlı bir yol, kâhinle eşitliği gösteren
  bir testle ve fuzz'ın iki yollu koşusuyla gelir.
- **Yeni bağımlılık bir karardır:** lisansı `deny.toml`'un listesinde, boyutu
  bütçeye karşı ölçülmüş, C/C++ ise `docs/design/` altında.
- **Test disiplini:** her değişiklik testle başlar; her yeni test bir
  mutasyonla, her yeni muhafız kasıtlı ve eşdeğer ihlallerle denenir.

---

### M5.0: Ölçüm ve kâhin

- [x] B1–B11 senaryoları ölçüm aracında (`measure`); M4'ün tam yeniden
  hesabı taban, sayılar bu planın yürütme notlarına.
- [x] İki yol altyapısı: tam yeniden hesap kâhin olarak ayrı bir yol;
  `Mutation` fuzz'ı ve sabit testi diziyi iki yoldan geçirip display
  list'leri karşılaştırıyor (bugün iki yol aynı kodu çalıştırır; altyapı
  hazır olur).
- [x] p2-incremental §9'un açık soruları kapanmış; p95 hedefi konmuş.

### M5.1: Mutation journal ve transaction

- [x] Kare içinde biriken değişiklikler, birleştirme (aynı düğümün art arda
  metinleri, eklenip silinen düğüm), iç içe transaction.
- [x] 100 metin değişikliği tek uygulama (B2, B10); birleştirmenin
  doğruluğu fuzz'la: son DOM durumu sırayla uygulamayla aynı.

### M5.2: `erk-invalidation`

- [x] Kirlenme bitleri (stil, metin, layout, boyama, erişilebilirlik; yön
  bitlerin içinde), neden tamponu (`inspect` özelliği), yan tablolar.
- [x] Cebir özellik testleri (boş girdi, tekrar uygulama, monotonluk,
  birleşim üzerine dağılma); koşulsuz terfi mutasyonu yakalanıyor.
- [x] Muhafız aynı PR'da: crate projeden yalnızca `erk-dom`'a bağımlı,
  kasıtlı ve eşdeğer bağımlılıklarla denenmiş.

### M5.3: Kalıcı stil

- [x] Stylo'nun snapshot'ları ve yeniden stil ipuçları; hesaplanan stil
  farkı Erk'in bitlerine. Bir sınıf değişikliği yalnızca etkilenen
  elemanları stilliyor. `.card:has(input:checked)` vakası düştü: Stylo
  0.20 Servo kipinde `:has()`'ı ayrıştırmıyor (yürütme notları). Yalnızca
  rengi değiştiren bir değişikliğin yerleşimi çalıştırmaması M5.4'e
  taşındı.
- [x] Canlı düzenlemenin temeli: satır içi stilin bir özelliğini ve bir
  kuralı değiştirip artımlı yeniden stil (M4.0'ın ertelediği
  `set_style_property`, Stylo'nun bildirim bloğuyla: CSSOM).

### M5.4: Kalıcı layout

- [x] Yalnızca rengi değiştiren bir sınıf ya da satır içi stil yerleşimi
  çalıştırmıyor (karar 10; B13, `laid_out` ve `shaped` 0). M5.3'ten
  taşındı: önceki karenin yerleşimini tutmak bu adımın işi, ve metnin
  rengi bugün Parley'nin şekillendirilmiş satırlarında duruyor; display
  list'e çözülmesi gerekiyor (M5.3 notları).
- [x] Bir genişlik değişikliği metni yeniden şekillendirmiyor, yalnızca
  yeniden satırlara bölüyor (karar 10; `shaped` 0).
- [x] Kare arasında korunan yan tablo ve Taffy önbelleği; kirlenme yukarı.
  B1'de yerleşen kutu 10003'ten 5'e indi.
- [x] Ağaç yalnızca değişen bloklar için yeniden kuruluyor; şekillendirilmiş
  metin sonuca kopyalanmıyor. Hesaplanmış stilden sınırlar (`contain: size
  layout`, sabit boyut) ve erken kesme, ölçüm gerektirirse. B1, B3 ve B5
  tabana karşı (M5.4 notları: Taffy'nin hesabı artık 1,5 ms; kalan süre
  ağacın her kare kurulması). Sınırlar ve erken kesme gerekmedi: B1'de
  yerleşim 62'den 8 ms'ye indi, karenin en küçük aşaması (M5.4 notları).

### M5.5: Kalıcı metin

- [x] Şekillendirme önbelleği: bir harf yalnızca kendi paragrafını
  şekillendiriyor (test). M5.4'ün ikinci PR'ıyla geldi (M5.4 notları).

### M5.6: Display list parçaları ve kısmi sunum

- [x] Görüntü alanının dışındaki öğeler ne display list'e giriyor ne
  çiziliyor. B15 (`erk-10000.html` tekerlekle kayıyor): kare 673 ms,
  yerleşim 0, display list 191, raster 465; 90 006 öğenin ekranda olanı
  yüz kadar (M5.4 notları). B15 709'dan 88 ms'ye, paragrafın bandıyla
  31 ms'ye indi (M5.6 notları).
- [x] Kutu başına parçalar, düğüm → parça yan tablosu, hasar bölgesi,
  `RenderBackend`; vello_cpu ve vello_hybrid'de kısmi sunum. Parça tablosu
  yerine döşeme özetleri; vello_hybrid'de kısmi sunum ölçüme göre
  gerekmedi (M5.6 notları).
- [x] Muhafız: kısmi kare ile tam kare piksel piksel aynı (altın test).
  B6, B7, B11 ölçülmüş; döşeme boyutu ölçümle seçilmiş.

### M5.7: Odak ve olaylar

- [x] Tab sırasının tamamı (`tabindex` sırası, `:focus-visible`), varsayılan
  eylemin iptali (karar 7), `INPUT`/`CHANGE`/`SUBMIT` olay türleri ve
  değer API'si (karar 8); sözleşme ve C-ABI. Üç PR: varsayılan eylemin
  iptali; `:focus-visible`; olay türleri ve değer API'si.

### M5.8: Metin alanları

- [x] `<input type="text">` ve `<textarea>`: değer, imleç (host'un saatiyle
  yanıp sönen), seçim (fare ve klavye), düzenleme tuşları (`ERK_KEY_*`
  büyür: oklar, Delete, Home, End), pano (karar 5), IME (karar 6) ve
  imlecin dikdörtgeni (karar 6: `erk`'te sorgu ve bildirim, winit'in
  `set_ime_cursor_area`'sı, C-ABI'de `erk_caret_rect`); dönen bir alanda
  da doğru yerde (test).
- [x] Türkçe (`ı`, `İ`, `ş`) ve CJK IME girişi (gerçek bir IME ile elle
  deneme M5 kabulünde); `white-space: break-spaces`, `tab-size` (M5.8'den
  çıkarıldı: Yürütme Notları, onuncu PR). Chrome referans sayfası
  (stillenmiş alanlar) ve altın görüntü (varsayılan görünüm).

Beş PR (ikinci adım, imlecin saate bağlanması C-ABI'ye bir istek
türü getirdiği için ikiye bölündü):

1. **Metin alanının çizimi.** UA stil sayfasında `input` ve `textarea`
   (satır içi blok, kenarlık, dolgu, yazı tipi; `input` tek satır `pre`,
   `textarea` `pre-wrap`). Değer alanın içinde metin olarak çiziliyor,
   DOM'a düğüm eklenmeden. Değer değişikliği günlükte, yalnızca o alan
   yeniden şekilleniyor; kâhin aynı. Taşan satır kırpılıyor, taban çizgisi
   metninki. Altın görüntü (varsayılan görünüm) ve Chrome referans
   sayfası (stillenmiş alanlar).
2. **Düzenleme.** Odaktaki alanda imleç; yazılan karakter, Geri Silme,
   Delete, oklar, Home, End (`ERK_KEY_*` büyür). Düzenleme tuşun
   varsayılan işi: `keydown` iptal edilirse yapılmaz; düzenleme `input`
   olayı, odak kaybında kullanıcı değeri değiştirdiyse `change`. İmleç
   sabit çiziliyor.
3. **İmlecin zamanı ve yeri.** İmleç host'un saatiyle yanıp sönüyor (B6:
   motor saati `tick`'ten alıyor, bir sonraki kareyi ne zaman istediğini
   söylüyor; C-ABI'de de); tıklama imleci tıklanan yere koyuyor; imleç
   görünür kalacak kadar kaydırma. `placeholder`.
4. **Seçim ve pano.** Fareyle ve Shift+okla seçim, seçimin boyanması,
   Ctrl+A/C/X/V. Pano karar 5'teki gibi: C-ABI'de ve ekransız kipte host'un
   geri çağrısı, pencere kipinde platform panosu (bağımlılık kararı bu
   PR'da, lisans denetimiyle).
5. **IME ve imlecin dikdörtgeni.** Ön düzenleme ve onay girdi türleri,
   altı çizili kompozisyon, imlecin dikdörtgeni; Türkçe ve CJK girişi;
   `break-spaces`, `tab-size`; `size`, `cols`, `rows`.

### M5.9: Davranışı olan elemanlar

- [x] Üst katman (top layer): `<dialog>`'un, `popover`'ın ve M5.10'daki
  `select` listesinin çizildiği, sayfanın üstündeki katman.
- [x] `<details>`/`<summary>`, `<dialog>` (modal ve değil), `popover`
  özniteliği, `commandfor`/`command`: açılır menü, akordeon ve diyalog
  host'a gitmeden çalışıyor; her biri Chrome referans sayfasıyla.

Dört PR (2026-11-09):

1. **`<details>`/`<summary>`.** Kapalıyken yalnızca özet (çıplak metin de
   gizli, kutusu ve odağı yok); özete basış ya da odaktaki özette Enter
   ve Space tıklamanın varsayılan işi olarak açıp kapatıyor, ardından
   `toggle` olayı; `name` ile grup; `:open`; açılır işaret. Tıklamanın
   varsayılan işi için `erk`'te bir yol (`click_default`, tuşların
   `key_default`'u gibi): sonraki PR'lardaki düğmeler de onu kullanır.
2. **Üst katman ve `popover`.** Sayfanın üstündeki katman (görüntü alanına
   göre konumlanan, her şeyin üstünde çizilen öğeler, sırayla); `popover`
   (`auto`, `manual`), `popovertarget`, dışarıya basış ve Escape ile
   kapanma, `:popover-open`, `beforetoggle`/`toggle`.
3. **`<dialog>`.** Modal olmayan (`open`) ve modal (üst katmanda,
   `::backdrop`, dışı etkisiz, odak içine, Escape `cancel` ve `close`),
   `:modal`; host'un açıp kapatması için C-ABI.
4. **`commandfor`/`command`.** Düğmeden diyalog ve popover komutları,
   özel komutlar (`--x`) host'a olay olarak.

### M5.10: Diğer kontroller

- [x] `checkbox`, `radio` (gruplu), `button` (yerli görünüm),
  `select` (açılır listesi M5.9'un üst katmanında, sayfa içinde); `:checked`, `:disabled`; `<form>` gönderimi (`SUBMIT`, iptal
  edilebilir). Referans sayfası ve altın görüntü. Liste DOM'un üst
  katmanında değil, sayfanın kendi çizimiyle içeriğin üstünde
  (yürütme notları, dördüncü PR).

### M5.11: Erişilebilirlik

- [x] AccessKit: DOM'dan erişilebilirlik ağacı (rol, ad, değer, durum;
  `role`, `aria-*`, `<label>`), etkinleşmeyle kurulan ve kirli düğümlerle
  eşitlenen ağaç (B8). Ağacın içeriği testli; bir ekran okuyucuyla
  (Windows'ta Narrator ya da NVDA) form etiketlerinin okunduğu elle
  doğrulanıp notlara yazılmış.

Üç PR (2026-11-19):

1. **Çekirdeğin ağacı.** `erk-renderer` son karenin belgesinden,
   stillerinden ve kutularından bir erişilebilirlik ağacı çıkarır:
   düğüm başına rol, ad, değer, durumlar (işaretli, devre dışı, odakta,
   açık), başlık düzeyi, görüntü alanındaki kutu ve çocuklar. Tipler
   Erk'in kendi düz verisi (`messages.rs`: `AccessNode`, `AccessRole`),
   AccessKit'in değil: çekirdeğin dış yüzeyi düz veri ve prelude
   tipleriyle sınırlı (`check-renderer-surface.sh`), aynı veri ileride
   C-ABI'den geçecek. Rol önce `role` özniteliği (bilinen bir rolse),
   yoksa HTML-AAM'in örtük rolü; ad önce `aria-labelledby`, sonra
   `aria-label`, kontrollerde `label`, `img`'de `alt`, düğme, bağlantı,
   başlık ve seçenekte içindeki metin, en son `title` (accname'in bir
   alt kümesi). Kutusu olmayan (`display: none`), `visibility: hidden`
   ya da `aria-hidden="true"` olan eleman ve içindekiler ağaçta yok.
   Yeni bağımlılık yok.
2. **AccessKit ve tembel eşitleme.** `erk` ağacı AccessKit'e çevirir ve
   winit'in bağdaştırıcısıyla (`accesskit_winit`) platforma verir (yeni
   bağımlılık: lisansı `deny.toml`'da, boyutu bütçeye karşı ölçülmüş).
   Ağaç bağdaştırıcı isteyene kadar kurulmaz; sonra yalnızca değişen
   düğümler gönderilir (günlüğün değişiklikleri ve odak, B8 bunu
   ölçer). Odak ve "tıkla" eylemleri ekran okuyucudan motora gelir.
3. **C-ABI ve kabul.** Kendi penceresini süren host için ağacın C-ABI
   yüzü; ekran okuyucuyla (Narrator ya da NVDA) form etiketlerinin
   okunduğunun elle denenmesi. Bu denemeyi bir insan yapar: sonuç
   notlara yazılır.

### M5.12: Temel geçişler

- [x] `transition` ile `color`, `background-color`, `opacity`, `transform`:
  doğrusal enterpolasyon ve standart zamanlama eğrileri, zaman host'un
  `now_ns`'inden; altın görüntüler belirli zamanlarda.

Stylo 0.20'nin servo kipi geçişin kendisini yapıyor (2026-11-23'te
okundu): `process_animations` stil değişince geçişi başlatır, çalışan
geçişi tersine çevirir, ara değeri zamanlama eğrisiyle hesaplar ve geçiş
kuralını basamağın `Transitions` düzeyine koyar. Bunun için bir
`DocumentAnimationSet` ve `current_time_for_animations` ister; Erk bugün
her karede boş bir küme ve 0 veriyor. Geçişin durumunu (bekliyor,
çalışıyor, bitti) ilerletmek ve geçişteki elemanı her karede yeniden
stillemek Servo'da betik iş parçacığının işi: Erk'te restyler'ın.

İki PR (2026-11-23):

1. **Geçişlerin çekirdeği.** `Restyler` kareler arasında bir
   `DocumentAnimationSet` tutar; zaman sayfanın saatinden (`now_ns`,
   saniyeye çevrilmiş) gelir. Her karede önce geçişler saate göre
   ilerler: başlama zamanı gelen çalışır, süresi dolan biter. Geçişi süren
   ve yeni biten her eleman `RESTYLE_SELF` ipucuyla yeniden stillenir; değer
   Stylo'nun eğrisinden gelir, hasar (boyama, yerleşim) var olan yoldan
   çıkar. Belgeden çıkan elemanın kümesi silinir: `OpaqueNode` arena
   indeksidir, aynı yuvaya gelen başka bir eleman onu devralmamalı.
   Görüntü alanı değişip restyler yenilenince küme yenisine taşınır, geçiş
   yarıda kesilmez. Kâhin (sıfırdan stil) kümenin bir kopyasını aynı anda
   görür: aynı belge aynı zamanda aynı değerleri vermeli (karar 9).
   Geçiş sürerken kare her turda gereklidir ve `next_tick` bir sonraki
   karenin zamanını söyler (60 Hz: şimdi + 16,67 ms; host vsync'e göre
   erken ya da geç çağırabilir, değer saatten hesaplandığı için kayma
   olmaz). `@keyframes` animasyonları kapsam dışı (sözleşme §7: M9);
   Stylo onları da başlatırdı, ama Erk onları ilerletmediği için yarım
   çalışırlardı. Ne olduğu bu PR'da denenir, kararı notlara yazılır.
   Sözleşme §7 ve `css-support` bu PR'da: özellik onunla geliyor.
2. **Altın görüntüler, fuzz ve ölçüm.** Dört özellik ve standart eğriler
   (`linear`, `ease`, `ease-in`, `ease-out`, `ease-in-out`, `steps()`,
   `cubic-bezier()`) için belirli zamanlarda altın görüntüler; fuzz
   yorumlayıcısına saati ileri alan bir işlem (kâhin geçişin ortasında da
   denetler); geçişteki düğümlerin kare başına maliyeti için bir ölçüm
   (açık soru: "geçişler ve artımlılık").

### M5.13: Bellek

Erk'in hedefi az bellek; 2026-10-12'nin ölçümü bunu tutmuyor. Kabulden
önce, M5'in son adımı (proje sahibinin kararı, 2026-10-12).

| Ölçüm (yayın derlemesi, kabuk, 2026-10-12) | Çalışma kümesi | Özel bellek |
|---|---|---|
| `m2-demo.html`, CPU raster'ı (`--cpu`) | 40,8 MB | 23,7 MB |
| `m2-demo.html`, GPU (vello_hybrid, varsayılan) | 194 MB | 344 MB |
| `erk-10000.html`, CPU raster'ı | 485 MB | 472 MB (eleman başına ~15 KB) |
| `erk-10000.html`, GPU | 633 MB | 793 MB |

- [x] Önce ölçüm: belleğin nereye gittiği aşama aşama (DOM, stil, yerleşim
  ağacı, şekillendirme önbelleği ve paragraf sonuçları, tutulan liste,
  yazı tipleri, raster ve GPU tamponları), sayaçlı ayırıcıyla (C-ABI'nin
  bellek testindeki gibi) ve ölçüm aracında bir bellek senaryosuyla (B16:
  açılışta ve kaydırmada tepe ve kalıcı bellek). Ölçülmeden doğrulanmayacak
  şüpheler: paragraf düzeninin iki kopyası (önbellekte kırılmamış, sonuçta
  satırlara bölünmüş), kalıcı yerleşim ağacının düğüm boyutu (Taffy
  önbelleği), eleman başına stil verisi, GPU yolunda wgpu ve vello_hybrid
  tamponlarının ön tahsisi. B16 (`crates/erk/examples/memory.rs`, ilk PR).
- [x] Hedefler (proje sahibinin, 2026-10-12): küçük sayfada CPU raster'ıyla
  özel bellek 24 MB'tan 12–14 MB'a; `erk-10000.html`'de eleman başına
  15 KB'tan 3–4 KB'a (toplam 100–150 MB); GPU yolunun özel belleği ölçülüp
  ön tahsisi küçültülmüş (sayı ölçümden sonra). **Sonuç (2026-12-09):**
  kartlı sayfa 482,9 MB'tan 89,9 MB'a (eleman başına 3,0 KB; B16'nın
  yığını 1,9 KB) tuttu. GPU yolu küçük sayfada 345,8 MB'tan 117,0 MB'a
  indi. Küçük sayfa CPU'da 23,6 MB: 12–14 MB tutmadı (yığın 4,8 MB; kalan
  pencere tamponları, Windows'un yığın ve iş parçacığı payı, sistem
  kitaplıkları). Proje sahibi 2026-12-09'da bu seviyeyi yeterli buldu.
- [x] ~~Sciter ve Slint gibi hafif motorlarla karşılaştırma aynı sayfalarla ve
  aynı yöntemle ölçülür; ölçülmemiş sayı yayımlanmaz.~~ Yerini Electron ve
  Chrome karşılaştırması aldı (2026-11-23).
- [x] **Electron ve Chrome'la karşılaştırma (proje sahibinin kararı,
  2026-11-23; Sciter ve Slint'in yerine).** Aynı sayfalar, aynı boyut, GPU
  açık ve kapalı; Electron ve Chrome'un bütün süreç ağacı (tarayıcı, GPU,
  sayfa ve yardımcı süreçler) toplanarak, özel bellek ve çalışma kümesi.
  Sonuçlar testlerde, proje sahibinin göreceği bir tabloyla. Çıta: **en
  kötü senaryoda Erk, Electron'un belleğinin en fazla yarısı**, GPU
  yolunda da CPU yolunda da; olağan bir sayfada Electron ~200 MB iken Erk
  ~20 MB civarında (proje sahibinin gerekçesi: saf Rust bir motor).
  Electron'un indirilmesi (npm) proje sahibinin onayıyla.
  **Sonuç (2026-12-09, `tests/memory-compare/compare.ps1`, DX12):** GPU
  kapalı küçük sayfada %22, kartlı sayfada %45: çıta tutuyor. GPU açık %85
  ve %79: tutmuyor; açığın çoğu sürücünün ve wgpu'nun süreç başına payı
  (Intel'de ~45 MB). Proje sahibi bu seviyeyi yeterli buldu; GPU yolu açık
  soru olarak M5'in sonrasına kaldı (yürütme notları, kapanış).

Dışarıdan gelen öneriler (2026-10-13), Erk'in koduna ve kurallarına göre
değerlendirildi; tahmini kazançları ölçülmeden alınmadı:

| Öncelik | Öneri | Değerlendirme |
|---|---|---|
| P0 | Önce ölçüm: `dhat` ile yığın profili, aşama aşama sayaç | **Alındı.** `dhat` (MIT/Apache) yalnızca ölçüm aracında, bir özelliğin arkasında; çekirdeğin bağımlılığı olmaz. Aşama sayacı C-ABI'nin bellek testindeki sayaçlı ayırıcıyla: ayrıştırma, stil, yerleşim, metin, liste ve raster sonrasında canlı bayt (B16) |
| P1 | Paragraf düzeninin iki kopyası | **Alındı, mekanizması düzeltilerek.** Parley'nin satırları kendi glif dizisinin dilimleri; kopya Erk'te: `ShapeCache` paragrafın kırılmamış düzenini, `ShapedText` kırılmış kopyasını ayrı tutuyor (M5.4 ikinci PR). Tek kopyaya inmenin yolu (kırılmış düzeni önbellekte tutmak ya da önbelleği sonuçla paylaşmak) ölçümden sonra seçilir |
| P1 | Stylo'nun stil paylaşımı | **Alındı, denetim olarak.** Aynı stilli 10 bin kart aynı `Arc<ComputedValues>`'u paylaşmalı; restyler'ın yolunda Stylo'nun paylaşım önbelleğinin çalıştığı, karede farklı `Arc` sayısıyla ölçülür |
| P2 | DOM: çocuk `Vec`'i yerine kardeş bağları | **Zaten öyle.** `erk-dom` ilk günden `first_child` / `next_sibling` / `last_child` bağlarıyla (M0) |
| P2 | DOM: öznitelikler için `SmallVec` ve interning | **Ölçüme bağlı.** Adlar zaten atom (`QualName`); değerler `String`. 30 bin elemanda birkaç MB beklenir; restyler'ın yuvalarında okunan özniteliklerin ikinci kopyası da ölçülür |
| P3 | GPU: Vello'nun compute tamponları | **Düzeltilerek alındı.** Erk vello_hybrid kullanıyor (şeritler CPU'da, ince raster GPU'da); klasik Vello'nun compute ve bump tamponları yok. 344 MB'ın kaynağı ölçülür: wgpu cihazı ve sürücünün yığınları, swapchain görüntüleri, görüntü ve glif atlası; arka uç seçimi (Vulkan, DX12) de |
| P4 | Fontlar için `memmap2` | **Bu hâliyle reddedildi.** Çekirdek G/Ç yapmaz, yazı tipleri host'tan gelir; `Mmap::map` `unsafe` ister ve `unsafe` yalnızca iki listelenmiş crate'te; eşlenen dosya altından değişirse tanımsız davranış. Yerine: gömülü fontların (ikilide, paylaşımlı sayfalar) ve host'un yüklediği yüzlerin payı ölçülür, yalnızca gereken yüzler yüklenir. Eşleme ancak `docs/design/` altında bir kararla |
| — | Display list için `bumpalo` arenası | **Reddedildi.** Display list raster'a taşınan düz, sahipli veri (proje kuralı, `list.rs`: ödünç ve `Box` yok); arenaya bağlı ömürler bu sınırı bozar. Liste artık kareler arasında tutuluyor ve görünür öğelerle sınırlı (M5.6) |
- [x] Muhafız: bellek bütçesi CI'da (ikili boyut bütçesi gibi): B16'nın
  kalıcı belleği `.github/memory-budget.txt`'teki tavanın altında,
  yükseltme `# raised:` gerekçesi ister. Bütçeyle aynı PR'da gelir.

#### M5.13 Bellek Optimizasyonu Uygulama Sırası (2026-11-04)

Bellek tüketimini düşürürken Erk'in en önemli avantajı olan artımlı render hızını (60 FPS p95 hedefi) ve W3C standart uyumunu korumak esastır. Kanıtlanmamış varsayımlar veya erken backend değişiklikleri yerine şu 6 adımlı ampirik sıra izlenir:

1. **M5.13-A: B16 Bellek Profilini Çıkar (Temel Adım):**
   - CPU ve GPU yollarında belleğin nereye gittiği aşamalara ayrılır: DOM, Stylo, Taffy, Parley, Display List, Raster, wgpu ve Sürücü.
   - Private Bytes (taahhütlü sanal bellek) ile Working Set (fiziksel resident bellek) birbirine karıştırılmadan; açılış, kaydırma ve boşta bekleme durumları ayrı ayrı profillenir (`dhat`, ETW/VMMap).
2. **M5.13-B: GPU Bellek Maliyetini İncele (Renderer Değiştirmeden):**
   - Backend değiştirmeden önce 344 MB'ın kaynağı belirlenir: wgpu staging alanları, render kaynakları, CPU fallback tamponlarının (`self.cpu_frame`) bırakılma/decommit anı ve aynı Windows donanımında DX12 vs. Vulkan karşılaştırması.
3. **M5.13-C: Parley Veri Tekilleştirmesi:**
   - Gerçekten çift tutulan metin verileri (`ShapeCache` ve `ShapedText`) belirlenir. Performans (kare süresi) düşürülmeden tekilleştirme uygulanır.
4. **M5.13-D: DOM ve Öznitelik Kompaktlaştırma:**
   - Tekrarlanan string'ler için interning, `SmallVec` kullanımı ve gereksiz heap tahsislerinin azaltılması. 10.000 düğümlü sayfada düğüm başına maliyet optimize edilir.
5. **M5.13-E: Stylo Denetimi:**
   - Stylo'nun kendi `StyleSharingCache` mekanizmasının etkinliği doğrulanır. Yeni bir paylaşım katmanı yazılmadan önce mevcut önbellekleme davranışı ölçülür.
6. **M5.13-F: CI Bütçesi ve Regresyon Muhafızı:**
   - Her optimizasyonun bellek kazancı ve FPS üzerindeki etkisi ölçülür; p95 kare süresi veya doğruluk kâhini bozulmadan `.github/memory-budget.txt` tavanı kilitlenir.

#### Karar bekleyen öneriler (2026-11-05)

Proje sahibinin yönü (2026-11-05): Erk'in ileride kullanılacağı yer 1–2 GB
RAM'li gömülü Linux cihazlar; Erk cihazın tek arayüzü, etrafında masaüstü
yok. Bu yüzden winit olmadan doğrudan Wayland ile konuşması, hızlı ve az
bellekle çalışması isteniyor. Bugünkü rota değişmedi: aşağıdakiler M5.13
başlarken, B16'nın ölçümüyle birlikte karara bağlanır.

| Öneri | Erk'te bugün | Değerlendirme (karar M5.13'te) |
|---|---|---|
| Gömülü hedef: 1–2 GB RAM'li cihaz sınıfı, masaüstüsüz Linux, doğrudan Wayland (winit yok) | Pencere, girdi ve IME winit'te; winit'in varsayılan özellikleri Wayland'ı açık getiriyor, Wayland oturumunda doğrudan Wayland istemcisi (pencere süslemesi `wayland-csd-adwaita` ile). Pano `arboard` ile yalnızca X11: XWayland'sız cihazda Erk kendi panosuna düşer | winit'i bırakmak pencereyi, girdiyi, IME'yi (Wayland `text-input`), ölçeği ve kare zamanlamasını Erk'in yazması demek: `docs/design/` altında bir karar. Kazancı ölçülmeli: winit'in kendi belleği küçük olabilir, asıl pay B16'da görülür; ara yol winit'in gereksiz özelliklerini (X11, pencere süslemesi) kapatmak. Ölçüm bir referans cihazda yapılır. Wayland panosu iki yolda da gerekli |
| Stylo'yu çatallayıp Erk'in desteklemediği CSS'i kod tabanından silmek | Stylo servo kipinde derleniyor: Gecko'ya özgü özellikler zaten yok | İkili boyutunu kesin küçültür (gömülü depolama için değerli); RAM'e etkisi B16'daki stil payına bağlı, hesaplanmış stil yapıları öğeler arasında `Arc` ile paylaşılıyor. Bedeli: her html5ever ve Stylo yükseltmesinde çatalın yeniden uyarlanması (ikisi birlikte yükseltilir), `deny.toml`'daki MPL notunun ("Erk onları yamalamıyor") değişmesi, ayrıştırılmayan özelliklerle `@supports` ve yedek bildirimlerin davranışı (WPT ve Chrome referansı yakalar). M5.13-E'de karar |
| Masaüstüne göre ayarlı önbellekleri gömülüye göre kısmak | Stylo'nun önbellekleri (stil paylaşımı, kural ağacı, font ölçüleri); Erk'in şekil önbelleği, tutulan yerleşim ve liste, döşeme özetleri | Erk'in önbellekleri artımlı çizimin kendisi: kısılınca kare süresi artar (3. ilke). Öneri: "masaüstü" ve "gömülü" iki profil, ikisinin de bellek bütçesi ve p95'i CI'da (M5.13-F) |
| Kademeli silme: ekran dışının piksellerini at, yerleşimi tut | Erk ekran dışı piksel tutmuyor: kare görüntü alanı boyunda, döşemeler yalnızca karenin özetleri (`damage.rs`) | Pikselde silinecek bir şey yok. `erk-10000.html`'in CPU yolundaki 472 MB'ı (eleman başına ~15 KB) her eleman için tutulan veriden geliyor olmalı (stil, yerleşim ağacı, şekillenmiş metnin iki kopyası): B16 gösterecek. Önerinin tersine ağır olan, "hafif" sayılan katman olabilir. Aday: ekran dışındaki paragrafların şekillenmiş metnini bırakıp yaklaşınca yeniden şekillendirmek, kare bütçesiyle ölçülerek |
| Kaydırma tamponu: ekranın üstü ve altı hazır | Display list iki ekranlık bir bantla sınırlı (`display::band`, p2-incremental §3.7.1); bant içinde kaydırma listeyi değiştirmiyor | Var. Bandın genişliği bir ayar olabilir (gömülü profilde dar) |
| Kaydırmayı kompozitör iş parçacığına vermek: çizilmiş dokuyu GPU'da kaydırmak | M9'da planlı (kaydırma katmanı başına döşeme önbelleği) | Hız kazandırır, belleği artırır (ekrandan büyük dokular): diyetin aracı değil. B15'in p95 < 8,3 ms hedefi bugün bu olmadan tutuyor |
| Görünür elemanları R-Tree ile bulmak | `Extents`: her düğüm alt ağacının kapsamını tutuyor, liste kurulurken bantla kesişmeyen alt ağaçlar gezilmiyor (belge ağacı üzerinde fiilen bir BVH). İsabet testi son karenin bölgelerini doğrusal tarıyor | Liste için var. İsabet testinin taraması ölçülür ve pahalıysa bir indeks adayı; ayrı bir R-Tree bellek de ister |
| "470 MB'tan 30–50 MB'a, 120 Hz korunarak" | 472 MB ölçülen (`erk-10000.html`, CPU); hedef 2026-10-12'de 100–150 MB kondu | 30–50 MB bir iddia, ölçüm değil; hedef B16'dan ve referans cihazdaki ölçümden sonra yeniden konur. 120 Hz'in kare bütçesi 8,3 ms, B15'in hedefiyle aynı |

Gömülü host'un şekli (öneri, 2026-11-05; dışarıdan gelen bir önerinin
Erk'in bağımlılık kurallarına göre düzeltilmiş hâli):

- **Hedef profili (proje sahibinin yön bilgisi, 2026-11-05; bağlayıcı
  sayılar M5.13'te ölçümle konur).** Masaüstüsüz Linux, X11 yok; `cage`
  gibi tek uygulamalı (kiosk) bir Wayland kompozitörü. Ortalama hedef
  Raspberry Pi sınıfı kartlar; taban örneği Orange Pi Zero 3W (AllWinner
  A733: 2 × Cortex-A76, 6 × Cortex-A55; PowerVR BXM-4-64, üreticiye göre
  GLES 3.2 ve Vulkan 1.3).
  - **Bellek.** Kartta daha fazlası olsa da hesap 1–2 GB'lık cihaza göre
    yapılır. 2 GB cihazın tamamı: işletim sistemi, kompozitör ve çerçeve
    tamponları (4K'da RGBA kare başına 33 MB) da oradan yer. Erk'in kendi
    bütçesi bunun içinde, çok daha küçük bir sayı; M5.13'te B16'nın
    ölçümünden sonra CI'a konur. Bugünkü ölçümle `erk-10000.html` CPU
    yolunda 472 MB, GPU yolunda 793 MB: 1 GB'lık bir cihaza sığmaz.
  - **Kare bütçesi.** 60 Hz, 16,7 ms (masaüstünün B15 hedefi 8,3 ms).
  - **GPU.** Kartın GPU'su sistem RAM'ini paylaşıyor: GPU yolunun ayırdığı
    her şey bellek bütçesinden düşer (Windows'ta küçük sayfada GPU yolu
    344 MB, CPU yolu 24 MB özel bellek). Hangi yolun daha az bellekle
    yeterince hızlı olduğu cihazda ölçülür. PowerVR'ın Vulkan'ı büyük
    olasılıkla üreticinin kapalı sürücüsüyle geliyor; Mesa'nın açık kaynak
    sürücüsünün bu GPU'yu desteklediği doğrulanmadı.
  - **Geri düşüş.** GPU açılamazsa Erk bugün de CPU raster'ına (vello_cpu)
    kendisi düşüyor; kare bugün softbuffer üzerinden gidiyor (Wayland'da
    `wl_shm`, araya bir kopya), doğrudan `wl_shm` kiosk host'uyla gelir.
  - **M5.13'ten önce cihazda doğrulanacaklar (açılış listesi).** Üreticinin
    BSP'si (işletim sistemi imajı ve çekirdek); GPU sürücüsü (`vulkaninfo`
    ile `VK_KHR_wayland_surface`, EGL); `cage`'in (wlroots) DRM/GBM
    üzerinden GPU ile açılıp açılmadığı (açılmazsa wlroots'un CPU ile çizen
    yolu); panelin çözünürlüğü (1080p ya da 4K) ve tazeleme hızı.
  - **Açık sorular.** Kartın desteklediği iki bağımsız ekran: Erk bugün
    süreç başına tek pencere açıyor. UI ve raster iş parçacıklarının büyük
    çekirdeklere (A76) düşmesi host'un işi.
- **Host'un yeri.** winit `erk`'te yaşıyor ve C-ABI (`erk-ffi`) de `erk`'e
  bağlı: her host bugün winit'i getiriyor. Yeni bir crate `erk-renderer`'a
  doğrudan bağlanamaz (muhafız: kabuk motora yalnızca `erk` üzerinden
  ulaşır). Doğru şekil: `erk`'te winit, softbuffer ve `arboard` bir `window`
  özelliğinin arkasına alınır; kiosk host'u ayrı bir crate olarak `erk`'i
  bu özellik olmadan kullanır ve Wayland'ı `smithay-client-toolkit` ile
  kendisi konuşur; bağımlılık muhafızının izin listesine eklenir.
- **Kullanacağı yüzey zaten var.** CPU yolunda `App::headless`, `frame`,
  `input`, `tick` ve `next_tick`, `caret_rect`, `Clipboard`; GPU yolunda
  `RasterThread::on_window` `raw-window-handle`'ı olan her yüzeyi alıyor,
  wgpu Wayland yüzeyini (Vulkan ya da GLES) kendisi bağlıyor: dmabuf'u elle
  yönetmek gerekmiyor.
- **Kazancın kaynağı, ölçülecek.** winit'in Wayland arka ucu zaten
  `smithay-client-toolkit` üzerine kurulu: winit'i atmanın kendi bellek
  kazancı küçük olabilir. Asıl kazançlar: kareyi doğrudan Wayland'ın
  paylaşımlı bellek tamponuna (`wl_shm`) çizmek (bugün raster'ın kendi
  tamponu, sonra softbuffer'a bir kopya: kare boyunda bir tampon ve bir
  kopya), Erk'in döşeme hasarını (`damage.rs`) `wl_surface.damage_buffer`
  ile kompozitöre vermek, kareyi `wl_surface.frame` geri çağrısıyla
  zamanlamak, pencere süslemesi (CSD) olmamak.
- **Riskler.** Klavye düzeni (Türkçe) xkbcommon ister: Linux'ta işletim
  sisteminin kütüphanesi, winit de onu kullanıyor. CJK IME kompozitörün
  `text-input-v3` desteğine bağlı: `cage`'in desteklediği doğrulanmalı.
  Pano `wl_data_device` ile (`smithay-clipboard` bir aday, lisans ve boyut
  denetimiyle).
- **Zaman.** Cihaz profili ve CPU/GPU kararı M5.13'te, ölçümle; `erk`'in
  özellik ayrımı ve kiosk host'u M8'de (ürünleşme) ya da ayrı bir taşta.

#### PR dökümü (2026-11-23, B16'nın ilk ölçümünden sonra)

B16'nın bulguları yürütme notlarında (M5.13). Sıra, ölçülen paya göre:

1. **Ölçüm (M5.13-A).** B16: `erk`'in `memory` örneği, dhat'i global
   ayırıcı yapıp (yalnızca dev-dependency, hiçbir host'a gitmiyor) iki
   sayfayı açıyor, çiziyor, kaydırıyor, bekletiyor; her adımda canlı ve
   tepe yığın, sonunda canlı yığın ayırma yerine göre katmanlara bölünmüş.
   Süreç düzeyindeki sayılar (özel bellek, çalışma kümesi) kabukla, aynı
   gün. Hiçbir şey kısılmıyor.
2. **Yerleşim düğümü.** `erk-10000.html`'de yığının yarısı (221,6 MB) tek
   bir dizi: arenanın her yuvası için bir `LayoutNode` (2064 bayt), kutusu
   olmayan yuvalar (metin, boşluk, `display: none`) dahil. Kutusu olmayan
   yuvanın bedeli küçülür, paragrafa özgü alanlar (`Paragraph`,
   `InlineLayout`, sonuç, seçenek etiketleri) tek bir kutuya girer.
   Kâhin, B1 ve B15'in p95'i korunur (3. ilke).
3. **Paragrafın tek kopyası (M5.13-C).** Her paragrafın Parley düzeni üç
   kez tutuluyor (önbellekteki kırılmamış düzen, `shape_text`'in kopyası,
   yerleşimin kopyası): kartlı sayfada metnin 150 MB'ının çoğu. Paylaşım
   ya da tek kopya, kare süresi ölçülerek.
4. **Küçük sayfa.** 27,5 MB özel belleğin 7,6 MB'ı yığın; kalanın
   kaynağı (iş parçacığı yığınları, sistem yazı tiplerinin taranması,
   pencerenin tamponları, ayırıcının kendi payı) ölçülür. Yığının içinde:
   raster'ın kare boyunda iki tamponu (3,7 MB), yazı tiplerinin raster
   tablolarına kopyası (1,2 MB), yerleşimin ayırdığı boş yuvalar (1,6 MB).
5. **GPU yolu (M5.13-B).** Sayfadan bağımsız ~320 MB'ın kaynağı.
6. **DOM ve Stylo (M5.13-D, E).** DOM 17,9 MB (arena 15 MB), Stylo 0,2 MB:
   ölçüm şimdilik bunları öne almıyor.
7. **Electron ve Chrome'la karşılaştırma** (2026-11-23): aynı sayfalar,
   GPU açık ve kapalı, süreç ağacının toplamı; çıta en kötü senaryoda
   Electron'un yarısı. Diyetin her adımından sonra yeniden koşar.
8. **Bütçe muhafızı (M5.13-F).**

#### Görünmeyen paragrafın metni (tasarım notu, 2026-12-03)

Paragraf diyetinden (yirmi dördüncü PR) sonra kartlı sayfanın yığını 89,1
MB. CPU yolunda çıta için (Electron 173,9 MB, Erk en çok ~87 MB özel
bellek) yığının ~43 MB'a inmesi gerekiyor. Eleman başına yapılar (kutu,
DOM, stil yuvaları, `LaidOut`, kaydırma tablosu) birkaç PR'da belki 10 MB
daha verir; geriye tek büyük kalem kalıyor: paragrafların şekillenmiş
metni.

**Ölçüm (B16, `main` + paragraf diyeti; ayırma yerine göre).**

| Ne | MB | Blok |
|---|---:|---:|
| Parley'in düzeni (kümeler, glifler, koşular, satırlar), `shape_kept` altında | 27,9 | 140 007 (paragraf başına 7) |
| `Arc<InlineLayout>` (Parley'in `Layout` yapısı ve Erk'in satır kaydırmaları) | 7,4 | 20 002 |
| Şekil önbelleğinin tablosu | 3,0 | 1 |

800×600'de bir karede ~10 kart görünüyor, 20 001 paragrafın ~20'si. Display
list görünümün çevresindeki bantla sınırlı (M5.6, `display::band`: görünüm
ızgarasında iki görünüm boyu). Bu yüzden bu 35 MB'ın %99'u hiç boyanmayan
paragraflara ait.

**Paragrafın düzenini kim okuyor.**

| Okuyan | Neyi | Banttan uzak paragrafta |
|---|---|---|
| Display list (`text_fragments`, `glyph_runs`, açılır işaret) | Satırlar, glifler | Okumuyor: bant dışı atlanıyor |
| Kaydırma kapsamları (`scroll.rs`) | Yalnızca `width()` ve `height` | Özet yeter |
| `ShapedText::new` (`decorations`, `band`) | Satırlar | Yapılırken bir kez, sonuç saklanıyor |
| Satır içi blok ve esnek kutu taban çizgisi (`baseline`) | İlk ve son satırın taban çizgisi | Özet yeter |
| Metin alanının imleci, seçimi, IME'si, `caret_scroll` (`page.rs`) | `Cursor`, `Selection` | Yalnızca alan: alanlar hiç uyutulmaz |
| Seçim kutusunun açılır listesi (`picker.rs`) | `width()`, `height` | Özet yeter |
| Şekil önbelleği (aynı içerik, başka genişlik) | Kırılmamış düzen | Uyuyan paragraf yeniden şekillenir |

Belge metninde seçim yok (M7). Bugün imleci ve seçimi olan tek metin, metin
alanlarının metni.

**Seçenekler.**

1. **Uyutmak (öneri).** Banttan uzak bir paragrafın `Arc<InlineLayout>`'u
   bir özetle yer değiştirir: genişlik, yükseklik, satır sayısı, ilk ve son
   satırın taban çizgisi, kırıldığı genişlik, `band`. Özet ~40 bayt, toplam
   ~0,8 MB. Paragraf (`Arc<Paragraph>`), satır içi kutuların genişlikleri ve
   renkler kalır; yeniden şekillendirmek için gereken her şey bunlar.
   Kazanç ~35 MB yığın ve 160 bin blok: Windows yığınının blok başlıklarıyla
   (~16 bayt) birlikte ~37 MB özel bellek.
2. **Boyamaya yetecek sıkı bir kopya.** Glif kimliği ve konumu (~8 bayt);
   Parley'in kümesi bırakılır. Kazanç ~20 MB, kaydırmada iş yok. Reddedildi:
   metnin ikinci bir temsili (kalemlerden biri tam da ikisini teke
   indirmekti), boyama yolunun yeniden yazımı. İmleç ve isabet yine
   Parley'i ister, genişlik değişince yine yeniden şekillendirmek gerekir.
3. **`content-visibility: auto`.** Chrome'un aynı soruna cevabı; yazar seçer,
   `contain-intrinsic-size` tahmini boyutu verir. Ama Stylo 0.20'de bu
   özellikler yalnızca Gecko kipinde (`longhands.toml`, `engine = "gecko"`),
   servo kipine almak çatal ister (M5.13-E kararı). Ayrıca kullanmayan
   sayfaya bir şey kazandırmaz; çıta en kötü senaryo için. Sonra bir ipucu
   olarak gelebilir, uyutmanın yerine geçmez.
4. **Parley'in kümesini küçültmek.** Üst akışın işi, Erk'in değil.

**Uyutmanın maliyeti (ölçüm, bu makine, yayın derlemesi).** Kartlı sayfada
bir karede 1 ve 40 açıklamanın metni değişince (geçici bir senaryo, commit'e
girmedi) yerleşim 26,3 ms'den 28,0 ms'ye çıkıyor: paragraf başına ~44 µs.
B14'te (açılış, 20 001 paragraf, yerleşim 871 ms) aynı oran. Bant her
kaydığında görünüme yaklaşan ~40 paragraf uyanır: ~1,7 ms. B15 bugün
medyan 8,7 ms ve neredeyse tamamı raster (8,6 ms). Kaydırma karesine 1,7
ms eklemek bütçeyi (p95 < 8,3 ms) kendi başına deler.

**Tasarım.**

- **Üç bölge.** Bant (boyanan) ⊂ ılık bölge (bandın her yönünde bir görünüm
  boyu daha) ⊂ uyanık kalma sınırı (iki görünüm boyu daha). Ilık bölgeye
  giren uyanır, sınırın dışına çıkan uyur. Arada histerezis var: ileri
  geri küçük kaydırma uyandırıp uyutmaz.
- **Uyandırma kaydırma karesinde değil.** Ilık bölge bandın önünde.
  Uyandırma, karenin raster'ı beklerken ya da boşta, kare başına bir
  bütçeyle (ör. ≤ 1 ms, ~20 paragraf) yapılır. Bant uyuyan bir paragrafa
  ulaşırsa (sıçrayan kaydırma, `scrollTo`) display list onu o karede
  uyandırır. Bu doğru ama yavaş bir yedek, sayacı B15'te görünür.
- **Hiç uyumayanlar.** Metin alanları, açık seçim kutusunun satırları,
  imleç ya da kompozisyon olan her paragraf.
- **Tepe.** Yığın tepesi işletim sistemine geri dönmüyor (B16: tepe 96,2,
  son 89,1 MB). Açılışta 20 001 paragraf şekillenip sonra uyutulursa özel
  bellek tepede kalabilir. Bu yüzden açılışta bant ve ılık bölge belli
  olmadan önce, ölçülen her paragraf hemen uyutulur. Görünüme düşen ~40
  paragraf ilk karede uyanır (~1,7 ms, açılışın 1 000 ms'si yanında).
- **Genişlik değişince.** Bugün önbellekteki düzen yalnızca yeniden
  kırılıyor. Uyuyan paragrafın yüksekliği için yeniden şekillenmesi
  gerekir: pencere yeniden boyutlanırken kartlı sayfanın yerleşimi B14'ün
  yerleşimine (871 ms) yaklaşabilir. Ölçülmeden karar yok. İlk PR, `erk`'in
  ekransız uygulamasına boyut değişikliğini (motorda `Engine::resize` var,
  ekransız API'de yok) ve onu ölçen bir B senaryosu getirir; bugünkü
  yeniden kırmanın süresi o zaman bilinir.
- **Doğruluk.** Uyku display list'i değiştirmez: banttaki her paragraf
  uyanık. Kâhin (`verify_frame`) ve fuzz yorumlayıcısı bunu her karede
  denetler. Yeni testler:
  - Sayfanın baştan sona kaydırılması kâhine eşit.
  - Uyuyan paragrafın özeti uyanığının ölçüleriyle aynı.
  - Uyanık paragraf sayısı bantla sınırlı.
  - B16'nın yığını eşiğin altında.

**Beklenen sonuç ve kalan yol.** Yığın 89,1 → ~54 MB, özel bellek 133,6 →
~97 MB: Electron'un ~%56'sı. Çıtaya ~10 MB daha gerekiyor: eleman başına
yapılar ve ılık bölgenin boyu (ölçülerek). GPU yolunda bu not bir şey
değiştirmez; DX12'nin süreç başına ~120 MB'lık sabit payı ayrı bir karar.

**Sıra.** (1) Ekransız boyut değişikliği ve onu ölçen B senaryosu, bugünkü
maliyetle. (2) Özet ve uyku/uyanma, ılık bölge olmadan: kaydırma maliyeti
ölçülür. (3) Ilık bölge ve bütçeli uyandırma: B15 p95'i korunur. Her adım
kendi PR'ı, her biri B16 ve Electron karşılaştırmasıyla.

### M5.14: Kabul

- [x] 10 bin düğümlü belgede metin alanına yazarken p95 hedefi tutuyor;
  B1–B11 tabana karşı yayımlı; bellek hedefleri tutuyor; `roadmap.md`'de
  M5 "Bitti". Bellek: M5.13'ün kapanışındaki seviye proje sahibinin
  kararıyla yeterli (2026-12-09); bütçesi CI'da (B16).

### M5 kabulü

- [x] 10 bin düğümlü bir belgede bir metin alanına yazarken p95 kare süresi
  hedefi tutuyor (test ve ölçüm).
- [x] B1–B11 ölçümleri tabana karşı yayımlı (M5.14 notları, on altıncı PR).
- [x] Kısmi kare ile tam kare piksel piksel aynı (altın test).
- [x] Bellek hedefleri tutuyor ve bütçesi CI'da (M5.13).
- [x] Türkçe ve CJK IME girişi çalışıyor (test; gerçek IME ile elle).
- [x] Bir ekran okuyucu form etiketlerini okuyor (ağaç testi; ekran
  okuyucuyla elle).

---

## Yürütme Notları

### Plan

| Konu | Not |
|---|---|
| Tasarımdan sapmalar | Tasarımın M5.8'i dörde bölündü (karar 2); erişilebilirlik formlardan sonraya alındı (karar 3). Yol haritasının tasarımdan sonra eklediği maddeler planda: temel geçişler (2026-10-05 kararı, M5.12), canlı düzenleme temeli (M5.3). M4'ün M5'e bıraktıkları planda: `set_style_property` (M5.3), girdi/değişiklik/gönderim olayları ve varsayılan eylemin iptali (M5.7) |
| M5'e alınmayanlar | Satır içi elemanların kutu sorgusu (M4.5 notu): M7'nin denetim işiyle. `-webkit-box` hizalama hatası (M4.4'ün WPT notu): ayrı bir hata, M5'in kapsamı değil. Web fontları ve dış stil sayfaları: "Later" |

### M5.0

| Konu | Not |
|---|---|
| Ölçüm aracı | `crates/erk/examples/bench.rs` (`cargo run --release -p erk --example bench [B1 …]`): her senaryo kendi sayfasını ekransız bir uygulamada kuruyor, ısındırıyor, sonra her değişiklikten sonraki `tick`'i (kare hazırlama ve CPU'da boyama) ölçüyor; medyan, p95, p99, en yavaş, aşamaların medyanı (`last_frame_timings`) ve son karenin sayaçları. Planın dediği `measure` yerine yeni bir örnek: `measure` renderer'ın içinde, sayfa yükleyip yeniden boyuyor; senaryolar ise host gibi değişiklik yapıyor, `erk`'in API'si gerekiyor |
| Sayaçlar | `FrameStats { styled, laid_out, shaped, items }`: stillenen eleman, yerleşen kutu (belge düğümünün kutusu ve anonim paragraflar dahil), şekillendirilen paragraf, display list öğesi. `Engine::stats`, `erk`'te `frame_stats`. M5.3–M5.6'nın "yalnızca etkilenenler" testleri bunlarla yazılacak. İlk testte sayaç anonim paragrafları saymıyordu; test yakaladı, düzeltildi |
| Kâhin | `Page::build`: belgeden display list'e bütün hat, sayfaya hiçbir şey yazmadan. `prepare` onu çağırıp sonucu sayfaya yazıyor; `oracle` aynısını yazmadan çağırıyor, kare iş parçacığında (derin belgeler büyük yığın istiyor). `Engine::set_verifying` açıkken her karenin listesinin bir kopyası tutuluyor, `Engine::verify` belgeyi baştan hesaplatıp karşılaştırıyor; ilk farklı öğeyi, uzunlukları ya da tuval rengini söylüyor. Bugün iki yol aynı kodu çalıştırıyor; artımlı yol geldikçe `prepare` ayrışacak, `build` kâhin olarak kalacak. Display list tiplerine `Clone`, `Debug`, `PartialEq` geldi (yalnızca türetme; yüzey muhafızının kuralına dokunmuyor) |
| Muhafız | Fuzz yorumlayıcısı (`tests/script/`) her `tick`'ten sonra karşılaştırıyor: sabit tohumlu test ve iki `fuzz mutations` job'ı. Sabit test 6 sn'den 19 sn'ye çıktı (her kare iki kez hesaplanıyor). Kasıtlı ihlaller: karenin isabet bölgelerini atmak (kâhin yakaladı: "5 items … 14 items, part at item 0"), tuval rengini bir bit değiştirmek (kâhin yakaladı), son öğeyi atmak (yakalandı, ama kâhinden önce: atılan öğe bir `PopClip`'ti ve raster'ın katman dengesi düştü). Sayaç mutasyonları (stillenen hep 0, anonim paragraflar sayılmıyor) birim testiyle yakalandı |
| Taban (B1–B10) | 800×600, her karede tam yeniden hesap, CPU raster, yayın derlemesi, i7-10750H, 30 kare (B7 120). Tablo aşağıda |
| Bulgu | Karenin dörtte üçü yerleşim ve metin şekillendirmesi: B1'de 333 ms'nin 253'ü. Stil 9 ms (Stylo bütün belgeyi stillese de hızlı), display list 32, raster 33. Kazancın büyüğü M5.4 ve M5.5'te; M5.3'ün stil hasarı, yerleşimin neyi yeniden hesaplayacağını söyleyen girdi olduğu için sıra değişmiyor. Ölçümler gürültülü: aynı makinede ilk koşu B1'de 470 ms medyan verdi, ikincisi 333; her adım kendi karşılaştırmasını aynı oturumda tabanla yan yana koşmalı |
| B4 | `input:checked` formlar (M5.10) olmadan yok: `.card:has(.checked)` ve torundaki bir sınıf yerine geçiyor |
| B8, B9, B11 | B8 (erişilebilirlik) M5.11'le, B9 (artımlı / tam) ilk artımlı yolla, B11 (döşeme boyutu) M5.6'yla. Ölçüm aracı bunları söylüyor |
| p95 hedefi | **10 bin düğümlü belgede bir tuş vuruşunun karesi p95 ≤ 16,7 ms** (60 Hz'de bir kare), bu makinede, yayın derlemesi, 800×600, CPU raster. Taban (B1) p95 454 ms: hedef yaklaşık 27 kat. Gerekçe: değişen tek bir paragraf; stilin artımlısı bir elemanı, yerleşimin artımlısı (erken kesmeyle) bir paragrafı ve atalarını, kısmi sunum yalnızca hasar bölgesini boyar. Raster tek başına bugün 33 ms: hedef kısmi sunum olmadan tutmaz, bu yüzden M5.6'ya bağlı. Metin alanı M5.8'de gelince ölçüm gerçek bir alana yazmakla tekrarlanır |
| §9: Stylo snapshot'ı ve `unsafe` | Değiştirmiyor. Erk `TElement`'in snapshot yöntemlerini zaten uyguluyor (`has_snapshot`, `handled_snapshot`, ve beş `unsafe fn`'den biri olan `set_handled_snapshot`) ve Stylo'ya boş bir `SnapshotMap` veriyor. Snapshot'ın kendisi Stylo'nun güvenli `ServoElementSnapshot` tipi: kalıcı stil (M5.3) haritayı doldurmaktan ibaret, beş imzalı yüzey aynı kalıyor |
| §9: Kalıcı yerleşim ve arena | Yan tablo bugün de `NodeId::index()` ile indeksli. Kalıcı olunca her yuva düğümün neslini de tutar: nesli farklı bir yuva (silinip yeniden kullanılmış) yok sayılır ve kirli doğar, eski bir düğümün önbelleği yeni düğüme geçmez. Taffy'nin önbelleği o yuvanın `LayoutNode`'unda durduğu için aynı kuralla gider |
| §9: `vello_hybrid`'de kısmi sunum | Ön yön, M5.6'da ölçülerek: CPU yolunda kalıcı pixmap, yalnızca hasar bölgesinin yeniden boyanması ve `softbuffer`'ın `present_with_damage`'i (destekliyor); GPU yolunda tam yeniden boyama (bugün `nodes-1000` için 7,8 ms) ölçüm aksini gösterene kadar. Kalıcı bir doku ve makasla kısmi GPU boyaması, ölçüm gerektirirse ve M9'un döşeme önbelleğiyle sınırı çizilerek |
| §9: `contain` | M5.4'te `size`, `layout` ve `paint` değerleri (ve `strict`/`content` kısaltmaları) kendi referans sayfasıyla: `size` kutuyu içeriği boşmuş gibi boyutlar (bir yerleşim özelliği, yalnızca ipucu değil), `layout` bağımsız bir biçimlendirme bağlamı ve yeniden yerleşim sınırı, `paint` dolgu kutusuna kırpma. css-support.md'nin satırı o zaman "Supported" olur |
| Proje kuralları | "Artımlı her yol tam yeniden hesapla aynı display list'i verir" satırı kural takviminden kural tablosuna geçti: muhafız (iki yollu fuzz ve sabit test) artık var ve kasıtlı ihlallerle denendi |

Taban, M5.0 (ikinci koşu; süreler ms, sayaçlar son kare):

| | Senaryo | medyan | p95 | p99 | en yavaş | stil | yerleşim | display list | raster | stillenen | yerleşen | şekillenen | öğe |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| B1 | 10 bin eleman, bir metin | 333,14 | 453,82 | 543,80 | 543,80 | 8,60 | 252,72 | 31,60 | 33,43 | 10003 | 10003 | 8000 | 26002 |
| B2 | bir karede 100 metin | 338,85 | 383,90 | 388,37 | 388,37 | 8,52 | 251,06 | 30,92 | 34,02 | 10003 | 10003 | 8000 | 26002 |
| B3 | 1000 düzey, yaprağa sınıf | 7,83 | 9,43 | 9,99 | 9,99 | 1,58 | 3,59 | 0,65 | 1,55 | 1004 | 1004 | 1 | 1004 |
| B4 | 1000 kartta `:has()` | 30,50 | 44,14 | 46,21 | 46,21 | 2,24 | 14,81 | 3,99 | 8,78 | 2003 | 1003 | 1000 | 4002 |
| B5 | `contain: size layout` içinde, 10 bin | 329,23 | 449,11 | 523,23 | 523,23 | 8,76 | 249,87 | 31,17 | 33,01 | 10005 | 10004 | 8001 | 26005 |
| B6 | 5000 elemanda imleç | 166,34 | 216,91 | 221,26 | 221,26 | 4,43 | 126,39 | 14,64 | 17,19 | 5004 | 5005 | 4001 | 13002 |
| B7 | 5000 elemanda sürükleme | 165,81 | 213,92 | 220,00 | 225,08 | 4,17 | 123,76 | 17,03 | 16,81 | 5004 | 5004 | 4000 | 13004 |
| B10 | bir karede 100 toplu işlem | 330,17 | 458,53 | 533,64 | 533,64 | 9,02 | 250,35 | 30,87 | 32,24 | 10003 | 10003 | 8000 | 26002 |

### Dış öneriler (2026-10-08)

| Öneri | Karar |
|---|---|
| Sentetik senaryolar bir tuş vuruşunu iyi taklit etmeli: 10 bin kelimelik bir belgenin ortasındaki paragrafa tek karakter eklemek, satır içi `style="color: red"` değiştirmek gibi mikro değişiklikler | **Alındı.** Ölçüm aracına B12 (500 paragraf × 20 kelime, ortadaki paragrafa her karede bir karakter daha) ve B13 (10 bin elemanda bir `span`'ın satır içi rengi) eklendi; tabanları aşağıda. B13 bugün B1 kadar pahalı (349 ms): bir renk değişikliği yerleşimi ve 8000 paragrafın şekillendirmesini tetikliyor; karar 10'un ölçüsü bu. B12'de raster 57 ms (ekran metinle dolu): kısmi sunumun (M5.6) ölçüsü |
| Kirliliği tek bayrakta tutmamak; en az boyama, yerleşim ve stil düzeyleri | **Alındı, iki düzeltmeyle** (karar 10). Tasarımın bit kümesi zaten daha ince (stil, metin, yerleşim, boyama, erişilebilirlik); önerinin değeri bunu ölçülebilir bir kabule çevirmek: her düzey sayaçlarla test edilir. Düzeltmeler: genişlik değişince metin yeniden şekillendirilmez, yalnızca satırlara bölünür (şekillendirme metin ya da font değişince); sınıf değişince "her şey" değil, hesaplanan stil farkının söylediği kadarı çalışır |
| IME'nin aday penceresi için motor imlecin ekran koordinatını dışarı vermeli | **Alındı** (karar 6, M5.8). Planda yoktu. Dönüşümlerden geçmiş sınırlayıcı kutu, CSS ve cihaz pikseliyle; pencere kipinde winit'in `set_ime_cursor_area`'sı, C-ABI'de sorgu ve olay. Sözleşmeye M5.8'de, "sözleşme önce" kuralıyla girer |
| `select`'in listesi ikinci bir işletim sistemi penceresi değil, `popover`'ın üst katmanında sayfa içi | **Alındı**, açık soru kapandı. Planda `select` (M5.9) `popover`'dan (M5.10) önceydi: iki adımın sırası değişti, üst katman davranışlı elemanlarla (M5.9) geliyor, kontroller (M5.10) onu kullanıyor |

Tabana eklenenler (aynı oturumda B1 ile, M5.0'ın koşulları):

| | Senaryo | medyan | p95 | p99 | en yavaş | stil | yerleşim | display list | raster | stillenen | yerleşen | şekillenen | öğe |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| B1 | 10 bin eleman, bir metin | 336,00 | 388,10 | 396,44 | 396,44 | 9,21 | 253,00 | 30,58 | 33,52 | 10003 | 10003 | 8000 | 26002 |
| B12 | 10 bin kelimede bir paragrafa bir karakter | 127,33 | 135,60 | 160,53 | 160,53 | 0,96 | 49,64 | 17,79 | 57,37 | 503 | 503 | 500 | 2504 |
| B13 | 10 bin elemanda satır içi renk | 348,78 | 463,94 | 560,91 | 560,91 | 9,10 | 262,56 | 31,80 | 34,10 | 10003 | 10003 | 8000 | 26002 |

### M5.1

| Konu | Not |
|---|---|
| **Tasarımdan sapma: değişiklikler hemen uygulanır** | p2-incremental §3.2 günlüğün kare sınırında tek seferde uygulanmasını söylüyordu. Uygulanmadı: değişiklik DOM'a o anda giriyor, host yazdığını okuyor (M4'ün API'si buna dayanıyor; TodoMVC `set_text`'ten sonra metni okuyor). Ertelenseydi her okumanın günlüğü katman olarak DOM'un üstüne bindirmesi gerekirdi. DOM'a yazmak ucuz; pahalı olan invalidation, o da kare sınırında. Günlük bu yüzden "neyin değiştiği"ni tutuyor: dokunulan her düğümün **ilk dokunuştan önceki durumu** (metni, öznitelikleri, çocukları), bir yan tabloda (`NodeId::index()`, nesille). Kare sınırında `take` o durumu düğümün şimdiki hâliyle karşılaştırıyor: tasarımın birleştirme kuralları aynen çıkıyor (son değer kazanır, eklenip çıkarılan sınıf iptal, oluşturulup silinen düğüm iz bırakmaz, eski hâline dönen değer değişiklik değil). "İlk dokunuştan önceki durum" M5.3'te Stylo'nun eleman snapshot'ının istediği veri |
| Net değişiklikler | `Changes { everything, text, attrs (adlarıyla), children }`: yalnızca bu karede de geçen karede de belgede olan düğümler; bu karede oluşturulanlar (tamamen yeni, ebeveynin `children` değişikliği onları kapsıyor) ve artık belgede olmayanlar düşüyor. Sayfa baştan yüklenince `everything`. `set_text` bir elemanın çocuklarını silip yeni bir metin düğümü yaptığı için sayfa o düğümü "oluşturuldu" diye kaydediyor; yoksa ona sonraki bir dokunuş değişiklik sayılırdı (journal testi yakaladı) |
| Kayıt yolları | `set_text` (eleman ya da metin), `set_attr`, `remove_attr`, `insert` (ayrıldığı ve katıldığı ebeveyn), `remove` (ebeveyni), `create_element`, `create_text`; `load` yeni bir günlük (`everything`). Toplu `apply` ve `erk` aynı yollardan geçiyor |
| Muhafız | Doğrulama kipinde motor her kareden sonra belgenin anlık görüntüsünü tutuyor; sonraki karede günlüğün bulduğu net değişiklikleri belgenin gerçek farkıyla karşılaştırıyor, farkı `verify` raporluyor ("the journal found … but the document changed …"). Fuzz yorumlayıcısı her karede çağırdığı için iki `fuzz mutations` job'ı ve sabit test de bunu denetliyor |
| Mutasyonlar | `set_attr`, `insert`'in ayrıldığı ebeveyn, `remove`'un ebeveyni, `set_text`'in kaydı silinince fuzz yakaladı. `remove_attr`'in kaydı silinince fuzz **yakalamadı** (rastgele bir betiğin geçen karede var olan bir özniteliği o karede başka hiçbir şeye dokunmadan silmesi nadir): her değişiklik yolunu ayrı bir karede deneyen `every_kind_of_change_reaches_the_journal_one_frame_at_a_time` yazıldı, yakaladı. Sonraki dokunuşun ilk durumu ezmesi ve oluşturulan düğümlerin karşılaştırılması journal testleriyle yakalandı |
| **Fuzz bulgusu** | PR'ın CI'ında `fuzz mutations (none)` 5 dakikanın sonunda 26 baytlık bir betikle günlüğü kâhinden ayırdı: bir karede oluşturulup belgenin dışında tutulan bir düğüm sonraki karede eklenip değiştirilince günlük onu "öznitelikleri değişmiş eski bir düğüm" sayıyordu; belge için o tamamen yeni. Düzeltme: belgenin dışındaki bir düğüm eklenince alt ağacının tamamı bu kare için yeni (`Journal::arrived`). Betik `FOUND`'a, durum `a_node_that_joins_the_document_is_new_however_long_it_waited_outside` testine girdi; düzeltme olmadan ikisi de düşüyor. Muhafızın değeri burada: sabit test ve yerel 200 betik bunu bulmamıştı |
| Transaction | `Engine::begin`/`commit`, `erk`'te `begin_transaction`, `commit_transaction` ve `transaction(|cx| …)`; C-ABI'de `erk_transaction_begin`/`erk_transaction_commit` (sözleşme v0.6). En dıştaki kapanana kadar `tick` kare hazırlamıyor; değişiklikler belgeye yine hemen giriyor. **Geri alma yok:** `erk_apply` ilk hatada duruyor ve öncekileri bırakıyor, M4.1'deki gibi; silmeyi geri almak, silinen düğümlerin arenadan kare sonuna kadar serbest bırakılmamasını isterdi. Gerektiğinde ayrı bir karar. C-ABI'de neden ayrı bir çift (tasarım `erk_apply`'ın kendisini işlem sayıyordu): bir grubu birden çok çağrıyla yapan ve aralarında bekleyen bir bağlama (Node'un `await`'i, Python'un `asyncio`'su) için, araya giren kareyi tutacak başka yol yok |
| Ölçüm | Yeni sütunlar `recorded` (karede kaydedilen) ve `changes` (birleştirme sonrası). Aynı metin bir karede 100 kez (yeni B2b): 200 kayıt, **1 değişiklik**. 100 farklı metin (B2, B10): 200 kayıt, 100 değişiklik (her `set_text` elemanı ve yaptığı metin düğümünü kaydediyor). Kare süreleri değişmedi (B1 medyan 337 ms): kare hâlâ tam yeniden hesap, günlüğün maliyeti ölçülemeyecek kadar küçük. Kazanç M5.2'den itibaren: invalidation 200 değil 1 kayıttan başlayacak |
| Skorlar | Render'a dokunulmadı: Chrome referans skorları ve WPT sonuçları değişmedi |

Ölçüm (M5.1, aynı oturum):

| | Senaryo | medyan | p95 | kaydedilen | değişiklik |
|---|---|---|---|---|---|
| B1 | 10 bin eleman, bir metin | 337,12 | 424,99 | 2 | 1 |
| B2 | bir karede 100 metin | 353,34 | 450,75 | 200 | 100 |
| B2b | aynı metin bir karede 100 kez | 340,43 | 420,96 | 200 | 1 |
| B10 | bir karede 100 toplu işlem | 335,04 | 463,54 | 200 | 100 |

### M5.2

| Konu | Not |
|---|---|
| Crate | `crates/erk-invalidation`: projeden yalnızca `erk-dom`'a bağımlı, çekirdeğin parçası. Dış bağımlılığı da yok: bitler `bitflags` yerine küçük bir `u16` sarmalayıcısı (`Invalidation`), birleşim ve fark işleçleriyle |
| Bitler | Tasarımın on biti (§3.3): `STYLE_SELF`, `STYLE_SUBTREE`, `TEXT_SHAPE`, `LAYOUT_SELF`, `LAYOUT_ANCESTOR`, `PAINT_SELF`, `PAINT_SUBTREE`, `A11Y_SELF`, `A11Y_SUBTREE`, `HIT_TEST`. Karar 10'un düzeyleri bunlarla: yalnızca boyama `PAINT_*`, yerleşim `LAYOUT_*` ama `TEXT_SHAPE` değil, şekillendirme yalnızca `TEXT_SHAPE` |
| Yayılma | `Rule { absorb, promote }`, `propagate(I, R) = ∅` (I boşsa) ya da `(I ∖ absorb) ∪ promote`; clamp yok. `propagate_up` ataları yürüyor, her kenarda ebeveynin kuralıyla; hiçbir şey geçmeyince ya da ata hepsini zaten taşıyınca duruyor (O(d)) |
| Cebir testleri | Sabit tohumlu üreteçle her biri 10 bin durum: boş girdi, tekrar uygulama, monotonluk, birleşim üzerine dağılma. Yakınsama bir zincirde: 50 düzeyde, yapraktan 10 düzey yukarıdaki sınırda yürüyüş 9 ata işaretleyip duruyor, ikinci kez hiç işaretlemiyor |
| Nedenler | `Cause` (metin, öznitelik, sınıf, satır içi stil, durum, çocuğun layout'u, ebeveynin layout'u, kaynak, görüntü alanı) ve `(sıra, düğüm, bitler, neden)` kayıtları halka tamponda; `chain(node)` zinciri çocuktan tohuma geri okuyor. `inspect` özelliğinin (ve testlerin) arkasında; kapalıyken `Causes` hiçbir şey tutmuyor. Sıcak yoldaki maliyeti M5.3'te, tüketildiğinde ölçülecek |
| Yan tablo | `SideTable<T>`: `NodeId::index()` ile düz vektör, her girdi düğümünün neslini tutuyor; silinip yeniden kullanılan bir yuva eski düğümün verisini yeni düğüme vermiyor; `clear` yalnızca kullanılan yuvalara dokunuyor |
| Günlük | M5.1'in `journal.rs`'i tasarımın dediği yere, bu crate'e taşındı (`erk_invalidation::journal`); renderer onu kullanıyor. Davranış değişmedi |
| Tüketim | M5.2'de hiçbir aşama bitleri tüketmiyor: kare hâlâ tam yeniden hesap. Bitleri ilk tüketen M5.3 (stil hasarı → bitler) |
| Muhafız | `check-invalidation-deps.sh` (CI `guards`): normal ve derleme bağımlılıkları, her hedef ve özellik, derinlik 1. Kasıtlı ihlaller, her biri kilit dosyası güncellenip (çözümleme hatasıyla değil bağımlılığı görerek düşsün diye): `erk-style` normal, yalnızca derleme, bir özelliğin arkasında, yalnızca bir platformda ve yeniden adlandırılmış bağımlılık olarak: beşi de yakalandı. `check-core-io.sh` crate'i de tarıyor; `std::fs` sokan ihlal yakalandı |
| Mutasyonlar | Koşulsuz terfi (planın beklediği; boş girdi testi yakaladı), soğurmanın yok sayılması, yürüyüşün erken durmaması, nesil denetiminin kalkması, zincirin ilk kayıtta durması, en yeni kaydın önce ezilmesi: yakalandı. "Hiçbir şey geçmeyince dur" dalı mutasyondan sağ çıktı: ölü kod, çünkü boş küme her kümenin altkümesi ve "ata hepsini taşıyor" denetimi onu zaten durduruyor; silindi, yorum ikisini birden söylüyor |
| Fuzz kilidi | M4.4'te unutulan ders: yeni crate fuzz workspace'inin kilidine de girdi (`fuzz/Cargo.lock`), aynı PR'da |
| Fuzz bulgusu | `fuzz render_html (none)` M5.2'yle ilgisiz, eski bir panik buldu: Parley'nin satır kırıcısı satırın düzenden geniş olmadığını assert ediyor ve taşmış bir genişlikte hiçbir karşılaştırma bunu sağlamıyor. Genişliği kadar dolgusu olan 3e38px'lik bir kutuda metnin sarıldığı genişlik NaN, otomatik genişlikli dar bir kutuda f32'den geniş dolguyla eksi sonsuz. İlk düzeltme yalnızca NaN'ı "genişlik yok" saydı; CI'da fuzzer korpusa giren sayfayı 36 denemede değiştirip eksi sonsuzu buldu. Son hâli: ikisi de en dar sonlu genişlik (`max(f32::MIN)`, `max` NaN'ı yok sayıyor); ayrı bir NaN dalı mutasyondan sağ çıktığı için yok. Sayfa `tests/robustness/overflowed-wrap-width.html`; kıskaç kaldırılınca korpus testi Parley'nin assert'iyle düşüyor. Uç genişlik, dolgu, kenar boşluğu ve `display` birleşimlerinden üretilen 3584 sayfa yerelde paniklemedi |

### M5.3

İlk PR (#62): kalıcı stil. İkinci PR: CSSOM ve stil sayfası değişikliği.

| Konu | Not |
|---|---|
| Model | `erk_style::Restyler`: Stylo'nun eleman verisi (`ElementData`), seçici bayrakları ve ayrıştırılmış `style` özniteliği yuva başına (`side.rs`'in `Slot`'u) kareden kareye kalıyor; her kare yalnızca o karenin tutamaklarını (`StyledNode`) kuruyor. Yuva bir düğüme id'si ve nesliyle ait: arena yuvayı başka düğüme verince sıfırdan başlıyor, belgeden çıkan düğümün yuvası boşalıyor. Stil sayfaları (`<style>` metinleri), görüntü alanı ya da belgenin tamamı değişince her şey baştan |
| Stylo'ya ne söyleniyor | Snapshot: öznitelikleri değişen her stillenmiş elemana son karedeki öznitelikleri (günlük artık onları da taşıyor: `AttrChange::before`), durumu değişene (`:hover`, `:focus`) eski durumu. Hangi elemanın, kardeşin, torunun yeniden stilleneceğini Stylo çıkarıyor. İpucu: `style` özniteliği değişince `RESTYLE_STYLE_ATTRIBUTE`; başka ebeveyne taşınan düğüme alt ağaç; çocukları ya da metni değişen ebeveynde, eşleşmenin bıraktığı seçici bayrakları konuma bağlı bir seçici söylüyorsa (`:nth-child`, `:first-child`, kardeş birleştiricileri) ebeveynin alt ağacı, `:empty` soruluyorsa ebeveynin ebeveyninin alt ağacı. Yeni düğümler zaten stilsiz: geçiş onlara ulaşsın diye ataları işaretleniyor |
| `:has()` | **Planın varsayımı yanlış çıktı:** Stylo 0.20 Servo kipinde `:has()`'ı ayrıştırmıyor (`parse_has` sabit `false`), onu kullanan kural düşüyor. Tasarımın §3.4'teki `:has()` invalidation'ı ve B4'ün `.card:has(...)` sayfası hiç eşleşmemiş bir kuralı ölçtü. Çapaları bulma yolu tasarlandı (bir değişiklikten yukarı her ata ve ondan önceki kardeşler; `ANCHORS_RELATIVE_SELECTOR` bayrağı) ama yazılmadı: test edilemeyen kod olurdu. `has_is_not_parsed_yet` testi Stylo onu ayrıştırdığı gün düşüyor; o gün çapa yolu gelir. css-support'ta "Later" |
| Çocuklar da stilleniyor | Stylo, stili değişen bir elemanın çocuklarını, değişiklik nasıl olursa olsun yeniden basamaklıyor (Stylo'daki `reset_only` FIXME'si); torunlara, çocuğun stili eşit çıkınca inmiyor. Sayılar bu yüzden "eleman ve çocukları": tek bir `<p><span>`'de 2 |
| Bitler (karar 10) | Stilin farkı Stylo'nun `ServoRestyleDamage`'inden: yalnızca `REPAINT` → `PAINT_SELF`, `HIT_TEST`, `A11Y_SELF`; yığın bağlamı → ek olarak `PAINT_SUBTREE`; daha fazlası → `LAYOUT_SELF`, ve `Font` ya da kalıtılan metin yapısı değiştiyse `TEXT_SHAPE`; gelen ya da giden stil → stil bitleri dışında hepsi. `Styles::damage()`. Bugün bitleri hiçbir aşama tüketmiyor; yerleşim hâlâ tam (M5.4) |
| Doğrulama | Her test karesi tam stille özellik özellik karşılaştırılıyor (`same_style`: Servo'daki her stil yapısı, özel özellikler, yazım kipi, yakınlaştırma). Rastgele değişiklik testi: 40 tohum, her biri 60 değişiklik (eleman ekleme, taşıma, silme, sınıf, `id`, öznitelik, metin, `:hover`), birleştirici ve konum seçicileriyle dolu bir sayfa. Kâhin (fuzz yorumlayıcısı) display list'i tam hesapla karşılaştırıyor |
| Kâhinin bulduğu | Kök elemanın yanına (belge düğümünün ikinci eleman çocuğu) taşınan bir eleman eski stilini koruyordu; tam stil oraya hiç ulaşmaz. `tests/mutations.rs`'in sabit tohumu yakaladı. Artık kök elemanın dışındaki elemanların yuvası her kare boşalıyor, içeri dönen yeniden stilleniyor (`an_element_outside_the_root_element_has_no_style`) |
| İş parçacığı | Stylo'nun `Stylist`'i `Send` değil: `Device` bir `Box<dyn FontMetricsProvider>` tutuyor, trait `Sync` ama `Send` değil. Sayfa ise her kare kare iş parçacığına gidip geliyor. `Restyler` bu yüzden sayfayla gitmiyor: onu kuran iş parçacığının yerel tablosunda (`RESTYLERS`) kalıyor, sayfa onu bir `Arc<()>` anahtarıyla buluyor. Kayıt sayfanın kare sayısını tutuyor: bir kareyi kaçıran (başka bir iş parçacığında hazırlanmış) restyler o karenin değişikliklerini bilmez, baştan stiller. Sayfası düşen kayıt o iş parçacığının sonraki karesinde siliniyor. Reddedilen: her kare yeni bir `Stylist` kurup eski eleman verisini tutmak; eleman verisi eski kural ağacının düğümlerine işaret eder ve Stylo iki ağacın karışmasını taahhüt etmiyor |
| §9: `unsafe` yüzeyi | Değişmedi: beş imzalı yüzey aynı, `has_snapshot` güvenli bir yöntem |
| Bellek | Belgenin ömrü boyunca yaşayan bir `Stylist`'in kural ağacı, hiçbir stilin kullanmadığı düğümleri toplayana kadar tutuyor; eskiden her kare yeni bir ağaç kurulup atıldığı için görünmüyordu. C-ABI'nin 10 bin satırlık bellek testi yakaladı (yığın büyüdü); artık her kare `rule_tree().gc()`: büyüme 0 bayt. Servo `maybe_gc` kullanıyor (300 boş düğümde bir); test eşiği (16 KiB) altında kalmak için her kare toplanıyor, maliyeti boş listenin uzunluğu kadar |
| Mutasyonlar | Snapshot'ların hiç verilmemesi, eski yerine yeni özniteliklerin verilmesi, taşınan düğümün, konum seçicilerinin, `:empty`'nin unutulması, yeniden kullanılan yuvanın eski verisi, ataların işaretlenmemesi, özniteliklerin yeniden okunmaması, `style` ipucu, durum snapshot'ı, şekillendirme ve yerleşim bitleri, belgeden çıkan düğümün yuvası, yuvanın eski stili, kök dışı eleman ve içeri dönüşü: hepsi yakalandı. İki mutasyon ilk koşuda sağ çıktı: biri ölü bir satırdı (kare stilleri toplarken zaten siliyordu), silindi; diğeri için belge dışındayken değişip aynı yere dönen düğüm testi eklendi |
| B4 | `.card:has(...)` yerine kartın kendisinde sınıf, içindeki metin ona bağlı (`.checked span`) |
| Ölçüm | Aşağıda; M5.0'ın tabanıyla aynı makinede. Stillenen eleman sayısı 10 binden değişenlere indi (B1, B2, B5, B10, B12'de 0: metin stili değiştirmiyor; B3, B6, B7, B13'te 1; B4'te kart ve metni, 2). Stil süresi yarıya indi (B1'de 8,60'tan 4,36 ms'ye): kalan, belgenin her kare baştan sona yürünmesi (stil sayfası metinleri, durumlar, yuvalar, tutamaklar, sonuçların toplanması), O(n) ama eşleştirme ve basamaklama yok. Karenin toplamı değişmedi, çünkü dörtte üçü yerleşim: kazanç M5.4'le görünür. B9 (artımlı / tam) de ilk artımlı yerleşimle anlam kazanıyor |

M5.3 (süreler ms, sayaçlar son kare):

| | Senaryo | medyan | p95 | stil | yerleşim | display list | raster | stillenen | yerleşen | şekillenen |
|---|---|---|---|---|---|---|---|---|---|---|
| B1 | 10 bin eleman, bir metin | 344,83 | 511,64 | 4,36 | 258,92 | 32,34 | 35,64 | 0 | 10003 | 8000 |
| B2 | bir karede 100 metin | 319,48 | 372,90 | 4,03 | 240,37 | 31,06 | 34,20 | 0 | 10003 | 8000 |
| B3 | 1000 düzey, yaprağa sınıf | 7,67 | 12,89 | 0,69 | 4,11 | 0,78 | 1,99 | 1 | 1004 | 1 |
| B4 | 1000 karttan birine sınıf | 41,47 | 54,52 | 1,43 | 21,16 | 5,82 | 11,93 | 2 | 1003 | 1000 |
| B5 | `contain: size layout` içinde, 10 bin | 316,12 | 332,81 | 4,12 | 238,13 | 30,46 | 33,17 | 0 | 10004 | 8001 |
| B6 | 5000 elemanda imleç | 157,51 | 179,48 | 2,17 | 118,40 | 14,42 | 17,04 | 1 | 5005 | 4001 |
| B7 | 5000 elemanda sürükleme | 164,36 | 208,05 | 2,19 | 123,76 | 16,91 | 17,16 | 1 | 5004 | 4000 |
| B10 | bir karede 100 toplu işlem | 309,68 | 357,79 | 3,78 | 233,84 | 30,83 | 32,51 | 0 | 10003 | 8000 |
| B12 | 10 bin kelimelik paragrafa bir harf | 125,25 | 138,27 | 0,30 | 49,80 | 17,31 | 58,15 | 0 | 503 | 500 |
| B13 | satır içi stilde renk, 10 bin | 326,25 | 461,80 | 4,37 | 245,79 | 31,49 | 34,00 | 1 | 10003 | 8000 |

İkinci PR: canlı düzenlemenin temeli.

| Konu | Not |
|---|---|
| Tek özellik (CSSOM) | `erk_style::{set_style_property, remove_style_property, style_property}`: `style` özniteliğinin metni Stylo'nun bildirim bloğuna ayrıştırılıyor, özellik orada değişiyor, Stylo'nun serileştirmesiyle geri yazılıyor (M4.0'ın gerekçesi: `;`'den bölmek `url("a;b")`'de yanlış). Var olan bildirim yerinde değişiyor (CSSOM'un "set a CSS declaration"'ı; Stylo'nun `extend`'i sona taşıyordu, test yakaladı; Gecko'nun yolu `prepare_for_update`/`update`). Kısaltma uzunlarını kuruyor, boş değer siliyor, `--ad` özel özellik. Bilinmeyen ad ya da almadığı değer hata, hiçbir şey değişmiyor. Sonuç sıradan bir `style` özniteliği değişikliği: günlük ve kalıcı stil (`RESTYLE_STYLE_ATTRIBUTE`) onu zaten biliyor. `!important` önceliği yok: değerin parçası değil (CSSOM'da ayrı argüman), gerektiğinde eklenir |
| Katmanlar | `Engine`, `erk::Context` (ve `Mutation::SetStyleProperty`/`RemoveStyleProperty`), C-ABI v0.7: `erk_node_set_style_property`, `erk_node_remove_style_property`, `erk_node_style_property`, toplulukta türler 11 ve 12. `erk.h` yeniden üretildi, C örneği üç işletim sisteminde onları da çağırıyor |
| Bir kuralın değişmesi | Bir `<style>`'ın metni değişince yalnızca o sayfa stylist'te değiştiriliyor (yeni sayfa eskisinin yerine, sonrakinden önce ekleniyor; eskisi çıkıyor) ve Stylo'nun stil sayfası invalidation'ı, kaybedilen ve kazanılan kuralların eşleşebileceği elemanları yeniden stilliyor. Sayfa bütün olarak değiştiği için onun bütün kurallarının eşleşebildikleri yeniden stilleniyor, yalnızca değişen kuralınki değil (`.none` eklemek, sayfanın `.a`'larını da yeniden stilledi; stilleri eşit çıktığı için çocuklarına inmedi). Kural düzeyinde değişiklik (`CSSRule`'lar) bir sayfa nesnesi API'si ister: M7'nin araçlarıyla. Sayfa eklenip çıkarılınca her şey baştan |
| Stylo'da bir panik | Stylo'nun stil sayfası invalidation'ı her snapshot'ın özniteliklerini okuyor ve öznitelik taşımayan (yalnızca durum, `:hover`) bir snapshot'ta `unwrap`'te düşüyor. Rastgele değişiklik testi, sayfa değişikliğini `:hover`'la aynı karede bulunca yakaladı. Artık durum snapshot'ı da elemanın (değişmemiş) özniteliklerini taşıyor |
| Doğrulama | Rastgele değişiklik testine sayfa değişikliği eklendi (dört sayfa metni). Fuzz yorumlayıcısı satır içi özellikleri kuruyor, siliyor, okuyor (bilinen ve bilinmeyen adlar, kısaltma, özel özellik, uymayan değerler); kâhin her kareyi karşılaştırıyor. Yorumlayıcının işlem numaralandırması değişmesin diye yeni çağrılar sınıf işleminin (8) ve topluluğun son türünün içine girdi; yine de bu işlemlere düşen eski baytlar başka çağrılara çözülüyor, `FOUND`'daki iki betik genel girdi olarak koşmaya devam ediyor |
| Mutasyonlar | Bildirimin sona taşınması, boş değerin silmemesi, silmenin hiçbir şey silmemesi, bilinmeyen adın kabulü, sayfanın özniteliği yazmaması, topluluğun özellikleri yok sayması, C'de silme türünün yanlış eşlenmesi, durum snapshot'ının özniteliksiz kalması, eski sayfanın stylist'te kalması, yeni sayfanın sona eklenmesi, sayfa değişikliğinin her şeyi baştan stillemesi: hepsi yakalandı. Sona ekleme ilk koşuda sağ çıktı (rastgele testte değişen sayfa hep sondaydı); önceki sayfanın değiştiği test eklendi |
| İnceleme raporları | `m4_m5_continuation_review.md` ve `m5_1_to_3_review.md` onay; iş istemeyen iki olgu düzeltmesi: M5.1 raporu değişikliklerin günlükte biriktirilip sonra uygulandığını söylüyor, oysa belgeye hemen giriyorlar ve günlük yalnızca ilk dokunuştan önceki durumu tutuyor (M5.1 notları); M4.2 raporu 10 bin döngülük yığın testini fuzz testi sayıyor, ayrı bir bellek testi (`erk-ffi/tests/memory.rs`). Raporlar bu PR'la depoya girdi |

### M5.4

İlk PR: yalnızca boyayan kare son karenin yerleşimini kullanıyor.

| Konu | Not |
|---|---|
| Renkler display list'te | Metnin rengi Parley'nin fırçasında kalıyor: renk glif koşularını bölüyor ve Parley her koşunun başında yazı tipini yeniden seçiyor, yani renk yerleşimin bir girdisi (aşağıda, WPT). Değişen şu: display list bir koşuyu karenin stillerinden, metninin elemanının rengiyle boyuyor. Paragraf her metin düğümünün yerleşimdeki rengini de tutuyor (`ShapedText::colours`); koşunun fırça rengini taşıyan düğüm koşunun metnindeki ilk düğüm olmayabilir (bir birleştirici komşusunun harfiyle şekillenir), bu yüzden fırça rengine sahip en yakın düğüm alınıyor. Satır içi elemanın arka plan ve kenarlık renkleri ise süslemede değil: süsleme elemanını tutuyor, renkler karenin |
| Renk ne zaman yalnızca boyama | Renkler metni yerleşimdekiyle aynı biçimde bölüyorsa (`Layouts::colours_split_alike`): yan yana iki metin düğümünün renkleri yerleşimde eşitse şimdi de eşit, değilse şimdi de değil. Böyleyse taze bir yerleşim koşuları aynı yerlerden böler; bir span'in rengi komşularından ayrılınca ya da onlara eşitlenince paragraf yeniden yerleşiyor. Bütün paragraflar her kare taranıyor, O(metin düğümü) |
| WPT bulgusu | İlk tasarım rengi yerleşimden tümüyle çıkarmıştı: fırça renk yerine elemanı tutuyordu. CI'daki WPT altı gerilemeyle düştü (kana `text-transform`, kıvrık yazıda `text-justify`, sekme ile çift yön): fırça elemanları ayırınca aynı stildeki span ve düz metin ayrı koşular oluyor, Parley koşu başında yazı tipini yeniden seçiyor ve yedek yazı tipi değişiyor. Fırçada ne renk ne eleman olunca bu kez Arapça ve Moğolca birleştirici sayfaları geriledi: kümeler birleşince glifler komşu elemanın kümesine düşüp yanlış renkle boyandı. Son tasarım yerleşimi `main`'inkiyle bayt bayt aynı bırakıyor; WPT tabanla tam eşit (3498) |
| Süslemenin varlığı | Bir satır içi elemanın süslemesi olup olmadığı (görünür ve saydam olmayan bir arka plan ya da kenarlık) paragrafın parçası: hangi kutuların süsleneceğini yerleşim çiziyor. Bu yüzden süslemesi gelen ya da giden bir değişiklik yalnızca boyama sayılmıyor; rengi değişen bir süsleme sayılıyor. Reddedilen: her satır içi eleman için süsleme kaydetmek; satır × eleman maliyeti boyamayan elemanlar için de ödenirdi |
| Ne zaman yeniden kullanılıyor | `only_repaints`: belgenin tamamı yeni değil, hiçbir düğüm ya da metin gelmedi, gitmedi, taşınmadı; yerleşimin stilden başka okuduğu öznitelikler (`src`, `lang`) değişmedi; stili değişen her elemanın bitlerinde `LAYOUT_*` ya da `TEXT_SHAPE` yok ve satır içi süslemesinin varlığı aynı; kaynakların revizyonu aynı (yazı tipi, görüntü yanıtı, yeni belge revizyonu artırıyor). Görüntü alanı ayrıca denetlenmiyor: başka bir görüntü alanı her şeyi baştan stilliyor, gelen her stil yerleşim hasarı. O denetim mutasyondan sağ çıktı, ölü koddu, silindi |
| Kâhin | Kâhin her kareyi tam yerleşimle hesaplıyor; fuzz yorumlayıcısı satır içi özellikleri (renk, kenar boşluğu, `display`, genişlik), sınıfları, öznitelikleri ve `:hover`'ı değiştirdiği için yeniden kullanılan her kare onunla karşılaştırılıyor |
| Aşama süresi | İlk ölçümde B1'in stil aşaması 4'ten 11 ms'ye çıktı: tutulamayan eski yerleşim stil işaretinden önce bırakılıyordu (on bin kutuyu serbest bırakmak ~7 ms). Artık kare kurulduktan sonra bırakılıyor; toplam aynı, aşamalar doğru |
| Mutasyonlar | Her karenin yalnızca boyaması, süslemelerin karşılaştırılmaması, yerleşim özniteliklerinin, metin ve çocuk değişikliklerinin, yerleşim bitlerinin, kaynak revizyonunun, renk bölünmesinin yok sayılması, yanıtın revizyonu artırmaması, yeniden kullanılan karenin her şeyi sayması, `display`'in yok sayılması, glif renginin sabit olması: birim testleriyle yakalandı. Koşunun fırça rengine bakmadan en yakın düğümü almak birim testlerinden sağ çıktı, WPT `shaping-023` yakalıyor (Moğolca web yazı tipi yalnızca WPT job'ında var). Görüntü alanı denetimi sağ çıktı, ölüydü, silindi |
| Ölçüm | B13 (satır içi stilde renk, 10 bin eleman): medyan 326'dan 65 ms'ye, `laid_out` ve `shaped` 0; kalan display list (27 ms) ve raster (32 ms), M5.6'nın işi. B4 (sınıf metni kalın yapıyor), B6, B7 yerleşimi değiştiriyor, yerleşiyor |

İkinci PR: şekillendirme önbelleği (M5.5'in hedefi de bu PR'da).

| Konu | Not |
|---|---|
| Önbellek | `ShapeCache`: paragraf kutusunun yeri (elemanı, ya da anonim kutunun bloğu, ve ilk metin düğümü) → paragrafın kendisi, satır içi kutularının genişlikleri ve Parley'nin satırlara bölünmeden önceki düzeni. Paragraf ve kutu genişlikleri eşitse düzen kopyalanıp yalnızca satırlara bölünüyor; değilse şekillendirilip yerine konuyor. Kare kullanmadığı girdileri bırakıyor. Kaynak revizyonu değişince (yazı tipi, görüntü yanıtı) önbellek boşalıyor: yazı tipleri değişince şekillendirme değişebilir. Kâhin her kare boş bir önbellekle çalışıyor |
| `shaped` sayacı | Artık gerçekten şekillendirilen paragraflar (önbellek ıskaları); eskiden metni olan paragraflar sayılıyordu. İlk karede ikisi aynı. Bir genişlik değişikliği 0, bir paragrafın metni 1 |
| Neden yeniden bölmek doğru | Parley şekillendirmeyi düzen kurulurken yapıyor; satır kırma (`break_lines`) önceki satırları temizleyip baştan kırıyor. Önbellekteki düzen hiç kırılmamış hâliyle saklanıyor, her kullanımda kopyası kırılıyor. WPT tabanla tam eşit (3498), Chrome referans skorları ve altın görüntüler değişmedi |
| Mutasyonlar | Anahtardaki her paragrafın kabulü, kutu genişliklerinin yok sayılması, isabetin kullanılmış sayılmaması, sayacın sıfırlanmaması, gelenlerin önbelleği boşaltmaması: motor testleriyle yakalandı. Kullanılmayan girdilerin bırakılmaması C-ABI'nin bellek testiyle yakalandı (10 bin döngüde yığın 15,9 MB büyüdü) |
| Ölçüm | Aşağıda; M5.3'le aynı makinede. B1 345'ten 199 ms'ye, yerleşim 259'dan 112 ms'ye, şekillenen 8000'den 1'e. B12 (10 bin kelimelik paragrafa bir harf) yerleşimi 50'den 14 ms'ye. B3'te yaprağa sınıf yalnızca boyuyor: yerleşim 0. Kalan yerleşim süresi Taffy'nin her kare bütün ağacı yeniden kurup yerleştirmesi: M5.4'ün üçüncü maddesi |

M5.4 ikinci PR (süreler ms, sayaçlar son kare):

| | Senaryo | medyan | p95 | stil | yerleşim | display list | raster | stillenen | yerleşen | şekillenen |
|---|---|---|---|---|---|---|---|---|---|---|
| B1 | 10 bin eleman, bir metin | 199,07 | 221,68 | 4,51 | 112,04 | 31,85 | 37,74 | 0 | 10003 | 1 |
| B2 | bir karede 100 metin | 196,57 | 216,57 | 3,98 | 113,50 | 31,17 | 37,25 | 0 | 10003 | 100 |
| B3 | 1000 düzey, yaprağa sınıf | 5,98 | 7,72 | 0,98 | 0,00 | 1,50 | 3,36 | 1 | 0 | 0 |
| B4 | 1000 karttan birine sınıf | 37,12 | 63,38 | 0,99 | 15,85 | 5,08 | 13,17 | 2 | 1003 | 1 |
| B5 | `contain: size layout` içinde, 10 bin | 201,86 | 219,97 | 4,00 | 110,82 | 31,85 | 36,93 | 0 | 10004 | 1 |
| B6 | 5000 elemanda imleç | 99,86 | 117,91 | 2,23 | 58,82 | 14,90 | 19,22 | 1 | 5005 | 0 |
| B7 | 5000 elemanda sürükleme | 120,92 | 176,86 | 2,52 | 70,05 | 18,39 | 21,43 | 1 | 5004 | 0 |
| B10 | bir karede 100 toplu işlem | 179,14 | 196,20 | 3,97 | 103,73 | 30,30 | 34,17 | 0 | 10003 | 100 |
| B12 | 10 bin kelimelik paragrafa bir harf | 93,87 | 216,81 | 0,31 | 14,03 | 18,65 | 60,91 | 0 | 503 | 1 |
| B13 | satır içi stilde renk, 10 bin | 72,96 | 84,65 | 5,76 | 0,00 | 29,86 | 34,98 | 1 | 0 | 0 |

Üçüncü PR: kalıcı yerleşim ağacı.

| Konu | Not |
|---|---|
| Model | Ağaç her kare yine baştan kuruluyor (`build`), ama son yerleşimin ağacı (`LayoutState`) tutuluyor ve her kutu onunkiyle eşleşiyor: elemanın kutusu elemanıyla, anonim paragraf bloğu ve şekillendirme anahtarıyla, yer tutucu mutlak konumlu elemanıyla (`BoxKey`). Taffy'nin yerleştirdiği girdiler (stil, paragraf, görüntü, çocuklar) aynıysa kutu temiz; kirli kutunun bütün ataları kirli. Temiz kutu Taffy'nin önbelleğini, yuvarlanmamış konumunu ve paragrafın satırlarını eski ağaçtan alıyor; Taffy önbellekte bulduğu kutuyu yeniden yerleştirmiyor, yalnızca değişen yolu yerleştiriyor. Bu, Taffy'nin kendi kalıcı ağacının (`TaffyTree`, `mark_dirty`) modeli |
| `calc()` adresleri | Taffy'nin stili bir `calc()` değerini `ComputedValues`'taki adresiyle tutuyor. Eski stil serbest kalıp adresi yeniden kullanılırsa iki farklı değer eşit görünürdü. Her eleman kutusu stilini tutuyor (`style_source`): karşılaştırılan iki adres canlı iki nesnenin, eşitlerse aynı nesnenin |
| Float'lar | Taffy'nin önbelleği kutuyu girdileriyle anahtarlıyor, çevresindeki float'larla değil; `TaffyTree` de öyle. Bir float değişince kardeşi kirli olur, ortak ebeveyn kirlenir ve yeniden yerleştirir. Float yüksekliği ve yönü değişen sayfa kâhinle karşılaştırılıyor |
| İş parçacığı | Ağaç `Send` değil (`calc()` adresi bir `*const ()`), restyler'la aynı yerel kayıtta duruyor; kare kaçıran kayıt ağacı da bırakıyor. Kaynak revizyonu değişince ağaç bırakılıyor |
| `laid_out` sayacı | Artık Taffy'nin gerçekten yerleştirdiği kutular (önbellek ıskaları). Bir paragrafın metni, dolgusu, yeni ya da silinen bir paragraf: belge, html, body, kap ve paragraf (5; silmede 4) |
| Gereksiz denetimler | İlk sürüm ağaçta olmayı, blok düzeyini, `order`'ı, anonim ebeveyni ve statik konumu da karşılaştırıyordu; mutasyonları sağ çıktı: ağaca girip çıkmak ve `order` ebeveynin çocuk listesinde, blok düzeyi stilde, anonim ebeveyn anahtarda, statik konum Taffy'den sonra her kare hesaplanıyor. Silindiler |
| Mutasyonlar | Stilin, paragrafın, görüntünün, çocuk sayısının karşılaştırılmaması, ataların kirlenmemesi, satırların, yuvarlanmamış konumun, önbelleğin taşınmaması: yakalandı. Görüntü ve çocuk sayısı ilk koşuda sağ çıktı: görüntünün oranı stile yazılıyor (aynı oranda farklı boyutta iki satır içi görüntüyle test edildi), çocuk sayısı yalnızca son çocuk silinince fark ediyor (test eklendi) |
| Ölçüm | Makine gürültülüydü (aynı `main` B1'i iki koşuda 197 ve 293 ms); yerleşim aşaması aynı koşudaki display list aşamasına oranla yaklaşık %30 kısaldı. Geçici bir ölçümde B1'in yerleşimi: ağacı kurmak 40–50 ms, eşleştirme 20 ms, Taffy 1,5 ms, yuvarlama ve konumlar 4 ms, paragrafların sonuca kopyalanması 20 ms. Kalan iş Taffy değil, her kare O(n) kurulum: sıradaki madde |

Dördüncü PR: paragrafın sonucu kareler arasında paylaşılıyor.

| Konu | Not |
|---|---|
| Ölçüm önce | B1'in yerleşim aşaması, geçici bir ölçümle (kare başına): ağacı kurmak ~46 ms (paragraf oluşturma ~19, Taffy stiline çevirme ve dil ~2,5, gerisi düğüm vektörü ve gezinme), eşleştirme ~22 ms, paragrafları sonuca kopyalamak ~20 ms, Taffy ~1,5 ms |
| Paylaşılan sonuç | Paragrafın sonucu (`ShapedText`) bir `Arc`; kutu onu ve yapıldığı son yerleşimi tutuyor. Temiz bir kutunun son yerleşimi aynıysa sonuç yeniden yapılmıyor, paylaşılıyor. Son yerleşimin karşılaştırılması gerekli: Taffy'nin yeniden yerleştirmediği bir kutunun yuvarlanmış genişliği, ata kesirli bir piksel kayınca bir piksel değişebiliyor, yüzdeli göreli kayma da onunla (test). Kutunun yeniden yerleşip yerleşmediğini ayrıca sormak gereksizdi (mutasyonu sağ çıktı): paragrafı ve son yerleşimi aynı kutu satırlarını aynı bölüyor |
| Eşleştirme | Eleman kutuları karma tablo yerine yuvalarıyla eşleşiyor; yalnızca anonim paragraflar ve yer tutucular anahtarla. Yuvadaki elemanın aynı eleman olduğunu denetlemek gereksizdi (mutasyonu sağ çıktı): başka bir elemana verilmiş yuva girdileri aynıysa aynı yerleşir, paragrafı varsa metin düğümleri farklı olduğundan zaten eşit değil. Anahtar artık yalnızca türünü söylüyor |
| Ölçüm sonra | Eşleştirme ~14 ms, sonuç ~7,5 ms (B1, aynı geçici ölçüm). Kalan en büyük iş ağacın her kare kurulması (~35 ms): dokunulmayan alt ağaçların eski ağaçtan alınması sıradaki PR. Zorlukları ölçülerek çıktı: alt ağaçtaki mutlak konumlu elemanların dışarıdaki kaplayan bloğa eklenmesi, yer tutucu ve anonim kutu indekslerinin yeniden eşlenmesi, arena büyüyünce sentetik düğümlerin yeri |

Beşinci PR: ağaç yalnızca değişikliklerin ulaştığı yerde kuruluyor.

| Konu | Not |
|---|---|
| Model | Sayfa, son yerleşimden beri neye dokunulduğunu biriktiriyor (`Touched`): derin olanlar (stil hasarı, taşınan elemanlar, öznitelik değişiklikleri) bütün alt ağaçlarıyla, sığ olanlar (çocukları değişen düğümler, metni değişen düğümün ebeveyni) yalnızca kendileri yeniden kuruluyor; ikisinde de ataları. Gerisi ağaçta olduğu gibi kalıyor. Yalnızca boyayan kareler dokunulanı unutmuyor: sonraki yerleşim onları da kuruyor (test) |
| Taşınan elemanlar | Bir elemanın kutusu kendi yuvasında; ebeveyni değişen eleman ancak yeni yerinde kurulursa doğru bağlanır. Stil yürüyüşü ebeveyni değişen elemanları artık söylüyor (`Styles::moved`) |
| Yeniden oynatma | Kurulmayan bir blok, kurulduğu son karede ne yaptıysa onu yeniden yapıyor: hangi çocuk blokları hangi kaplayan blokla gezdi (`pushed`), hangi mutlak konumlu elemanı hangi kaplayan bloğa verdi (`found`). Kaplayan blok yeniden kuruluyorsa eleman ona yine veriliyor; kurulmuyorsa çocuk listesinde zaten duruyor. Kurulmayan bir kutunun alt ağacı da ağaçta kalıyor, bağları geçerli |
| Arena | Eleman kutuları yuvalarında, anonim paragraflar ve yer tutucular onların ardında. Yuva sayısı belgenin kapasitesinden biraz fazla ayrılıyor (`reserved`); belge bunu aşınca ağaç büyüyor ve arkadaki kutular, onlara işaret eden çocuk listeleri ve statik konumlar (yer tutucu, satır) kaydırılıyor (test). İlk sürümde her büyüme baştan kurmaydı: bir metin 105 kutu yerleştirdi |
| Eşleştirme | Yalnızca kurulan kutular eski hâlleriyle karşılaştırılıyor; kurulmayan kutu zaten aynı. Yeniden yapılan anonim kutular eski karşılıklarını anahtarla buluyor. Artık kimsenin çocuğu olmayan eski kutular alt ağaçlarıyla boşaltılıyor |
| Bulunan hata | Kök kutu görüntü alanının boyutunu kurulduktan sonra alıyordu; eşleştirme artık kurulumun içinde olduğu için kök her kare kirli sayıldı. B6'da (imleç) yerleşen kutu 0'dan 1'e çıktı, kâhin yakalamadı (yerleşim doğruydu, yalnızca gereksizdi). Ölçüm buldu; boyut artık kök kurulurken veriliyor, `visibility` değişiminin hiçbir kutu yerleştirmediğini test denetliyor |
| Gereksiz denetimler | Yuvadaki elemanın aynı eleman olduğu (yeni eleman her zaman stil hasarında), mutlak konumlu elemanın kaplayan bloğa iki kez verilmesine karşı denetim, büyümede ebeveyn bağlarının kaydırılması (her kare yeniden yazılıyor), kurulmayan atalarda önbelleğin temizlenmesi, kökün her kare kurulması (görüntü alanı değişince her şey yeniden stilleniyor): mutasyonları sağ çıktı, silindi |
| Mutasyonlar | Yolun ya da derin alt ağacın kurulmaması, kurulmayan kutunun mutlak konumlu elemanı vermemesi, sahipsiz kutuların kalması, büyümede yer tutucu ve satır konumlarının kaydırılmaması, kirliliğin yukarı taşınmaması, anonim kutuların sonuçlarının taşınmaması, taşınan ve özniteliği değişen elemanın derin sayılmaması, metnin ebeveyninin dokunulmuş sayılmaması, yalnızca boyayan karenin dokunulanı unutması: yakalandı. Kökün görüntü alanı boyutsuz kurulması motor testlerinden sağ çıktı, `without_a_positioned_ancestor_the_viewport_contains` yakalıyor |
| Doğrulama | Kâhin her kareyi baştan kurulan bir ağaçla karşılaştırıyor; fuzz yorumlayıcısı ekleme, silme, taşıma ve stil değişiklikleriyle onu sürüyor. WPT tabanla tam eşit (3498) |
| Ölçüm | Aynı oturumda `main`'e (0aeb1ad) karşı, medyan ms (yerleşim aşaması parantezde): B1 147 → 71 (61,7 → 8,0), B2 113 → 75 (49,2 → 10,7), B3 3,6 → 2,5 (0 → 0), B4 20,4 → 16,2 (6,8 → 1,8), B5 152 → 74 (63,9 → 8,4), B6 60 → 38 (26,8 → 3,8), B7 61 → 38 (27,1 → 3,7), B10 116 → 76 (49,7 → 11,0). B12 (tek paragraf) ve B13 (yalnızca boyama) değişmedi. Yerleşim artık karenin en küçük aşaması; kalan süre display list ve raster, M5.6'nın işi |

Son ölçüm (bu PR'ın son hâli; süreler ms, sayaçlar son kare):

| | Senaryo | medyan | p95 | stil | yerleşim | display list | raster | stillenen | yerleşen | şekillenen | öğe |
|---|---|---|---|---|---|---|---|---|---|---|---|
| B1 | 10 bin eleman, bir metin | 75,66 | 78,64 | 3,78 | 9,38 | 27,93 | 32,16 | 0 | 5 | 1 | 26002 |
| B2 | bir karede 100 metin | 81,03 | 92,76 | 4,04 | 12,29 | 28,83 | 33,80 | 0 | 203 | 100 | 26002 |
| B3 | 1000 düzey, yaprağa sınıf | 2,42 | 4,11 | 0,40 | 0,00 | 0,54 | 1,43 | 1 | 0 | 0 | 1004 |
| B4 | 1000 karttan birine sınıf | 15,78 | 20,76 | 1,07 | 1,70 | 3,75 | 8,69 | 2 | 4 | 1 | 4002 |
| B5 | `contain: size layout` içinde, 10 bin | 76,74 | 78,14 | 3,58 | 9,41 | 27,91 | 33,07 | 0 | 4 | 1 | 26005 |
| B6 | 5000 elemanda imleç | 36,88 | 40,25 | 2,09 | 3,44 | 12,74 | 17,46 | 1 | 0 | 0 | 13002 |
| B7 | 5000 elemanda sürükleme | 38,77 | 43,26 | 2,16 | 3,74 | 14,21 | 17,60 | 1 | 2 | 0 | 13004 |
| B10 | bir karede 100 toplu işlem | 80,37 | 125,33 | 4,29 | 12,91 | 28,69 | 33,94 | 0 | 203 | 100 | 26002 |
| B12 | 10 bin kelimelik paragrafa bir harf | 74,33 | 77,02 | 0,30 | 0,91 | 16,95 | 55,93 | 0 | 4 | 1 | 2504 |
| B13 | satır içi stilde renk, 10 bin | 67,17 | 74,66 | 5,57 | 0,00 | 26,91 | 32,56 | 1 | 0 | 0 | 26002 |
| B14 | `erk-10000.html` açılıyor (10 bin kart) | 1493,07 | 1511,70 | 110,42 | 699,02 | 199,83 | 476,98 | 30005 | 30005 | 20001 | 90006 |
| B15 | `erk-10000.html` tekerlekle kayıyor | 673,47 | 860,11 | 14,38 | 0,00 | 190,84 | 465,04 | 0 | 0 | 0 | 90006 |

| Konu | Not |
|---|---|
| B14 ve B15 | `examples/erk-10000.html`'in sayfası (10 bin kart, 30 bin eleman) ölçüm aracında üretiliyor; dosyanın kendisi depoda değil. Açılış yayın derlemesinde 1,5 sn: yerleşim 700 ms (20 bin paragrafın ilk şekillendirmesi), raster 477, display list 200. Hata ayıklama derlemesinde (`cargo run` `--release`'siz) kabuk aynı sayfayı 40 sn'de açıyor |
| Kaydırma | Bir tekerlek çentiği 673 ms: yerleşim çalışmıyor, ama display list 90 006 öğenin hepsini yeniden kuruyor ve raster hepsini çiziyor; görüntü alanında olan yüz kadar. Görünmeyeni çizmemek M5.6'nın ilk maddesi oldu; kaydırmanın kalanı (kaydırılan parçayı yeniden kurmadan taşımak) M5.6'nın parçaları ve kısmi sunumu |

### M5.6

İnceleme raporu `m5_4_layout_incremental_review.md` (#63–#68): bu işe
giren madde yok. Bir düzeltme: rapor 3498 WPT testinin "tamamı geçiyor"
diyor; doğrusu sonuçların tabanla tam eşit kalması (geçme oranları
%20–69, `expectations.txt`).

İlk PR: görüntü alanının dışı listede yok.

| Konu | Not |
|---|---|
| Model | Display list görüntü alanıyla kuruluyor (`DisplayList::build`'in `view`'u). Bir kutunun süslemesi, gölgesinin uzanabileceği pay (kayma, yayılma, bulanıklığın 3σ'sı) da hesaba katılarak görüntü alanına değmiyorsa hiç kurulmuyor; kurulan her öğe kendi mürekkebiyle (`ink`) yeniden eleniyor. Kısmen görünen öğe olduğu gibi kalıyor: pikseller aynı |
| Metin | Satır satır, yalnızca dikeyde: satırın kümeleri (`placed_clusters`) ve isabet bölgeleri, satırın koşularının yazı tipi kutularından tam hesaplanan bant (yükseltme, satır kayması ve göreli span'in en büyük kayması dahil) görüntü alanına değmiyorsa hiç hesaplanmıyor. Glif koşusu taban çizgisinin 3 em üstü ile 2 em altı arasında eleniyor (uzun yazılar ve yığılmış işaretler için pay). Koşuların metin aralıkları (kümeleri gezen `glyph_run_ranges`) ancak satırda görünen bir koşu varsa hesaplanıyor. Yatay eleme yok: sayfalar dikey kayıyor, sol taşmayı (italik, negatif yan boşluk) sınamak gereksiz bir pay doğururdu |
| Dönüşümler | `transform` altındaki öğeler dönüşümden önceki koordinatlarda; orada hiçbir şey elenmiyor (`Walk::transformed`) |
| İsabet testi | Yalnızca görüntü alanındaki noktalar sorulduğu için görüntü alanına değmeyen isabet bölgeleri de listede yok; her noktada aynı düğüm bulunuyor (test). Tarayıcıda da `elementFromPoint` görüntü alanı dışında `null` |
| Muhafız testi | `what_is_left_out_of_the_viewport_would_not_have_shown`: kutusunun dışına boyayan her şeyi (bulanık, uzağa kaymış ve yalnızca yayılan gölge, satırından yüksek glifler, göreli span, `vertical-align` ile yükselen metin, uzun bir satır içi kutunun aşağı ittiği satırlar, dönüşen kutu ve ondan sonra boyanan, kaydırma kabı, sabit kutu) taşıyan sayfa, her birinin kenarının hemen ötesine ve uzanabileceği kadar ötesine, sonra da baştan sona kaydırılıyor. Her konumda elemeli ve elemesiz liste piksel piksel aynı çiziliyor, her noktada isabet testi aynı düğümü buluyor; dönüşümler dışında listedeki her öğe görüntü alanına değiyor ve `build`'in döndürdüğü satır parçaları görüntü alanının yakınında |
| Kırılan test | `a_long_page_scrolls_with_the_wheel` bütün sayfanın glif koşularının listede olduğunu varsayıyordu (1500 px kaydırıp her koşunun 1500 px kaydığını denetliyordu). Artık 300 px kaydırıp örtüşen kısımda denetliyor: aşağıda kalan her koşu tam 300 px yukarıda |
| Mutasyonlar | Gölge bulanıklığının, yarısının, kaymasının (yatay ve dikey), yayılmasının yok sayılması; glif payının üstte ya da altta kalkması; yükseltmenin, göreli kaymanın, satır kaymasının (glif ve satır bandında) yok sayılması; satır bandında yazı tipi yükselişinin ya da inişinin unutulması; dönüşüm sayacının artmaması ya da geri alınmaması; süslemenin, satır içi arka planların, metin isabetlerinin, satırların, koşuların hiç elenmemesi: yakalandı. Sağ çıkanlar: dikdörtgenlere kenar yumuşatma için bir piksel pay (şekil geometrisinin dışına boyanmıyor, kenar dahil sayılıyor: ölüydü, silindi); satırın ön kontrolü (yalnızca süre; yerine aralıklar ilk görünen koşuda tembel hesaplanıyor) |
| Ölçüm | Aynı oturumda `main`'e (b71410a) karşı, medyan ms: B1 78 → 27, B6 60 → 16, B12 79 → 14, B13 68 → 20, B14 1559 → 997, B15 709 → 88. B15'te raster 491'den 7 ms'ye, display list 197'den 65 ms'ye indi; öğe 90 006'dan 100'e. Kalan display list süresi, öğe üretmese de her karede 30 000 elemanın stilini ve konumunu okuyan gezinti (~45 ms) ve kutu modelleri (~8 ms); kaydırmada listeyi hiç yeniden kurmamak M5.6'nın parçaları ve kısmi sunumunun işi. B14'ün kalanı ilk yerleşim (20 bin paragrafın ilk şekillendirmesi, ~790 ms) |


İkinci PR: görünmeyen paragraf gezilmiyor.

| Konu | Not |
|---|---|
| Ölçüm önce | Görünmeyeni çizmemekten sonra B15'in display list aşaması 65 ms'ydi, 100 öğe için. Geçici bir ölçümle: süsleme 1,3 ms, metin 49 ms (satır parçaları 26, glifler 22). Paragraf başına 2,4 µs, bütün satırları elendiği hâlde: bir satırın glif koşularını gezmek (`line.items()`) her koşunun genişliğini kümelerini toplayarak buluyor, ve eleme kararı için her kare iki kez gezildi |
| Bant | `ShapedText::band`: paragrafın metninin içerik kutusunun tepesinden aşağı nereden nereye boyayabildiği ya da imleç alabildiği. Her koşunun glif payı (taban çizgisinin 3 em üstü, 2 em altı; satır kayması, yükseltme ve koşunun göreli kayması dahil), satır parçalarının yazı tipi kutularını da kapsıyor (hiçbir yazı tipi 3 em yükselmiyor, 2 em inmiyor); ve satır içi arka planlar, kaymalarıyla. Paragrafın yerleşimiyle bir kez yapılıyor ve onunla kareler arasında paylaşılıyor (`Arc`). Gezinti bandı görüntü alanına değmeyen paragrafı tek karşılaştırmayla atlıyor; satır ve koşu düzeyindeki eleme uzun paragraflar için kalıyor |
| Test | `a_paragraphs_band_holds_all_its_text_paints_and_measures`: satırından yüksek metin, dolgulu arka planlı ve arka plansız göreli span, yükselen metin, satırından taşan dolgulu arka plan, uzun satır içi kutunun ittiği satırlar ve anonim paragraflar; her paragrafın satır parçaları, glifleri (taban çizgisinin bir em üstü, yarım em altı) ve arka planları bandının içinde. Görünmeyeni çizmemenin piksel testi bu sayfaya dolgulu satır içi arka planla genişledi |
| İlk tasarım | Bant önce üç ayrı örtüydü: glif payı, satır parçalarının yazı tipi kutuları ve göreli kaymanın en büyüğü, arka planlar. Altı mutantı sağ çıktı: örtüler birbirini kapsıyordu. Tek örtüye indirildi |
| Mutasyonlar | Bandın üstte ya da altta payının kalkması, satır kaymasının, yükseltmenin, gliflerin göreli kaymasının, arka planların ya da onların kaymasının yok sayılması: yakalandı. Paragrafların hiç atlanmaması sağ çıktı: satır düzeyindeki eleme aynı listeyi veriyor, kazanç yalnızca süre (aşağıda) |
| Ölçüm | Aynı oturumda `main`'e (12a3198) karşı, medyan ms: B15 75 → 31 (display list 55 → 12), B12 13 → 9, B1 24 → 20, B14 1092 → 878. B15'in kalanı: stil 13 ms (değişiklik yokken bütün belgeyi geziyor), display list 12 (gezinti ve her karenin kutu modelleri), raster 5 |

Üçüncü PR: değişiklik yokken stil çalışmıyor (tasarım §3.7.1, adım 1).

| Konu | Not |
|---|---|
| Ölçüm önce | B15'in stil aşaması 13 ms, değişiklik olmadığı hâlde: restyle her kare bütün belgeyi geziyor (düğüm başına durum, `<style>` taraması, Stylo gezintisi, 50 bin girişlik stil vektörünün kopyası); aynı aşamada bütün paragrafların renk taraması (`colours_split_alike`) ve belgenin URL taraması (`Resources::requests`) |
| Aynı stiller | Restyler kesintisizse (bir önceki kareyi görmüş, aynı görüntü alanı), belgede değişiklik yoksa ve etkileşim (hover, active, focus) aynıysa son karenin stilleri hasarsız, taşınmasız ve "stillenen 0" olarak yeniden kullanılıyor (`Styles::unchanged`); restyler'ın kare sayacı ilerliyor, sonraki kare artımlı kalıyor |
| Sakin kare | Değişiklik yok ve hiçbir elemanın stili değişmedi: renk taraması yapılmıyor (son kare zaten geçti ya da yerleşti). URL taraması ancak kaynak revizyonu da aynıysa atlanıyor: host'un yazı tipi kataloğu sonradan gelirse belge ve stiller aynı kalsa da yeni yazı tipleri istenir |
| Bulunan hata | İlk sürüm URL taramasını yalnızca sakin karede atlıyordu. Workspace testlerinde kabuğun ekran görüntüsü testi takıldı: katalog ilk kareden sonra geliyor, yazı tipi hiç istenmiyordu. Motor testi eklendi (`fonts_the_host_offers_later_are_asked_for`) |
| Ölü koşullar | "Belgenin tamamı yeni" (`Changes::everything`) hem stil hem sakin kare koşulunda gereksizdi: yalnızca yeni bir belgenin günlüğünde var, yeni belge yeni bir sayfa anahtarı ve restyler demek. Mutantları sağ çıktı, silindi |
| Mutasyonlar | Değişikliklerin, etkileşimin, kesintisizliğin yok sayılması, etkileşimin saklanmaması; sakin karede değişikliklerin, hasarın ya da kaynak revizyonunun yok sayılması: yakalandı. Hasar mutantı ilk koşuda sağ çıktı: belge değişmeden de stil değişebilir. İki test eklendi: hover bir span'in rengini komşularınınkine eşitleyince paragraf yeniden yerleşiyor, hover bir görüntü adlandırınca URL isteniyor. Sakin karede taramaların yine yapılması sağ çıktı: yalnızca süre |
| Ölçüm | Aynı oturumda `main`'e (e13124e) karşı, medyan ms: B15 42 → 21 (stil 17,5 → 0,05), B6 16 → 13, B13 16 → 14, B1 29 → 23. B15'in kalanı display list 14 (gezinti, kutu modelleri, `Scrolling`) ve raster 6: tasarımın 2. ve 3. adımları |

Dördüncü PR: kaydırma bandın içinde yalnızca listeyi taşıyor (tasarım §3.7.1, adım 2).

| Konu | Not |
|---|---|
| Model | Konumlar, belgenin kendi kaydırması dışında her kaydırma kabıyla hesaplanıyor (`Scrolling`): belgeyle kayan her şey belgenin koordinatlarında. Liste önce böyle kuruluyor (`Content`): belgeyle kayan öğeler belgenin, sabit kutular görüntü alanının koordinatlarında, her öğenin kayıp kaymadığı yanında. Sonra tek bir fonksiyon (`Content::scrolled`, `shift`) kayanları belgenin ofsetiyle taşıyor ve belgenin kaydırma çubuklarını ekliyor; bir CSS dönüşümünün matrisi M, p ↦ M(p − d) + d oluyor. Kâhin de aynı yoldan geçtiği için liste bit bit aynı: öğeleri ofset farkı kadar ötelemek `f32` yuvarlamasında kâhinden ayrılırdı |
| Bant | Görünmeyeni çizmeme, belgeyle kayanlar için görüntü alanı yerine bandı kullanıyor: ofsetin içinde bulunduğu, görüntü alanı boyunda bir ızgara hücresi ve bir sonraki. Ofset hücredeyken görüntü alanı bantta; bant hücre içindeki her ofset için aynı. İlk sürüm hücrenin bir önceki ve iki sonraki hücresini de alıyordu (4 ekran): liste 4 kat öğe taşıdı, kaydırma dışındaki kareler ve raster pahalandı; gereken iki hücre |
| Hızlı yol | Yerleşim tutuluyor, kare sakin ve kaynaklar aynıysa son karenin listesi ve kutularının yerleşimi (`KeptList`) veriliyor; iç kaydırıcıların ofsetleri ve görünen kaydırma çubukları aynıysa belgenin ofseti yazılıyor (`Scrolling::scroll_document`) ve bant aynıysa liste yalnızca taşınıyor. Görüntü alanı denetimi gereksizdi (mutantı sağ çıktı): başka görüntü alanı her şeyi baştan stilliyor, kare sakin değil |
| Kutu modelleri | Her kare 30 bin elemanın kutu modeli kuruluyordu (~8 ms); artık sorulunca hesaplanıyor (`box_model`) |
| `listed` sayacı | `FrameStats::listed`: karede belgeden kurulan öğeler, liste taşındığında 0 |
| Testler | `a_scroll_inside_the_band_moves_the_last_list`: hücre içinde kaydırma 0 öğe kuruyor, hücre değişince kuruyor; kutu modeli kaydırma kadar kayıyor; her kare kâhinle. `a_scrolled_document_paints_as_the_document_moved_up`: 300 px kaydırılan sayfa, gövdesi 300 px yukarıda kaydırılmamış sayfayla aynı pikselleri veriyor; her öğe türü (dikdörtgen, yuvarlak arka plan, kenarlık, gölge, iki tür gradyan, dönüşüm, kırpan kap, metin) ve yerinde kalan sabit kutu ile sabit kutudaki kaydırma kabı. Kâhin `shift`'in hatasını göremez (aynı fonksiyonu kullanıyor); bu test bağımsız bir referans. Görünmeyeni çizmemenin piksel testi artık öğelerin banda değdiğini denetliyor |
| Mutasyonlar | `shift`'in her kolu (dikdörtgen, çerçeveler, gölge kırpması, gradyan çizgisi, merkezi ve çerçeveleri, glifler, dönüşüm ve dönüşümün yalnızca ötelenmesi), her şeyin kayması, kırpmaların kaymaması, tek hücrelik bant, sabitlerin bantla elenmesi, sabit kutudaki kabın kayması; hızlı yolda bandın, iç kaydırmaların, çubukların yok sayılması, ofsetin yazılmaması, her karede verilmesi; kutu modelinde ofsetin çıkarılmaması, konumlarda belgenin kaydırması: yakalandı. Sabit kutudaki kap mutantı ilk koşuda sağ çıktı (test sayfasında yoktu; eklendi). Görüntü alanı denetimi ölüydü, silindi |
| Ölçüm | Aynı oturumda `main`'e (51f4e50) karşı, makine yüklüyken (medyan ms): B15 54 → 12 (display list 41 → 0,2; kalan raster 11), B6 51 → 33, B1 97 → 54, B14 2181 → 1581. Yük mutlak sayıları şişirdi; oranlar aynı koşudan. Bant değişen karelerde liste yeniden kuruluyor (B15'in p95'i 30 ms): sıradaki adım raster'ın şeritleri |

Beşinci PR: bant değişince yalnızca bandın kutuları geziliyor.

| Konu | Not |
|---|---|
| Ölçüm önce | Dördüncü PR'dan sonra B15'in medyanı 6 ms, p95'i 13 ms: bant her değiştiğinde liste yeniden kuruluyor ve gezinti, liste yalnızca görüneni tutsa da 30 bin elemanın hepsini dolaşıyordu |
| Denenen ve bırakılan | Raster'ın hedefinin dışındaki öğeleri çizmemesi (bant görüntü alanının iki katı): yüklü makinede raster 11 ms ölçülmüştü, sakin makinede `main` de 6 ms; kazanç yok, vello_cpu ekran dışındaki geometriyi zaten ucuza atlıyor. "Raster hiç elemesin" mutantı da sağ çıkmıştı. Geri alındı |
| Aralıklar | `Extents`: her düğümün ve tuttuğu her şeyin boyayabildiği ya da imleç alabildiği dikey aralık, öğelerinin kurulduğu koordinatlarda: kutusu ve dış gölgeleri, kendi metninin ve anonim paragraflarının bantları, torunlarınınkiler. Sabit bir kutunun (görüntü alanının koordinatları) ve dönüşümlü bir kutunun (dönüşümden önceki koordinatlar) aralığı, ve onları tutan her kutununki, sınırsız. Yeni her yerleşimde ya da iç kaydırmada belgenin bir gezintisiyle yapılıyor, liste ve kaydırma yerleşimiyle tutuluyor (`KeptList`) |
| Gezinti | Aralığı bandı ıskalayan kutuya hiç girilmiyor. Konumlandırılmış torunlar katmanlarını onu gezen atadan alıyor; aralık onları da tuttuğu için atlanan alt ağacın görünen katmanı yok. Bant değişen sakin karede kaydırma yerleşimi ve aralıklar yeniden kullanılıyor, yalnızca yeni bandın listesi kuruluyor |
| Kâhin | Aralıkları kullanmıyor (`Last::bounded`): dar kalan bir aralık kâhinle fark olarak görünür |
| Metin kutudan | Metnin bandı kutunun kaydırılmamış yerinden ölçülüyor: metnini kaydıran kutu onu kırpar, görüneni kutusunun içinde. İçerik kökeninden ölçmenin mutantı sağ çıktı, sadeleştirildi |
| Testler | Görünmeyeni çizmemenin piksel testinin sayfasına üç durum eklendi: anonim paragrafta göreli kayan metin, sayfanın ortasında bir kutunun içindeki sabit kutu, tuttuğu kutudan 500 px yukarı taşınan dönüşüm; her biri kenarlarına kaydırılıyor. Liste kâhinsiz kuruluyor ve piksel piksel, isabet isabet karşılaştırılıyor |
| Mutasyonlar | Gölgenin, kendi metninin, anonim metnin, çocukların yok sayılması; sabit ya da dönüşümlü kutunun sınırlı sayılması; sınırsız çocuğun yok sayılması: yakalandı. Üç durum ilk koşuda sağ çıktı (test sayfasında yoktu; eklendi). Sağ çıkanlar: hiç atlamamak (yalnızca süre, aşağıda) ve kâhinin aralıkları kullanması (kâhinin bağımsızlığı, testle görünmez) |
| Ölçüm | Aynı oturumda `main`'e (77ea4df) karşı, medyan ms: B15 6,00 → 5,99, p95 13,41 → 7,32, p99 13,99 → 7,37: kaydırmanın en kötü karesi de 120 Hz'in 8,3 ms'sinin altında (CPU raster'ıyla; GPU'da raster 1,5–4,6 ms). Bedeli yerleşim değişen karelerde aralıkların bir gezintisi: B6 10,9 → 11,7 |

Altıncı PR: belge değişen karede raster yalnızca değişen yeri çiziyor.

| Konu | Not |
|---|---|
| Ölçüm önce | Kaydırma bittikten sonra belge değişen karelerde (B1 metin, B6 imleç, B7 sürükleme, B13 renk) raster her kare bütün kareyi çiziyordu: ~4 ms, karenin üçte biri |
| Model | Raster kareyi 32 px'lik döşemelere bölüyor (`damage::Tiles`). Her döşemenin özeti, ona boyayabilen öğelerin boyama sırasıyla özeti; her öğe onu saran kırpmaların, saydamlık gruplarının ve dönüşümlerin özetiyle birlikte. Bir dönüşümün içindeki öğe her döşemeye sayılıyor (dönüşümden sonra nereye düşeceği bilinmiyor). Tuvalin rengi her döşemenin tohumu. İsabet bölgeleri boyamadığı için özette yok. Son karenin özetinden farklı döşemeler hasar; satır satır dikdörtgenlere birleşiyor |
| Kısmi çizim | `paint::paint_damage`: tam karenin boyutunda ve koordinatlarında, hasara değebilen öğeler çiziliyor (dönüşüm içindekiler ve push/pop'lar hep), yalnızca hasarlı piksellerin kopyası son kareye yazılıyor. Bir piksel tam karedekiyle aynı çıkıyor: aynı öğeler aynı sırayla aynı yerde. Öğeleri ötelemek (döşemeyi kendi koordinatlarında çizmek) `f32` yuvarlamasıyla tam kareden ayrılabilirdi |
| Tasarımdan sapma | Tasarım kutu başına display list parçaları ve düğüm → parça yan tablosu öngörüyordu. Döşeme özetleri her değişikliği (stil, yerleşim, kaydırma, gelen görüntü, boyama sırası) yan tablosuz görüyor; özetin eksiksizliği birim testiyle kanıtlanıyor. `RenderBackend` yerine CPU ve GPU yolunun ortak `Canvas` arayüzü yetti |
| GPU yolu | vello_hybrid'de kısmi sunum ölçüme göre gerekmedi: tam kare 1,5–4,6 ms (`measure --paint --gpu`, 10 bin kartlık sayfa). Hasar yalnızca CPU yolunda; GPU sunduğunda tutulan CPU karesi bırakılıyor |
| Eşik | Karenin yarısından fazlası hasarlıysa tam kare (`WHOLE_ABOVE`); boyut ya da ölçek değişince de |
| Muhafız | `a_frame_painted_again_only_where_it_changed_is_the_whole_frame`: metin, renk, satır içi arka plan, imleç, kesirli konumda sürüklenen kutu, saydamlık grubu ve değeri, `z-index` takası, içeriğini taşıyan dönüşüm, kırpan kap, gölge ve bulanıklığı, gradyan ve renkleri, tuval rengi ve kaydırma boyunca her kısmi kare aynı listenin tam çizimiyle piksel piksel aynı; karelerin yarısından fazlası kısmi. `every_field_an_item_paints_with_is_in_its_digest`: her öğe türünün her alanı değişince özet değişiyor. `a_glyph_damages_the_tiles_its_ink_reaches`: döşeme sınırındaki glif sonraki ve üstteki döşemeyi hasarlıyor. Kural tablosuna girdi |
| Mutasyonlar | Grupların özette olmaması, sıranın yok sayılması, dönüşümün sınırlı sayılması, glif payının üstte ya da sonda kalkması, tuval renginin, dikdörtgen renginin, glif renginin ve yerlerinin, saydamlığın, gölge bulanıklığının, gradyan duraklarının özette olmaması: yakalandı. İlk koşuda yedisi sağ çıktı: dördü için test sayfasına adım, üçü için alan birim testi eklendi. Kenar yumuşatma için bir piksel pay sağ çıktı: şekil geometrisinin dışına boyanmıyor, ölüydü, silindi. Tuvali yalnızca hasarlı alanlara doldurmak sağ çıktı: yalnızca hasarlı pikseller kopyalandığı için aynı; sadeleştirildi. Sağ çıkanlar (yalnızca süre): isabet bölgelerinin hasar sayılması, eşiğin yok sayılması ve hasarlı çizimde her öğenin çizilmesi; sonuncusu ölçüldü, raster'ı yarıya indiriyor |
| B11 | Aynı oturumda döşeme 16, 32, 64 px: raster B1 1,89 / 1,94 / 1,51, B6 1,79 / 1,66 / 1,63, B7 1,98 / 2,12 / 1,93, B13 1,70 / 1,64 / 1,79 ms; fark gürültü düzeyinde, 32 kaldı |
| Ölçüm | Aynı oturumda `main`'e (17111a5) karşı, raster aşaması: B1 4,02 → 1,94, B6 3,99 → 1,66, B7 3,96 → 2,12, B13 4,27 → 1,64 ms; kare B1 20,9 → 18,6, B6 11,6 → 9,9, B7 12,0 → 10,4, B13 12,8 → 9,5 ms. Kaydırma (B15) bütün döşemeleri değiştiriyor, tam kare çiziliyor; o yol değişmedi |

### M5.7

İlk PR: varsayılan eylemin iptali (karar 7).

| Konu | Not |
|---|---|
| Önce | Bir tuşun varsayılan işi (Tab odağı taşır, Enter ve Space odaklı düğmeye ya da bağlantıya tıklar) `Page::key` içinde, olay host'a ulaşmadan yapılıyordu; host onu durduramıyordu (M4.1 notu) |
| Model | Motor tuş olayını (`Engine::key`, en fazla bir olay) ve varsayılan işini (`Engine::key_default`) ayrı veriyor. `App::input` önce olayı dağıtıyor; hiçbir callback `Context::prevent_default` çağırmadıysa varsayılan işi yapıyor ve doğurduğu odak ve tıklama olaylarını dağıtıyor. Bayrak her dağıtımda sıfırlanıyor. Yayılmayı durdurmaz: DOM'daki gibi iki ayrı şey |
| C-ABI | `erk_event_prevent_default(app)`, `erk_event_stop_propagation`'ın eşi: yalnızca callback içinde, dışarıda `ERK_ERR_INVALID_ARGUMENT`. ABI 8 (ekleme, kırıcı değil); `erk.h` cbindgen'den; C örneği Enter'ı iptal edip tıklamanın gelmediğini, abonelik kalkınca geldiğini denetliyor |
| Kapsam dışı | İşaretçi basışının odağı taşıması iptal edilemiyor: host'a basış (`pointerdown`) olayı gitmiyor; o olay geldiğinde iptali de gelir. Gönderimin (`SUBMIT`) varsayılanı formlarla (M5.10) |
| Testler | Rust: iptal edilen Tab odağı taşımıyor, sonraki taşıyor (bayrak sızmıyor); capture aşamasında iptal edilen Enter ve Space tıklamıyor, iptal kalkınca tıklıyor. C-ABI'nin Rust testi ve C örneği. Fuzz yorumlayıcısının callback'leri de iptal edebiliyor: kâhin bu yolu da görüyor |
| Mutasyonlar | İptalin yok sayılması, varsayılan işin hiç yapılmaması, bayrağın sıfırlanmaması, `prevent_default`'un bir şey yapmaması, C-ABI'nin callback dışında da kabul etmesi ya da iptal etmemesi: yakalandı. Olayların döngüyle dağıtılması sağ çıktı (bir tuş tek olay üretiyor): `Engine::key` artık `Option<Event>` |

Arada bir düzeltme PR'ı (#80): fuzz, belge imlecin üstünde gezdiği karede
kaydırılacak kadar uzayınca çubuğunun çizilmediğini buldu (M2'den beri). Çubuklar
önceki karenin kaydırma kaplarından alınıyordu; artık çizilen karenin
kendisinden. Önceki karenin listesi yalnızca aynı çubuklarla yeniden
kullanılıyor: iç kapların çubukları içeriğin içinde.

İkinci PR: `:focus-visible`.

| Konu | Not |
|---|---|
| Önce | Stylo `:focus-visible`'ı ayrıştırıp `FOCUSRING` durumuna bağlıyor, ama Erk'in eşleyicisi onu hiç eşlemiyordu: klavye kullanıcısı için çizilen halka ya her tıklanan düğmede görünüyor ya da hiç görünmüyordu |
| Model | `Interaction.focus_visible` odaklı elemanın odağını gösterip göstermediğini söylüyor; gösteriyorsa eleman `FOCUSRING` durumunu alıyor. Sayfa odak taşınırken belirliyor: klavye taşıdıysa ya da eleman yazı alıyorsa (metin `input`, `textarea`) gösteriliyor, başka bir şeye basış taşıdıysa gösterilmiyor; tarayıcılar gibi (Selectors 4 §9.4). Yerinde kalan odak eskisini koruyor |
| Yeniden stil | Gösterilip gösterilmemesi yalnızca odakla birlikte değiştiği için, seçicilerin bağlı olduğu durumlara `FOCUSRING`'in eklenmesi yetiyor: yalnızca `:focus-visible` kuralı olan bir sayfa Tab'dan sonra yeniden çiziliyor. `react_to`'da ayrıca `focus_visible` karşılaştırması mutasyonda sağ çıktı (odak değişimi zaten yakalıyor) ve kaldırıldı |
| Testler | `the_keyboard_shows_the_focus_and_a_press_does_not` (Tab gösteriyor, basış göstermiyor, basılan metin alanı gösteriyor), `a_page_with_only_focus_visible_rules_shows_the_keyboards_focus` (kâhinle) |
| Mutasyonlar | Hiç eşlememe, her odakla eşleme, halka durumunun verilmemesi, seçici bağımlılığında halkanın unutulması, klavyenin göstermemesi, basışın göstermesi, yazı alanın göstermemesi, etkileşimin değeri taşımaması: sekizi de yakalandı |

Üçüncü PR: girdi, değişiklik ve gönderim olayları, değer API'si (karar 8).

| Konu | Not |
|---|---|
| Önce | `erk_on` girdi, değişiklik ve gönderimi reddediyordu; host bir kontrolü yalnızca öznitelikleriyle okuyabiliyordu. `value` özniteliği işaretlemenin varsayılanı; bir şey yazıldıktan sonra alanın tuttuğu değil |
| Olaylar | `EventKind::Input`, `Change`, `Submit`; `erk_on` kabul ediyor. Onları kontroller doğuracak (M5.8, M5.10); host'un yazdığı değer olay doğurmuyor, DOM'daki gibi |
| Model | Durum belgenin yan tablosunda (`Document::controls`, `NodeId` → değer, işaretlilik ya da seçililik), elemanda değil: kimsenin yazmadığı eleman yer kaplamıyor (M5.13), silinen düğüm ve değiştirilen belge iz bırakmıyor. Okuma DOM'un `value`, `checked`, `selected`'ı gibi: yazılan, yoksa işaretlemenin söylediği. `input`'ta satır sonları atılıyor, `url` ve `email` kırpılıyor; `textarea`'nın varsayılanı metni (`\r\n` → `\n`); `select`'in değeri seçili seçeneğin değeri, yazmak o değerdeki ilk seçeneği seçiyor, hiçbiri yoksa hiçbirini; onay kutusu, radyo ve `option`'ın değeri `value` özniteliği. Radyo grubu: aynı `name`, aynı form, aynı ağaç. Tek seçimli listede hiçbir şey işaretli değilse ilk devre dışı olmayan seçenek, birden çoğu işaretliyse sonuncusu |
| Yeniden stil | Onay kutusunun, radyonun ve seçeneğin değeri bir öznitelik: seçiciler görüyor. `set_value` elemanı günlüğe yazıyor ve kare istiyor. Öteki değerler ve `:checked` henüz çizilmiyor; kontrollerle (M5.8, M5.10) günlüğe girecekler |
| C-ABI | `erk_node_value` (`erk_node_attr` gibi tampona; değeri olmayan elemanda `ERK_ERR_NOT_FOUND`), `erk_node_set_value`, `erk_node_checked` (`*out` 1 ya da 0), `erk_node_set_checked` (yalnızca 0 ya da 1). ABI 9, ekleme |
| Bilinen eksik | HTML, bir listeye seçenek eklenip çıkarılınca seçililik algoritmasını yeniden çalıştırıyor; Erk ilk seçeneğe yalnızca listede hiçbir şey yazılmamışsa düşüyor. Seçimi kullanıcı yaptığında (M5.10) gelir |
| Testler | `erk-dom`: metin alanı, `textarea` (host'un yazdığı `\r` dahil), `select` (`optgroup`, devre dışı, çoklu), seçeneğin seçililiği, radyo grubu (ad ve form), değeri olmayan eleman, silinen ve değiştirilen belge. `erk`: Rust API ve olay doğmaması; motor: onay kutusunun değeri yeniden stilliyor (kâhinle); C-ABI testi. Fuzz yorumlayıcısı değer ve işaretlilik yazıyor, okuyor, yeni olay türlerine abone oluyor; form kontrollü bir sayfası var |
| Mutasyonlar | 30 mutasyondan 29'u yakalandı. İlk turda kaçan yedisi için test eklendi: ayrıştırıcının zaten düzelttiği `\r\n` (host'un yazdığı metinle), aynı değerdeki bütün seçeneklerin seçilmesi (seçililik `checked` ile okunur oldu; plan bunu "seçili seçenek" diye istiyordu), başka addaki radyo, işaret kaldırmanın grubu etkilemesi, metin alanının işaretlenebilmesi, `set_value`'nun günlüğe yazmaması ve kare istememesi. Sağ çıkan: tek seçimli listede seçilen seçeneğin ötekileri bırakması. Gösterim kuralı (son işaretli) aynı sonucu veriyor ve sonraki yazma eski işareti düşürüyor; fark yalnızca seçenek silinince görünürdü, o da bilinen eksikte |

### M5.8

İlk PR: metin alanının çizimi.

| Konu | Not |
|---|---|
| Önce | `input` ve `textarea` için UA kuralı yoktu: satır içi, boş elemanlardı; değerleri hiçbir yerde çizilmiyordu |
| Model | Yerleşim kutusunu kurarken (`Builder::build`) bir metin alanı çocuklarının yerine değerini tek bir metin parçası olarak alıyor (`InlineToken::Text`'in düğümü artık isteğe bağlı: düğümsüz metin bloğunun rengiyle boyanıyor, isabeti bloğun). DOM'a düğüm eklenmiyor: host'un gördüğü ağaç aynı. Şifre değeri karakter sayısı kadar nokta. Alan satır içi yazılsa da atomik (`display: inline`) |
| Günlük | `State`'e yazılmış değer (`Document::value_set`) girdi, `Changes::values` onun farkı. Türetilmiş değer değil: `textarea`'nın türetilmiş değeri metniyle değişiyor, metin zaten kendi değişikliği. Değer değişikliği yalnızca boyama değil; alan sığ dokunuşla yeniden kuruluyor. `value` ve `type` öznitelikleri yerleşim öznitelikleri |
| UA | HTML'in "Rendering" bölümünden: satır içi blok; görünüm Erk'in (karar 4): 13,333 px sans-serif, 1 px gri kenarlık, beyaz zemin, `width: 20ch`; `input` `pre` ve `overflow: hidden`, `textarea` `pre-wrap`, `overflow: auto`, `2.8em` yükseklik. Metin dışı `input` türleri dışarıda (M5.10) |
| Taban çizgisi | CSS 2 §10.8.1 taşmayı kırpan satır içi bloğu alt kenarına oturtuyor; tarayıcılar alanı metninin taban çizgisine oturtuyor. Yerleşim kutusunda `field` bayrağı, `measure_atoms` alanda taşmaya bakmıyor |
| Ölçüm | Bir alana değer yazmak yalnızca iki alanı şekillendiriyor (`shaped` 2); alanı tutan paragraf yalnızca yeniden ölçülüyor |
| Chrome referansı | Kurulu Chrome 155, referanslar 154'le yakalanmıştı; yakalama komutu sürüm karıştırmıyor. Bütün sayfalar 155'le yeniden yakalandı: her görüntü, kutu ve metin dikdörtgeni bayt bayt aynı, yalnızca sürüm değişti. `text-fields` sayfası (`appearance: none`, CSS'le stillenmiş alanlar): 14 kutunun 14'ü, 7 satırın 7'si Chrome'la 1 piksel içinde; içerik skoru %86,67, fark alanların içindeki gliflerin kenarı (Chrome düzenlenebilir metni başka yumuşatıyor; konumlar aynı) |
| Beyaz boşluk | Alanın değeri yazıldığı gibi: sayfa `white-space: normal` ya da `nowrap` verse de boşluklar ve satır sonları korunuyor, stil yalnızca sarmayı seçiyor (WPT `textarea-always-preserves-spaces`; tarayıcılar alanın iç düzenleyicisinde böyle çiziyor). Kural düğümsüz metinde: Erk'in kendi yazdığı metin |
| WPT | `textarea-pre-wrap-014` PASS'ten FAIL'e, gerekçesiyle: alan çizilmediği için test ve referans ikisi de boştu. Çizilince `div` eşi `pre-wrap-014` gibi düşüyor (yumuşak sarmada asılı boşluklar iki yana yaslamada hâlâ sayılıyor). `textarea-always-preserves-spaces` boşluk koruma kuralıyla geçmeye devam ediyor |
| Kırpma | Tarayıcılar tek satırlı alanın metnini içerik kutusunda kırpıyor: dolgu boş kalıyor. Kaydırma kapsamının alanı tek satırlı alanda içerik kutusu (`scroll.rs`); `textarea` dolgu kutusunda, kaydırılan bir kap gibi. Skor %86,54'ten %86,67'ye |
| Mutasyonlar | 18'den 17'si yakalandı (kırpmanın dolgu kutusuna dönmesi altın görüntüde ve referans skorunda). İlk turda kaçan üçünden ikisi için test eklendi (onay kutusu metin alanı değil; alanın metnine işaret alanı buluyor), biri ölü koddu ve silindi (boş alana sıfır genişlikli boşluk: boş paragraf da bir satır tutuyor). Sağ çıkan: düğümsüz metni belgede olmayan bir düğüme atfetmek; o düğüm hiçbir aramada çıkmıyor, gözlemlenemez. Gerçekçi hata, metni alanın kendisine atfetmek, isabet testinde yakalanıyor |

İnceleme raporu (`docs/reviews/m5_6_to_8_incremental_and_forms_review.md`,
2026-10-14): M5.6–M5.8'in ilk adımının özeti ve onayı; düzeltme isteyen
madde yok. Kayda değer iki not: raporun andığı kaydırma süresi (12 ms)
#73'ün ölçümü, M5.6'nın sonu B15 p95 7,3 ms; ve Erk bir tarayıcı motoru
değil, gömülü bir UI motoru (proje kuralları, "Ürün").

İkinci PR: düzenleme.

| Konu | Not |
|---|---|
| Model | Odaktaki metin alanının imleci sayfada: değerde bir bayt konumu (`Page::caret`), odak alana gelince sonda. Odak alındığındaki değer ve kullanıcının düzenleyip düzenlemediği (`focus_value`): odak giderken kullanıcı değiştirdiyse ve değer farklıysa `blur`'dan önce `change`, tarayıcılar gibi. Host'un yazdığı değer `change` doğurmuyor |
| Tuşlar | `Key`'e ve C-ABI'ye Delete, dört ok, Home, End (`ERK_KEY_DELETE`..`ERK_KEY_END`, 7–13). Tanınan bir tuş başka bir değerle gelmiyor ama yeni değerler eski bir host'un `ERK_KEY_OTHER` gibi okuması gereken değerler: ABI 10 (M4.5'teki Geri Silme gibi). winit eşlemesi testli |
| Düzenleme | Tuşun varsayılan işi (`Page::edit`, karar 7): karakter ve boşluk imlece giriyor; Enter yalnızca `textarea`'da satır sonu; Geri Silme ve Delete bir grafem kümesi siliyor, oklar bir grafem kümesi ilerliyor (`icu_segmenter`, Stylo'nun zaten getirdiği; birleşik karakter ve bayrak tek adım); Home ve End satırın başı ve sonu; yukarı ve aşağı `textarea`'da bir satır, aynı sütunda (satırlar metnin satır sonları arası; sarılan satırlar imlecin yeriyle 3. adımda). Değişen her değer bir `input` olayı; yalnızca imleç oynarsa olay yok, kare var |
| Kullanıcının değeri | `Document::set_typed_value`: `input`'ta satır sonları atılıyor ama `url` ve `email` kırpılmıyor; kırpılsa son yazılan boşluk anında silinirdi |
| İmleç | Odaktaki alanın imleci 1 piksel genişliğinde, alanın renginde, satırının yüksekliğinde; Parley'nin imleç geometrisinden (`Cursor::geometry`), şifrede nokta sayısına çevrilerek. Liste kurulduktan sonra ekleniyor (vurgu gibi): kâhin de aynı yoldan geçiyor. Bir kare istemek için `Engine` düzenlemeden ya da imleç hareketinden sonra `changed` |
| Testler | Motor: yazma, gezinme, silme ve imlecin çizimi kâhinle (`typing_in_a_focused_field_edits_its_value_at_the_caret`), birleşik karakter ve bayrak (`the_caret_steps_over_a_grapheme_cluster_whole`), `textarea`'nın satırları, tıklamayla odaklanan şifre alanında imleç noktaların sonunda, `change`'in ne zaman geldiği (host'un yazdığı değer, değişip geri dönen değer). `erk`: abonenin her karakterde yeni değeri görmesi, iptal edilen tuşun yazmaması. C-ABI: yeni tuşların iki yönlü eşlenmesi. Fuzz yorumlayıcısının tuşlarına yeniler ve grafem kümeleri girdi |
| Mutasyonlar | 24 mutasyondan 23'ü yakalandı. İlk turda kaçan yedisinden altısına test eklendi (sağ ok, tek satırda Enter'ın olay doğurmaması, `textarea`'da End, host'un değeri değiştirmesi, değişip aynı kalan değer, şifrede imlecin bayt yerine nokta sayısı); biri ölü koddu ve silindi (imlecin odakla süzülmesi: odak taşınırken imleç zaten kuruluyor ya da kalkıyor) |

Üçüncü PR: imlecin zamanı.

| Konu | Not |
|---|---|
| Önce | `App::tick`'in `now_ns`'i hiçbir yere gitmiyordu; çekirdek saat okumadığı için (p1-contract §7) bir şeyin kendiliğinden değişmesinin yolu yoktu |
| Saat | `Engine::set_time` host'un saatini sayfaya veriyor; saat geri giderse duruyor sayılıyor. İmleç, son oynadığı andan (odak, düzenleme, ok) beri her yarım saniyenin ilk yarısında görünür: yazarken hep görünür, tarayıcılar gibi. Görünürlük değişince bir kare; imleç yoksa hiçbir an kare istemiyor |
| Bir sonraki tur | `Engine::next_tick` / `App::next_tick` / `erk_app_next_tick` (ABI 11, ekleme ama sürüm bir host'un bilmesi gereken bir istek getirdiği için): imlecin bir sonraki değişimi, yoksa `None` (`ERK_ERR_NOT_FOUND`). Erk'in pencere döngüsü `ControlFlow::WaitUntil` ile o zamana kadar bekliyor, yoksa yalnızca girdiyi |
| Ölçüm | B17 (yeni): B6'nın 5000 elemanlı sayfasında gerçek bir alanın imleci yanıp sönüyor, başka hiçbir şey değişmiyor. Yayın derlemesinde ortanca 3,84 ms, p95 4,73 ms; stil 0,06 ms, yerleşim 0, liste yeniden kurulmuyor (listed 0), süre raster'ın (3,4 ms). B6 (taklit imleç: bir `span`'in `visibility`'si) aynı oturumda 21,5 / 30,0 ms: gerçek imleç belgeye dokunmuyor. Makine bu oturumda gürültülüydü (B1 26,9 ms, geçmişte ~18); ilk B17 turu 7,60 / 10,86 ms. Ölçüm aracı turları yarım saniye arayla saatliyor; saate bağlı başka bir şey olmadığı için öteki senaryolar değişmiyor |
| Testler | Motor: imlecin yanıp sönmesi, yazarken görünmesi, alandan çıkınca durması, imleç yokken kare istememesi, geri giden saat (`the_caret_blinks_on_the_hosts_clock_and_shows_while_typing`). `erk`: `next_tick` odakla geliyor, odakla gidiyor. C-ABI: `erk_app_next_tick` ve boş çıkış işaretçisi |
| Mutasyonlar | 12 mutasyondan 12'si yakalandı; ilk turda kaçan (imleç yokken de yanıp sönme anında kare) için alandan çıktıktan sonraki bir an eklendi |

Dördüncü PR: imlecin yeri ve `placeholder`.

| Konu | Not |
|---|---|
| Tıklama | Bir metin alanına basış imleci bastığı yere koyuyor: son karenin metninde Parley'nin `Cursor::from_point`'i, şifrede nokta sayısından karaktere. Odaklı alana yeniden basmak da imleci taşıyor. `placeholder` görünürken imleç başta |
| Görünür tutma | İmleç oynadığı karede (odak, düzenleme, ok, basış) görünmüyorsa alan onu gösterecek kadar kayıyor: tek satır yatay, `textarea` dikey, gerektiğinden fazla değil. Pay `build` içinde, yerleşimden sonra ve kaydırma kapsamları kurulmadan önce hesaplanıyor; sayfanın kaydırma tablosuna oradan giriyor, kâhin de aynı payı görüyor. Yalnızca imleç oynayınca: kullanıcının tekerlekle kaydırdığı bir `textarea` imleç yerinde durdukça orada kalıyor (tarayıcılar gibi) |
| İmleç payı | Tek satırlı alanın kaydırılabileceği yer metninden bir piksel fazla: sondaki imleç kenarın içinde görünüyor (Chrome da imlecin genişliğini katıyor). Bu pay olmadan kaydırma metinde durdu, imleç tam kenarda görünmez kaldı (testin ilk koşusu) |
| İmlecin çizimi | İmleç alanın kendi kaydırmasıyla çiziliyor (`text_origin`: içerik kutusunun köşesi, alanın payı ve belgenin kaydırması); tıklamayla aynı başlangıç |
| `placeholder` | Değer boşken alan `placeholder`'ını gösteriyor (`input`'ta satır sonları atılmış), gri (#757575, Erk'in kendi görünümü; `::placeholder` yok). Rengi yerleşim değil görüntü listesi seçiyor: belgeye bakıp (`layout::placeholder`) |
| Testler | Basış imleci yerine koyuyor (aynı alanda yeniden, şifrede sonun ötesi ve iki nokta arası); uzun değerde imleç görünüyor, Home başa döndürüyor; `textarea` imlece kayıyor, kullanıcının kaydırmasından geri çekilmiyor; `placeholder` gri, yazınca gidiyor, silince dönüyor, değişince yeniden yerleşiyor |
| Mutasyonlar | 14 mutasyondan 13'ü yakalandı, biri ölü koddu ve silindi (`placeholder` görünürken basışı başa koyan erken dönüş: değer boş, hesap zaten 0'a iniyor). İlk tur geçersizdi: önceki PR'ın tıklama testi alanın başına basıp imleci sonda bekliyordu, bu adımda kırıktı ve birkaç mutasyonu "yakalamış" görünüyordu. Test değerin ötesine basacak biçimde düzeltildi, bozma betiği artık önce tabanın yeşil olduğunu denetliyor. Sağlam tabanla kaçanlar için: şifrede iki nokta arasına basış; kullanıcının kaydırdığı `textarea`'nın yanıp sönme karelerinde de yerinde kalması (imlecin her karede ya da bayrak sıfırlanmadan görünür tutulması onu geri çekiyordu) |

Beşinci PR: seçim (dördüncü adımın ilk yarısı; pano ikinci yarısı).

| Konu | Not |
|---|---|
| Model | İmleç seçimin odak ucu, yanında bir çapa (`Page::anchor`); ikisi eşitse seçim yok. Odak alana gelince ikisi de sonda; basış ikisini de bastığı yere koyuyor, Shift'li basış yalnızca odağı. Odaklı alanda basılı sürükleme odağı işaretçinin altına taşıyor (`pressed` alanın kendisiyken) |
| Tuşlar | Shift'le ok, Home ve End seçimi genişletiyor; Shift'siz sol ve sağ ok seçimin kenarına gidiyor. Yazılan, Geri Silme ve Delete seçimin yerini alıyor. Control+A hepsini seçiyor. Control (AltGr değil: Windows'ta AltGr Control ile Alt'tır, Türkçe klavyede `@`) ya da Meta ile bir harf komut, yazı değil: önceden Control+A alana "a" yazıyordu |
| Çizim | Seçim, Parley'nin `Selection::geometry` dikdörtgenleriyle metnin üstüne yarı saydam mavi (Erk'in kendi rengi, `::selection` yok), alanın içerik kutusuna kırpılarak; liste kurulduktan sonra, imleçten önce. Kâhin aynı yoldan |
| Sonraya kalan | Pano (Control+C/X/V, karar 5) bu adımın ikinci PR'ı. Çift ve üçlü basışla kelime ve satır seçimi, Control'lü okla kelime gezintisi, sarılan satırlarda görsel satır gezintisi (Parley'nin `next_line`'ı hazır) ve host'un seçimi okuyup yazacağı API (DOM'un `selectionStart`/`setSelectionRange`'i) IME adımıyla ya da M5.10'la |
| Mutasyonlar | 16 mutasyondan 16'sı yakalandı (taban önce yeşil denetlendi); ilk turda kaçan ikisi için: ileri doğru seçimde sol okun seçimin başına gitmesi, kaymış dar alanda seçimin alanın içine kırpılması |

M5.13 inceleme raporu (`docs/reviews/m5_13_memory_sciter_slint_architecture.md`,
2026-11-04): değerlendirildi. Maddeleri M5.13'ün yürütme sırası olarak
alınıyor: önce B16 profili (CPU ve GPU, özel bellek ile çalışma kümesi
ayrı), sonra GPU belleği (wgpu sınırları, `cpu_frame`'in bırakılması,
DX12 ile Vulkan aynı donanımda), Parley tekilleştirmesi, DOM ve
öznitelik sıkıştırması, Stylo'nun stil paylaşımının ölçülmesi ve CI
bellek bütçesi; hedefler ölçümden sonra kesinleşiyor. Raporun bir ara
sürümündeki "Windows'ta D3D11 arka ucu" önerisi geçersiz: wgpu-hal 29'un
arka uçları DX12, Vulkan, GLES ve Metal (D3D11 wgpu'dan çıkarıldı);
raporun son hali de bunu söylüyor.

Altıncı PR: pano (dördüncü adımın ikinci yarısının ilk parçası).

| Konu | Not |
|---|---|
| Model | Pano bir G/Ç (karar 5): çekirdek ona erişmez. Metin alanında Control+C ve Control+X tuşun varsayılan işi olarak bir istek bırakıyor (`ClipboardRequest::Write`, seçili metin; kes ayrıca seçimi siliyor ve bir `input` olayı); Control+V okuma istiyor (`ClipboardRequest::Read`). İsteği `erk` karşılıyor: yazıyor, ya da okuyup `Engine::paste` ile seçimin yerine yazdırıyor (yazmayla aynı yol: `input`'ta satır sonları atılıyor). Şifre hiçbir zaman kopyalanmıyor ya da kesilmiyor, tarayıcılar gibi. Tür `messages.rs`'te düz veri; yüzey muhafızının listesi aynı PR'da |
| Host'un panosu | Rust'ta `Clipboard` trait'i ve `App::set_clipboard`; C-ABI'de `erk_app_set_clipboard` (ABI 12, ekleme ama yeni bir sahiplik yolu): `read` metni ödünç veriyor, Erk hemen kopyalıyor; `destroy` başka pano kurulunca ya da uygulama yok edilince bir kez. Kurulmadan uygulamanın kendi panosu: uygulama içinde kopyalayıp yapıştırıyor, testler de onunla |
| Sonraki | Pencere kipinde sistem panosu: yeni bir bağımlılık (`arboard` ya da eşdeğeri), lisans ve boyut bütçesi denetimiyle ayrı PR (yedinci PR) |
| Fuzz | Yorumlayıcının tuşlarına Shift ve Control, harflere `c`, `x`, `v` girdi: seçim, kopyala, kes ve yapıştır kâhinle her karede |
| Mutasyonlar | 12 mutasyondan 11'i yakalandı, biri ölü koddu ve silindi (yapıştırmada imlecin odakla süzülmesi: imleç odakla gidip geliyor); "pano için okuma yeter" mutasyonu ilk turda derlenmemişti, derlenince yakalandı |

Yedinci PR: pencerede sistem panosu (dördüncü adımın ikinci yarısının ikinci parçası).

| Konu | Not |
|---|---|
| Bağımlılık | `arboard` 3.7.0 (1Password; MIT OR Apache-2.0), `default-features = false`: görüntü desteği yok (`image` ve onun çözücüleri gelmiyor), Wayland'ın `wl-clipboard-rs`'i yok. Yalnızca dört yeni paket: `arboard`, `clipboard-win`, `error-code`, `objc2-app-kit`; `x11rb`, `objc2` ve `windows-sys` zaten winit'le vardı. Reddedilen: `copypasta` (bakımı daha zayıf, Windows tarafı aynı `clipboard-win`), kendi yazdığımız platform kodu (üç işletim sistemi, X11'de sahiplik iş parçacığı; `unsafe` gerekirdi ve `erk` `unsafe` istisna listesinde değil) |
| Lisans | `clipboard-win` ve `error-code` BSL-1.0 (Boost). MIT'ten serbest: bildirim yalnızca kaynakla gider, ikili dağıtım yükümlülük getirmez. `deny.toml`'a gerekçesiyle eklendi; GPL ailesinden değil, `check-license-config.sh` geçiyor |
| Model | Pano yine host'un (karar 5): `erk` çekirdeğin dışında. Pencere açılırken host bir pano kurmadıysa sistem panosu kuruluyor (`window_clipboard`); kurulamazsa (Linux'ta görüntü sunucusu yok) bir uyarı ve uygulamanın kendi panosu. Host'un panosu her zaman önce gelir; sistem panosu o durumda hiç açılmıyor. Pano pencere boyunca tutuluyor: X11'de kopyalanan metni sahibi canlıyken sunuluyor |
| Wayland | `wayland-data-control` özelliği açılmadı: yeni bir bağımlılık ağacı (`wl-clipboard-rs`) ve winit'in Wayland'ı zaten XWayland'la birlikte çalışıyor. Yerel Wayland panosu M5.8 dışında; ihtiyaç doğarsa açık soru |
| Test | Karar yolunun üçü birim testli (host'unki kalır ve sistemin panosu hiç açılmaz; sistemin panosu kurulur; yoksa uyarı ve kendi panosu). Gerçek sistem panosu yalnızca Windows'ta deneniyor (Linux koşucularında görüntü sunucusu yok); test öncesindeki metni geri koyuyor. Pencerenin `window_clipboard`'ı çağırması pencere açmadan denenemiyor: tek satırlık bağlantı |
| Mutasyonlar | 6 mutasyonun 6'sı yakalandı (host'un panosunu ezmek, `set_clipboard`'ın işaretlememesi, sistem panosunun kurulmaması, uyarının düşmesi, okuma ve yazmanın boşa gitmesi) |

Yedinci PR'ın düzeltmesi: meşgul pano.

| Konu | Not |
|---|---|
| Bulgu | Windows'ta gerçek pano testi yerelde 12 çalıştırmanın 5'inde düştü: okuma `ClipboardOccupied` ile boş döndü. Panoyu tutanlar `GetOpenClipboardWindow` ile bulundu: `msrdc` (Uzak Masaüstü istemcisi panoyu karşı tarafa aktarırken) ve `explorer` (pano geçmişi). Yeni kopyalanan metni okumak için panoyu açıyorlar; o an yapılan bir yapıştırma hiçbir şey bulmazdı. Gerçek kullanıcıların da yaşayacağı bir durum, yalnızca test sorunu değil |
| Düzeltme | Pano meşgulse okuma ve yazma 5 ms arayla 20 kez deneniyor (en çok ~95 ms, kullanıcının bastığı bir tuş için bir kez). Yalnızca `ClipboardOccupied` yeniden deneniyor; boş pano denenmiyor. Saniyelerce tutan bir program beklenmiyor: UI iş parçacığı donmasın; o durumda yapıştırma boş kalıyor. Uzak Masaüstü'nde tutma 2 saniyeyi aştı |
| Test | Yeniden denemenin üç yolu birim testli. Gerçek pano testi, okuma boş döner ve pano hâlâ başkasındaysa bunu yazıp denetlemeden çıkıyor (CI koşucusunda pano izleyicisi yok); okuma kodu bozulmuşsa pano boşta olduğu için yine kırılıyor |
| Mutasyonlar | 3 mutasyonun 3'ü yakalandı (hiç denememek, her hatayı denemek, sınırsız denemek). Okumanın yeniden denemeyi kullanmaması birim testle yakalanmıyor: sahte bir arka uç gerekirdi, tek satırlık bağlantı |

Beşinci adımın (IME ve imlecin dikdörtgeni) yürütmesi üç PR'a bölündü:
imlecin dikdörtgeni; kompozisyon (ön düzenleme ve onay girdi türleri,
altı çizili kompozisyon, Türkçe ve CJK); `break-spaces`, `tab-size`,
`size`, `cols`, `rows`. Gerekçe: üçü ayrı alt sistemlere dokunuyor
(boyama ve dönüşüm; girdi ve C-ABI; stil ve yerleşim), ve kompozisyonun
aday penceresi dikdörtgen olmadan yanlış yerde açılır.

Sekizinci PR: imlecin dikdörtgeni.

| Konu | Not |
|---|---|
| Model | Dikdörtgen build'de hesaplanıyor: alanın dönüşümleri, isabet bölgesinin yapıldığı matristen (`within`'in sonuncusu: alanın kendi çerçevesi hep o matrisle ekleniyor). İmlecin yeri yanıp sönmeden ayrıldı (`caret_line`): sönükken de dikdörtgen var. Sayfada son karenin değeri tutuluyor; sorgu kare hazırlamıyor |
| Bulunan hata | İmleç ve seçim display list'in sonuna, dönüşümlerin dışında ekleniyordu: dönen ya da kaydırılan bir alanda yanlış yerde çiziliyorlardı. Artık alanın dönüşümünün içinde (`PushTransform` ile, dönüşüm yoksa eskisi gibi). Planın "dönen bir alanda da doğru yerde" maddesi bu |
| Sınır | İmleç ve seçim alanı kırpan kutularla kesilmiyor: bir kırpma kabının dışına kaydırılmış alanın imleci kabın üstüne çiziliyor. Önceden de böyleydi; kırpmayı dönüşümle birlikte yeniden kurmak raster'ın kırpma ve dönüşüm sırasına bağlı, ayrı iş |
| C-ABI | Planın adı `erk_caret_rect`'ti; uygulama düzeyindeki diğer sorgular gibi `erk_app_caret_rect` oldu (ABI 13). Birim CSS pikseli: cihaz pikseli host'un verdiği ölçekle çarpım, iki alan taşımak gereksiz. Planın "ve olay" kısmı alınmadı: dikdörtgen yalnızca bir karede değişir, kareyi host'un `tick`'i hazırlar; host her `tick`'ten sonra sorar (Erk'in penceresi de böyle yapıyor) |
| Pencere | Her turdan sonra dikdörtgen değiştiyse winit'in `set_ime_cursor_area`'sı (mantıksal piksel: motorun ölçeği pencereninki). IME'yi açan `set_ime_allowed` kompozisyon PR'ında: o olmadan Windows'ta aday penceresi zaten açılmaz |
| Mutasyonlar | 10 mutasyonun 9'u yakalandı: dönüşümün dışında boyamak, dikdörtgenin dönüşümü yok sayması, yanıp sönmesi, sınırlayıcı kutunun genişliği koruması, dikdörtgenin saklanmaması, en dıştaki matris (test alanı bu yüzden bir kırpma kabına kondu), pencerenin koordinatları karıştırması, uygulamanın ve C-ABI'nin dikdörtgeni kaybetmesi. Kaçan "ilk isabet bölgesi" ölü bir ayrımdı: bir düğümün bölgelerinin hepsi kendi dönüşümünde, `.rev()` silindi |

Dokuzuncu PR: IME kompozisyonu.

| Konu | Not |
|---|---|
| Model | Kompozisyon belgenin yan tablosunda (`erk-dom`: `Composition { at, text, caret }`, bir anda tek alan), değerin dışında. Alanın gösterdiği metin değere kompozisyonu ekliyor (yerleşimde `shown`); değişiklik günlüğü onu değerle birlikte karşılaştırıyor, böylece alan yeniden şekilleniyor ve kâhin her karede aynı şeyi görüyor. Sayfada yalnızca kurallar: başlarken seçimi silmek, bitirmek, onaylamak. Reddedilen: kompozisyonu sayfada tutup yerleşime ayrı parametre geçmek; artımlı ağaç ve kâhin ikisini de taşımak zorunda kalırdı |
| Gösterilen metindeki yerler | Değerdeki bir bayt ile alanın gösterdiği metindeki yeri ayrı (`shown_at`, `shown_caret`): şifrenin noktaları ve kompozisyonun kendisi. İmleç kompozisyonun kendi imlecinde, IME penceresi (imlecin dikdörtgeni) kompozisyonun başında (karar 6). Bir basış gösterilen yeri değere geri çeviriyor (kompozisyonun ardı onun uzunluğu kadar geri, içi başına) |
| Tuşlar | Kompozisyon sürerken tuşlar düzenlemiyor (tarayıcılar gibi). winit, IME'nin işlediği tuşları `Key::Named(Process)` olarak veriyor (`keyboard_layout.rs`), bizde `Key::Other`: yine de olay olarak host'a gidiyor |
| Pencere | `set_ime_allowed` yalnızca odak kompozisyon alan bir alandayken (şifre değil); IME olayları girdiye çevriliyor, `Ime::Disabled` kompozisyonu bitiriyor. winit'in ön düzenleme imleci bir aralık: başı alınıyor |
| C-ABI | ABI 14: iki girdi türü ve `ErkInput.caret`. Sona eklenen alan `struct_size` ile: alanı olmayan yapıda imleç metnin sonunda (ABI kuralı, sonradan eklenen alanlar sıfırsa da anlamlı olmalı; burada sıfır başı demek, varsayılan sonu seçildi) |
| Fuzz | Yorumlayıcının tuş işleminde değiştirici baytının boş iki biti ön düzenleme ya da onay seçiyor; metinler kana, Türkçe, satır sonu, birleşen işaret, boş. İşlem numaraları kaydırılmadı: kayıtlı girdilerin anlamı korunuyor |
| Sonraya kalan | Host'a kompozisyon olayları (`compositionstart`/`update`/`end`) yok; ihtiyaç doğarsa `EventKind`'a. Gerçek bir IME (Windows'ta Microsoft Japonca/Çince) ile elle deneme kabulde; CI'da gerçek IME yok |
| Mutasyonlar | 21 mutasyonun 20'si yakalandı: tuşların kompozisyonda düzenlemesi, seçimin kalması, satırın satır sonu alması, şifrenin kompozisyon alması, odağın ve basışın onu bitirmemesi, alt çizginin düşmesi, IME penceresinin imleçte kalması, imlecin hep sonda olması, basışın değere çevrilmemesi, onayın yazılmaması, günlüğün kompozisyonu görmemesi, yerleşimin onu göstermemesi, yer tutucunun kalması, silinen alanın ve başka alanın kompozisyonu, winit imlecinin sonunun alınması, `Ime::Disabled`'ın yok sayılması, uygulamanın ve C-ABI'nin onayı kaybetmesi. Kaçan, `shown_at`'ın kompozisyon dalıydı: ölü kod (`shown_at` yalnızca kompozisyon yokken çağrılıyor), silindi |

Onuncu PR: alanın boyu (`size`, `cols`, `rows`); M5.8'in son PR'ı.

| Konu | Not |
|---|---|
| Genişlik | `input`'un `size`'ı ve `textarea`'nın `cols`'u sunumsal ipucu: `Nch` genişlik (HTML §15.5.15, §15.5.16; varsayılan 20 UA'da). Değer HTML'in negatif olmayan tamsayı kurallarıyla okunuyor, sıfırdan büyük değilse varsayılan kalıyor. Chrome karakteri yazı tipinin ortalama genişliğiyle ölçüyor ve `textarea`'ya kaydırma çubuğunun genişliğini ekliyor; Erk `ch` (sıfırın genişliği) kullanıyor, katmanlı kaydırma çubuğu yer kaplamıyor |
| Yükseklik | `rows` yerleşimde: alanın yüksekliği `auto` ise içerik yüksekliği `rows` × satır yüksekliği (varsayılan 2), içerikten bağımsız; sayfanın kendi `height`'ı kazanıyor. Stilde `lh` ile denendi, reddedildi: Stylo'nun servo kipi `line-height: normal` için satır yüksekliğini 0 veriyor (`device/servo.rs`, "TODO"), varsayılan `textarea` çöktü (altın görüntüde görüldü). Satır yüksekliği Erk'in metin yerleşiminin kendi hesabı (`normal` gömülü yazı tipinin ölçüleriyle). UA'daki sabit `height: 2.8em` kalktı: altın görüntüde varsayılan `textarea` artık tam iki satır (yaklaşık 1 piksel kısa); görüntü bu PR'da yenilendi |
| Bulunan hata | Sunumsal ipucu veren bir öznitelik (`bgcolor`, `align`, `<img width>`) sonradan değişince öğe yeniden stillenmiyordu: geçersiz kılma yalnızca seçicilerin okuduğu özniteliklere bakıyordu. Artık ipucu özniteliği değişen öğe kendisi yeniden stilleniyor (`RESTYLE_SELF`); `rows` yerleşimin okuduğu öznitelikler listesinde |
| `tab-size`, `break-spaces` | M5.8'den çıkarıldı. Parley 0.11'de sekme durağı yok (sekmeyi tanıyor ama genişliği hesaplanmıyor) ve satır sonundaki korunmuş boşluklar hep taşıyor (`break-spaces` bunların sarılmasını ister). Erk'te taklit etmek çok geçişli bir yerleşim (sekmeleri genişliği satırdaki yerine bağlı satır içi kutulara çevirip yeniden kırmak) ve şekillendirme önbelleğine dokunmak demek; doğru yer Parley (katkı ya da bunları getiren sürümüne yükseltme). Arayüz içeriğinde ikisi de seyrek (kod düzenleyicileri dışında). Bugün `break-spaces` `pre-wrap` gibi, sekme bir boşluk genişliğinde |
| Mutasyonlar | 11 mutasyonun 11'i yakalandı: ipucunun düşmesi, onay kutusuna da boyut, sıfırın ve `+` işaretinin okunuşu, `bgcolor` ve `cols`'un ipucu sayılmaması, yeniden stillendirmenin düşmesi, varsayılanın bir satır olması, yüksekliğin karşılaştırılmaması ve ölçülmemesi, `rows`'un yerleşim öznitelikleri listesinde olmaması. Onay kutusu mutasyonu ilk turda kaçtı: test `width: auto`'yu `min-width: auto` satırında da buluyordu, satır tam eşleşmeyle aranıyor |

### M5.9

Birinci PR: `<details>`/`<summary>`.

| Konu | Not |
|---|---|
| Gizleme | Kapalı bir `details`'in ilk özeti dışındaki çocuklarının kutusu yok (yerleşim çocukları kurarken atlıyor): CSS ile çıplak metin seçilemiyor, tarayıcılar bunu gölge ağaçtaki bir yuvayla yapıyor. Stilleri var, kutuları yok: odak sırası (`focusable`) da kapalı bir `details`'in gizlediğine bakıyor. `open` yerleşimin okuduğu öznitelikler listesinde: değişince `details`'in çocukları yeniden kuruluyor |
| `:open` | Öğe durumu olarak (`ElementState::OPEN`): Erk durumları her karede belgeden hesaplıyor, `open` özniteliği olan `details` ve `dialog` için bayrak; değişince Stylo'nun durum geçersiz kılması seçicileri yeniden eşleştiriyor |
| İşaret | Erk liste işaretlerini (`::marker`) hiç çizmiyordu, gömülü yazı tiplerinde üçgen yok (yalnızca •). Özetin satır içi içeriğinin başına Erk düğümsüz bir em boşluğu yazıyor (tarayıcıların "▸ " işareti kadar), paragraf bunu biliyor (`Paragraph::marker`) ve display üçgeni onun üstüne çiziyor: yeni bir display öğesi değil, tek kenarı renkli, iç kutusu olmayan bir kenarlık (CSS'teki kenarlık üçgeni; Erk'in kenarlığı renkli kenarları yamuk dolduruyor). Kapalıyken sağa, açıkken aşağı; büyük harfin ortasına; yalnızca `disclosure-open`/`disclosure-closed` ve `inside`. Reddedilen: üçgen glifli bir yazı tipi gömmek (indirme ve ikili boyutu), yeni bir yol öğesi (raster, özet ve kırpma için bir tür daha) |
| Davranış | Tıklamanın varsayılan işi motorda bir yöntem (`click_default`): `erk` bir tıklamayı abonelere dağıtıp iptal edilmediyse çağırıyor. Özete ya da içine basış (özetin içindeki bir bağlantı ya da kontrol değilse) `details`'i açıp kapatıyor; aynı `name`'li açık başka `details` kapanıyor; her biri için kabarcıklanmayan bir `toggle` (`EventKind::Toggle`, C: `ERK_EVENT_TOGGLE`, ABI 15). Özet odak alabiliyor; odaktayken Enter ve Space düğmedeki gibi bir tıklama |
| Sınırlar | Host `open`'ı kendisi koyarsa `toggle` yok ve grubun öbürleri kapanmıyor (HTML ikisini de istiyor; host kendi değişikliğini biliyor). Özeti olmayan bir `details` kendi başlığını ("Details") göstermiyor. Sağdan sola yazıda kapalı üçgen hâlâ sağa bakıyor |
| Chrome | Chrome 156'ya yükselmiş: kural gereği bütün sayfalar yeniden yakalandı (ayrı commit); eski sayfaların görüntüleri ve geometrileri bayt bayt aynı. Yeni `details` sayfası %84,10. İşaret Chrome'a göre ölçüldü: üçgen kapalıyken 0,5em × 0,63em, açıkken tersi, ortası taban çizgisinin 0,36em üstünde; işaret boşluğu 1,06em (Erk'te en boşluğu ve rakam boşluğu, 1,072em); bununla skor %79,28'den %84,10'a çıktı. Chrome kapalı bir `details`'in içeriğine görünmez kutular ve satırlar veriyor, Erk kutu vermiyor: testin bilinen farklar listesinde gerekçesiyle (kutular için liste bu PR'da, metindekinin eşi: iki yönlü) |
| Mutasyonlar | 15 mutasyonun 15'i yakalandı: kapalının her şeyi göstermesi, `:open`'ın düşmesi, işaret boşluğunun ve `inside` denetiminin düşmesi, yönün ters çizilmesi, özetin odak almaması ve gizlinin alması, özetteki bağlantının açıp kapatması, grubun ve Enter'ın düşmesi, `open`'ın yerleşim özniteliği olmaması, iptal edilen tıklamanın açması, `toggle`'ın kabarcıklanması, C-ABI'nin olayı kaybetmesi, yalnızca tıklananın olayı. İki mutasyon ilk turda kaçtı: `open`'ı izlememek (testteki açılış özetin stilini de değiştiriyordu: özetsiz bir `details`'le test eklendi) ve kabarcıklanma (kök aboneliği belge düğümündeydi, yol `html`'de bitiyor: `body`'ye taşındı) |

İkinci PR: üst katman ve `popover`.

| Konu | Not |
|---|---|
| Üst katman | Belgenin bir listesi (`Document::top_layer`, sırayla; son eklenen en üstte), çünkü stil (`:popover-open`), yerleşim ve çizim onu öznitelikler gibi okuyor. Bileşimdeki (`Composition`) gibi DOM'da duruyor. Bir öğe ya da atası belgeden ayrılınca (taşıma da) listeden çıkıyor: HTML kaldırılan popover'ı geri gelse de kapatıyor |
| Günlük | Düğümün durumuna üst katmandaki yeri eklendi (`State.layer`); değişince `Changes.layers`. Yer, sıra da değişebildiği için bir konum: üst katmana dokunan her yol listedeki herkese dokunuyor (`touch_top_layer`). Yerleşim bunu derin dokunuş sayıyor: öğenin içerdiği blok değişiyor |
| Stil | Stylo servo kipinde `:popover-open`, `:modal`, `::backdrop` ve `ElementState::POPOVER_OPEN` var; Erk üst katmandaki ve `popover` özniteliği olan öğeye bayrağı koyuyor. UA kuralları Chrome'unkiler (`position: fixed; inset: 0; width/height: fit-content; margin: auto; border: solid; padding: 0.25em; overflow: auto`), Canvas/CanvasText yerine beyaz/siyah. Kapalı popover `display: none` |
| Yerleşim | Üst katmandaki öğenin içerdiği blok her zaman görüntü alanı (`fixed_container`; kaydırma da aynı işlevi kullanıyor). `fit-content` stylo_taffy'den Taffy'ye geçiyor; `inset: 0` ve `margin: auto` ile ortalanıyor (referans sayfada kutular Chrome'la eşit) |
| Hata | `display: none` olan mutlak ya da sabit konumlu bir öğe sıfır boyutlu bir kutu alıyordu (kutu sorgusu `None` yerine sıfır kutu veriyordu). Kapalı popover bunu ortaya çıkardı: iki toplama yerinde de (bloklar arası ve satır içi) atlanıyor; testi `an_out_of_flow_element_with_display_none_generates_no_box` |
| Çizim | Kökün yığın bağlamından sonra üst katmandaki her öğe kendi yığın bağlamı olarak, sırayla; `add_box` onları sayfanın içinde atlıyor. Atalarının saydamlığı, dönüşümü ve kırpması uygulanmıyor. İsabet bölgeleri çizim sırasında olduğundan popover tıklamayı da üstte alıyor |
| Olaylar | `beforetoggle` (`EventKind::BeforeToggle` = 10, C: `ERK_EVENT_BEFORETOGGLE`, ABI 16), sonra `toggle`; ikisi de kabarcıklanmıyor. Açılış iptal edilebiliyor, kapanış edilemiyor ve abonelik popover'ı hâlâ açık görüyor. Bunun için değişiklik olaydan sonra yapılmalı: sayfa adımları bir plan olarak tutuyor (`Ask`, `Hide`, `Add`), soran adım olayını verip bekliyor, motorun yeni `follow(event, prevented)` yöntemi planı sürdürüyor. `click_default` bu yöntemin içine girdi: `erk` her olayı dağıttıktan sonra `follow`'u çağırıyor ve gelen olayları aynı yoldan, her biri bir sonrakinden önce dağıtıyor. Reddedilen: değişikliği hemen yapıp olayları sonra vermek (abonelik kapanmış popover'ı görürdü, iptal anlamsız kalırdı) |
| Düğmeler | `popovertarget`'lı bir `button` ya da düğme `input`'u (devre dışı değil, bir formun gönder düğmesi değil); `popovertargetaction` `toggle`, `show`, `hide`. Tıklamanın varsayılan işi: özetteki gibi önce `interactive` olana bakılıyor |
| Kapatma | `auto` popover açılınca ataları dışındaki `auto`'lar kapanıyor; ata, belgede ya da açan düğme üzerinden en yakın açık `auto` popover, ikisinden yığında üstte olanı. Dışarıya basış (birincil düğme basıldığı ve kalktığı yerde aynı popover'daysa ya da hiçbirinde değilse) onun üstündekileri kapatıyor, tıklamadan önce. Escape (tuşun varsayılan işi) en üstteki `auto`'yu kapatıyor. `manual` yalnızca düğmesiyle; HTML'in bilmediği değerler `manual`, `hint` şimdilik `auto` |
| Odak | Escape ya da düğme bir popover'ı kapatınca odak içindeyse açılmadan önceki yerine dönüyor (hâlâ odaklanabiliyorsa); dışarıya basışta gidiyor |
| Host | Host popover'ı taşır, siler ya da `popover` durumunu değiştirirse olaysız kapanıyor (`details`'in `open`'ı gibi: host kendi değişikliğini biliyor). Host'un popover'ı kendisi açıp kapatması üçüncü PR'da `<dialog>`'un C-ABI'siyle |
| Referans | Chrome açık bir popover'ı betiksiz gösteremiyor. Sayfa `<meta name="erk-press" content="id …">` ile hangi öğelere sırayla basılacağını söylüyor: yakalama aracı Chrome'da sayfaya `click()` betiği ekliyor (sayfanın kendisinde betik yok), Erk'in render_html ailesi aynı tıklamaları DOM'un `click()`'i gibi uyguluyor (`Page::press_from_meta`), kutu sorgusu testi motoru bir host gibi sürüyor (`follow`). Diyalog ve `select` listesi de bunu kullanacak |
| Sınırlar | Host açıp kapatamıyor (üçüncü PR). `display: none` bir atanın ya da kapalı `details`'in içindeki popover görünmüyor (Chrome gösteriyor). Tab düğmeden popover'a atlamıyor, belge sırasında. Konumu `static`/`relative` olan üst katman öğesi `absolute` yapılmıyor. Erk düğme çizmiyor (M5.10): testlerde ve referans sayfada düğmeler yazar stiliyle |
| Chrome | Chrome 156. Yeni `popover` sayfası %87,32; 16 kutu ve 14 metin satırı Chrome'la 1 piksel içinde. Fark kenar yumuşatma. Sayfanın düz renkleri ilk yakalamada birbirine toleranstan yakındı (`the_tolerance_cannot_hide_a_missing_background` yakaladı); renkler koyulaştırılıp yeniden yakalandı |
| Mutasyonlar | 27 mutasyonun 27'si yakalandı: içerilen bloğun görüntü alanı olmaması, popover'ın atasının içinde de çizilmesi, üst katmanın hiç ya da ters sırayla çizilmemesi, `:popover-open`'ın düşmesi, günlüğün yeri kaydetmemesi, derin dokunuşun ve yeniden yerleşimin düşmesi, içeriden dışarı sürüklemenin kapatması, düğmenin kendi popover'ında sayılmaması, Escape'in, iptalin, odağın geri dönüşünün ve düğme üzerinden atanın düşmesi, `auto`'nun ötekileri kapatmaması, gönder ve devre dışı düğmelerin açması, üsttekilerin önce kapanmaması, tür değişince açık kalması, taşımanın günlüğe girmemesi, bilinmeyen değerin `auto` sayılması, `display: none`'ın iki toplama yerinde kutu alması, taşınanın listede kalması, `beforetoggle`'ın kabarcıklanması, C-ABI'nin onu kaybetmesi, referans sayfanın basılmaması. İlk turda beşi kaçtı ve testleri eklendi ya da düzeltildi: ikinci çizim (çizilen metin sayısı), sürükleme (içeride başlayan basış), ötekileri kapatma (klavyeyle açılış: fareyle açılışta dışarıya basış onları zaten kapatıyor), taşımanın kaydı (taşıma öğeye zaten dokunan bir öznitelik değişikliğiyle aynı karedeydi: ayrı kareye alındı) ve satır içi `display: none` (test o yoldan geçmiyordu: satır içi bir öğenin içine alındı). Bir mutasyon derlenmedi, başka bir yazımla yakalandı |
| WPT | İki reftest FAIL'den PASS'e geçti, CI yakaladı ve beklentiye yazıldı: `overlay-button-appearance` (betiğin sonunda popover kapalı; UA kuralı kapalı popover'ı gizliyor, Chrome'daki gibi) ve `overlay-transition-out-rendering`. İkincisi tesadüfen geçiyor: Chrome'da yeşil, `overlay` geçişi sürdüğü için üst katmanda kalıyor; Erk betik çalıştırmadığından iki popover da kapalı, ama yazar kuralıyla `display: block` ve UA kuralıyla görüntü alanını kaplayan `fixed`, belgede sonra gelen yeşil üstte. `overlay` geçişi M5.12'nin geçişleriyle gelince doğru nedenle geçecek |

Üçüncü PR: `<dialog>`, host'un diyalogları ve popover'ları açıp kapatması.

| Konu | Not |
|---|---|
| Belge | Üst katmandaki bir öğe modal olarak işaretlenebiliyor (`add_to_top_layer(id, modal)`, `is_modal`); günlükteki yer de işareti taşıyor (`(konum, modal)`): aynı yere modal olarak geri dönen bir öğe de değişiklik |
| Stil | `:modal` (`ElementState::MODAL`); modal diyalog `:popover-open` eşleşmiyor. UA kuralları Chrome'unkiler: kapalı `dialog` `display: none`; açık olan `position: absolute; inset-inline: 0; fit-content; margin: auto`, sınır ve 1em dolgu; modal olan `fixed`, `inset-block: 0`, en fazla görüntü alanı eksi 6px+2em. `::backdrop` Stylo'da isteğe bağlı (lazy) bir sözde öğe: her modal diyalog için her karede diyalogun stilinden hesaplanıyor (`Styles::backdrop`), tam stil ve artımlı stil aynı yoldan |
| Perde | Üst katmanın çiziminde modal diyalogun hemen altına görüntü alanını kaplayan bir kutu: yalnızca arka plan ve gölge (`box_decoration`), kendi kaydırma kapsamında. Reddedilen: perdeye yerleşimde bir kutu vermek (Erk'te sözde öğe kutusu yok; perde her zaman görüntü alanı) |
| Etkisizlik | En üstteki modal diyalog dışındakiler (ve üst katmanda ondan sonra gelenler dışındakiler) etkisiz: isabet testi onlara düşen basışı diyaloga veriyor (perdeye basış diyalogun, tarayıcılardaki gibi), odaklanamıyorlar, Tab diyalogun içinde dönüyor. Perde `display: none` olsa da sayfa etkisiz |
| Açma | Host `show_dialog`/`show_modal_dialog` (DOM'un `show()`/`showModal()`'ı): `open` özniteliği, modal ise üst katman. Odak HTML'in diyalog odaklama adımlarıyla: diyalogun kendisi `autofocus`'luysa o, yoksa içindeki `autofocus`'lu ilk odaklanabilir öğe, yoksa Tab'ın uğrayacağı ilk öğe, yoksa diyalog. Diyalog az önce gizliydi: içindekilerin son karede stili yok, gizli stil almamış olan gösteriliyor sayılıyor. Başka biçimde açık olan, açık popover ya da belge dışındaki (modal) reddediliyor (`InvalidArgument`) |
| Kapama | Host `close_dialog(değer)` (DOM'un `close()`'u): `open` gidiyor, üst katmandan çıkıyor, değer verildiyse dönüş değeri oluyor (`dialog_return_value`). Modal olan ya da odağı içinde olan, odağı açılmadan öncekine geri veriyor. Escape: en üstteki `auto` popover ya da modal diyalog (hangisi üstteyse; `closedby=none` dinlemiyor) önce iptal edilebilir `cancel`, sonra kapanış ve `close`; popover'ların planıyla aynı yol (`Step::Cancel`, `after_cancel`) |
| Host olayları | Host'un yaptığı hiçbir olay doğurmuyor (`details`'in `open`'ı gibi); taşıdığı odak odak olayı göndermiyor. Odak, kullanıcının son girdisi işaretçi değilse görünür (`:focus-visible`): tarayıcılar betiğin taşıdığı odağı böyle gösteriyor; Chrome referans sayfasında açılışta düğmeye halka çizdi |
| Host popover | `show_popover`/`hide_popover` (C: `erk_popover_show`/`erk_popover_hide`): olaysız; `auto` olan ataları dışındaki `auto`'ları kapatıyor, gizlenen `auto` üstündekileri de. Böylece ikinci PR'ın "host açıp kapatamıyor" sınırı kalktı |
| C-ABI | `erk_dialog_show`, `erk_dialog_show_modal`, `erk_dialog_close` (boş işaretçi değeri korur), `erk_dialog_return_value`, `erk_popover_show`, `erk_popover_hide`; `ERK_EVENT_CANCEL` (11), `ERK_EVENT_CLOSE` (12); ABI 17 |
| Günlük hatası | Fuzz yorumlayıcısının 3000 betiklik yerel bir turu iki eski açık buldu (CI'daki 200 betik ve fuzz job'ları bulmamıştı; yeni sözlük rastgele yolları değiştirince ortaya çıktı). Son karede belgede olan bir düğüm aynı kare içinde belge dışındaki bir ebeveyne taşınıp geri gelince günlük onu yeni sayıyor, aradaki değişikliğini kaçırıyordu: çıkarken alt ağacına dokunuluyor (`Journal::leaving`), geri gelince ilk dokunuşta belgedeyse son kareyle karşılaştırılıyor (`Slot.in_document`; yalnızca `!created` yetmedi: belge dışındayken dokunulan bir düğüm de eski sayılıyordu). İlk betik `FOUND`'a eklendi; düzeltmeden sonra iki tohumla 3000 ve 10 000 betik temiz |
| Referans | Basış düzeni `show-modal:id` belirteci aldı: Chrome'da `showModal()`, Erk'te host'un aynı çağrısı. Yeni `dialog` sayfası %93,80; 11 kutu ve 9 metin satırı Chrome'la 1 piksel içinde. Erk odak halkası çizmediğinden sayfa `:focus-visible { outline: none }` diyor |
| Chrome | Makinede Chrome 157'ye geçilmiş: bütün sayfalar yeniden yakalandı (ayrı commit); eskilerin görüntü, geometri ve metin dosyaları bayt bayt aynı |
| Sınırlar | `form method=dialog` (formlarla, M5.10), `closedby=any` (dışarıya basışla kapanma), popover'ın perdesi, perdenin arka plan ve gölge dışındaki özellikleri yok. Modal diyalog `commandfor` gelene kadar yalnızca host'tan açılıyor (dördüncü PR) |
| Mutasyonlar | 28 mutasyonun 28'i ilk turda yakalandı: perdenin çizilmemesi ve hesaplanmaması, `:modal`'ın durumu ve eşleşmesi, basışın diyaloga yönelmemesi, etkisizin odaklanması, sonra açılan popover'ın etkisiz sayılması, `cancel`'ın iptalinin, `closedby=none`'ın ve Escape'in en üsttekini seçmesinin düşmesi, `close` olayının, odağın geri dönüşünün, dönüş değerinin, odak temsilcisinin ve `autofocus`'un düşmesi, başka biçimde açığın yeniden açılması, `open` kalkınca modalın kalması, günlüğün ve belgenin modal işaretini kaybetmesi, host odağının hiç görünmemesi, host'un açtığı `auto`'nun ötekileri kapatmaması, C-ABI'nin `cancel`'ı kaybetmesi ve boş işaretçiyle değeri silmesi, `cancel`'ın kabarcıklanması, sayfanın çıkışı günlüğe söylememesi, dönen düğümün hep yeni ya da belge dışındayken dokunulanın eski sayılması, referans sayfasının `show-modal` belirtecinin yok sayılması |

Dördüncü PR: `commandfor`/`command`; M5.9'un son PR'ı.

| Konu | Not |
|---|---|
| Model | Bir `button`'ın `commandfor`'u belgedeki bir öğeyi adlandırıyorsa basış (tıklamanın varsayılan işi) önce o öğeye iptal edilebilir bir `command` olayı gönderiyor, yerleşik komut ancak host olayı dağıttıktan sonra ve iptal edilmediyse çalışıyor. Olay popover'ların planında bekliyor (`Step::Command`): popover'ların `beforetoggle`'ı ve diyalogun `cancel`'ı gibi, değişiklik olaydan sonra. Olay kabarcıklanmıyor (`EventKind::Command` = 13, C: `ERK_EVENT_COMMAND`, ABI 18) ve komutu (`Event::command`) ile düğmeyi (`Event::source`) taşıyor; C'de `ErkEvent`'in sonuna `command` ve `source` eklendi |
| Komutlar | `toggle-popover`, `show-popover`, `hide-popover` popover'da: düğme açanı sayılıyor (ataları hesabında) ve dışarıya basışta popover'ın içinde (`command_popover`), yoksa menünün düğmesine basış önce menüyü kapatıp sonra yeniden açardı. `show-modal`, `close`, `request-close` diyalogda; kapanışta dönüş değeri düğmenin `value`'su (yoksa değer korunuyor). `request-close` önce `cancel` (Escape'in yolu, `closedby=none` olsa da), sonra kapanış ve `close`; modal olmayan açık diyalogda da çalışıyor. Anahtar sözcükler büyük-küçük harf duyarsız, olay onları HTML'in adıyla taşıyor |
| Özel komut | `--` ile başlayan komut yalnızca olay: yazıldığı gibi host'a gidiyor, başka bir şey yapmıyor. Host'un kendi komutları için (kaydet, yenile) betiksiz bir yol |
| Geçersiz | HTML'in bilmediği ya da komutu olmayan düğme hiçbir şey yapmıyor ve `popovertarget`'ı da kullanılmıyor (`commandfor` bir öğeyi adlandırıyorsa); `popover`'ı olmayan bir öğeye popover komutu, diyalog olmayana diyalog komutu olay da göndermiyor. Olay sırasında hedef belgeden çıkarsa komut çalışmıyor |
| Tür | `type`'ı olmayan ya da bilinmeyen `button` (HTML'in Auto durumu) `commandfor` varsa düz düğme, yoksa gönder düğmesi: formun içindeki `type=submit` ya da `reset` düğmesi komut çalıştırmıyor, formu gönderiyor (M5.10) |
| PR3'ten açık | HTML'in `showModal()`'ı ataları olmayan açık `auto` popover'ları kapatıyor; Erk'inki kapatmıyordu (komutla açılan sayfada görünür olurdu). Komutla açılınca planda her biri `beforetoggle` ve `toggle` ile, host açınca olaysız kapanıyor |
| Referans | Basış düzeninin `show-modal:id` belirteci kalktı: `dialog` sayfası diyalogu bir `commandfor` düğmesiyle açıyor, Chrome'da da Erk'te de düz bir tıklama (yakalama betiği, `press_from_meta` ve kutu sorgusu testindeki özel yol silindi; `press_from_meta` artık her olayı `Page::follow`'dan geçiriyor, motorun `follow`'u da onu çağırıyor). Düğmenin rengi perdenin altında kenarlığın rengine 12'den yakın düştü (`the_tolerance_cannot_hide_a_missing_background` yakaladı): düğme ayrı renk aldı. Sayfa değiştiği için yeniden yakalandı; skor %93,80'den %93,79'a (yeni düğmenin yazısı, gerekçesiyle düşürüldü), 12 kutu ve 10 satır Chrome'la 1 piksel içinde. Yeni `command` sayfası %83,78: diyalog açılıp `close` ile, yeniden açılıp `request-close` ile kapanıyor, menü ve alt menüsü, not açık, ipucu açılıp gizleniyor, özel ve bilinmeyen komut bir şey yapmıyor; 15 kutu ve 14 satır Chrome'la 1 piksel içinde, fark yalnızca kenar yumuşatma |
| Kutu testi | Chrome gizli bir alt ağaçtaki öğeyi (kapalı diyalogun içi) kendi `display`'iyle ve başlangıçta boş bir kutuyla yazıyor: kutusu orada da yok. Bu biçimdeki bir öğe Erk'te de kutusuzsa atlanıyor; Erk ona kutu verirse karşılaştırılıyor. Reddedilen: `KNOWN_BOX_DIFFERENCES`'a yazmak (iki motor da kutu vermiyor, fark değil) |
| Chrome farkı | Chrome 157 `commandfor`'u bir öğeyi adlandıran ama komutu bilinmeyen düğmede `popovertarget`'a düşüyor (ilk yakalamada görüldü); HTML burada duruyor (düğmenin etkinleşme davranışı). Erk HTML'e uyuyor; referans sayfası bu durumu içermiyor |
| Fuzz | Yorumlayıcının sözlüğüne `commandfor`, `command` ve komut değerleri, abonelik türlerine `toggle`, `beforetoggle`, `cancel`, `close`, `command` (geri çağrılar olay sırasında belgeyi değiştirebiliyor) ve komutlu bir sayfa eklendi. Yerelde 3000 betik temiz. Başka bir tohumla 10 000 betik eski bir yerleşim açığı buldu, `main`'de de var: aynı karede belgeye giren bir `img`'ye eklenen çocuk, artımlı yerleşimde ona kutu veriyor (kare 48 × 44, kâhin 0 × 0). Komutlarla ilgisi yok; ayrı bir düzeltme PR'ında |
| Sınırlar | Diyalogun `beforetoggle`/`toggle` olayları, `interestfor` yok. Düğmeler hâlâ yazar stiliyle (M5.10) |
| Mutasyonlar | 27 mutasyonun 27'si yakalandı: `command` olayının gitmemesi, iptalin ve belgeden çıkan hedefin yok sayılması, özel komutun olay göndermemesi, anahtar sözcüğün harf duyarlı okunması, olayın komutu yazıldığı gibi ve kaynaksız taşıması, düğmenin kendi popover'ında sayılmaması, Auto türünün ve formdaki gönder düğmesinin komut çalıştırması, diyaloga popover komutunun olay göndermesi, modal açılışın (komutla ve host'la) popover'ları kapatmaması, `close` ve `request-close`'un düğmenin değerini kaybetmesi, `request-close`'un yalnızca modalda çalışması, komutla açılışın odak olaylarını yutması, `show-modal`'ın modal açmaması, `follow`'un komutu düşürmesi, basış düzeninin yalnızca `beforetoggle`'ı izlemesi, boş Chrome kutusunun atlanmaması, C-ABI'nin komutu, kaynağı ve aboneliği, `erk`'in kaynağı kaybetmesi, `command`'ın kabarcıklanması. İlk turda biri kaçtı: `popovertarget`'ın `commandfor`'a üstün gelmesi yalnızca dışarıya basışta fark ediyor (tıklamada komut yolu zaten önce); açık popover'ı adlandıran böyle bir düğmeye basışın onu kapattığı test edildi |

M5.9'un fuzz'ının bulduğu iki hatanın düzeltme PR'ı. İkisi de `main`'de
vardı; ilki giderilince aynı tohum (`0x0bad_c0de_1234_5678`) ikincisini
buldu. İkisi giderilince o tohumda da varsayılan tohumda da 10 000 betik
temiz.

Birinci hata: `img`'nin çocukları.

| Konu | Not |
|---|---|
| Hata | Host'un bir `img`'ye taşıdığı eleman artımlı karede eski kutusuyla, eski yerinde çiziliyordu; kâhinde kutusu yok. Neden: `img` Taffy'de yaprak (replaced), çocuklarına hiç inmiyor; artımlı yol taşınan elemanın kutusunu son ağaçtan olduğu gibi alıyordu, yerleşimi de önceki kareden kalıyordu. Tam yolda aynı kutu hiç yerleşmediği için sıfırdı. Fuzz'ın bulduğu biçim (`img` aynı karede belgeye giriyor) yalnızca bir örnek: araya kare girse de, blok çocuk (`ul`, `div`) olsa da aynı. Satır içi çocukta görünmüyordu |
| Düzeltme | Replaced eleman, metin alanı gibi, çocuklarına kutu vermiyor (`Builder::build` erken dönüyor): HTML de `img`'nin içeriğini çizmez. Çocukların eski kutuları hiçbir yere bağlanmadığı için ağaçtan düşüyor |
| Test | `what_a_host_moves_into_an_img_has_no_box`: kare arada olsa da olmasa da kâhinle aynı, taşınan listenin kutusu yok, sonraki paragraf baştan yüklenen `<img><p>` belgesindeki yerinde. Bulunan betik `FOUND`'a girmedi: test hatanın genel biçimini daha küçük tutuyor |
| Mutasyonlar | İkisi de yakalandı: düzeltmenin kalkması ve yalnızca artımlı yolda çalışması (tam yol çocuklara yine kutu veriyor, kâhin ayrılıyor) |

İkinci hata: `display: none`'dan çıkan eleman.

| Konu | Not |
|---|---|
| Hata | `display: none` bir alt ağacın içinden (gizli `div`, `hidden`, kapalı popover) görünen bir yere taşınan eleman artımlı karede hiç çizilmiyordu; kâhinde var. Satır içi, blok, düğme fark etmiyor. Fuzz'da kapalı bir popover'ın düğmesi açık bir düğmenin içine taşınıyordu |
| Neden | Başka ebeveyne taşınan eleman `restyle_subtree` ipucu alıyor, ama ipucu yalnızca Stylo verisi olan elemana yazılıyordu. `display: none` altında hiç stillenmemiş elemanın verisi yok: ipucu sessizce düşüyor, stil geçişi ona hiç ulaşmıyor, stili olmayan eleman kutu almıyor |
| Düzeltme | Verisi olmayan taşınmış eleman, yeni bir eleman gibi geçişin ulaşacakları listesine giriyor (`restyle.rs`); Stylo onu ve stilsiz torunlarını ilk kez stilliyor |
| Test | `what_moves_out_of_display_none_is_styled_and_shown`: üç gizleme biçiminde iç içe bir alt ağaç taşınıyor; kare kâhinle aynı, elemanın kutusu var ve torununun sınıf kuralından gelen rengi hesaplanmış |
| Mutasyon | Yakalandı: yeni dalın kalkması |

Satır içindeki blok (CSS 2 §9.2.1.1) düzeltme PR'ı. M5.10'un onay kutusu
PR'ında bulundu, onunla ilgisi yok; `main`'de vardı ve `css-support.md`'de
satırı yoktu.

| Konu | Not |
|---|---|
| Hata | Satır içi bir elemanın içindeki blok düzeyinde eleman satır içi içerik olarak okunuyordu (`inline_tokens` her çocuğa iniyordu): kutusu yoktu, metni ötekilerle aynı satıra yassılaşıyordu. `<span><div>` hiç çizilmiyordu, `<span>a<div>blok</div>b</span>` tek satırda "ablokb" (Chrome üç satır), bağlantıyla sarılmış kart (`<a><div class=kart>`) ve satır içi `label`'daki `display: block` kontrol kayboluyordu |
| Düzeltme | Satır içi eleman blokun çevresinde bölünüyor: `inline_tokens` bir `InlineRun`'a yazıyor; blok düzeyinde bir çocukta açık satır içi elemanlar kapanıyor, o ana kadarki içerik bir `Entry::Inline`, blok bir `Entry::Block` oluyor, elemanlar yeniden açılıyor. Blok böylece satır içlerini tutan blokun çocuğu; öncesi ve sonrası blok çocukların yanındaki metin gibi anonim kutulara giriyor (`close`). Konumu DOM'daki en yakın kutulu ataya göre (`relative_to_dom`: satır içinin kutusu yok). Boyama DOM'u yürüdüğü için değişmedi |
| Kenarlar | `InlineToken::Open` ve `Close` kenarın o parçada olup olmadığını taşıyor: başlangıç kenarı (sol kenar boşluğu, kenarlık, dolgu) ilk parçada, bitiş kenarı son parçada (`box-decoration-break: slice`); arka plan ve üst ve alt kenarlık içeriği olan her parçada. Chrome da öyle çiziyor ve satır içinin arka planını blokun arkasına boyamıyor (referans sayfası). Reddedilen: blokun yerine `Paragraph`'a bir belirteç koyup bölmeyi satırlarda yapmak; paragrafın satırları Parley'in tek düzeni, blok ise Taffy'nin kutusu olmalı, anonim kutular bunu zaten yapıyor |
| Bulunan hata | Satır içi bir elemanın içindeki `display: none` elemanın metni çiziliyordu (`<span>a<b style="display: none">gizli</b>c</span>` "agizlic"): `inline_tokens` stilli her çocuğa iniyor, gizli elemanın metin düğümleri stil sormuyordu. Kutusuz çocuk artık atlanıyor; bölme bunu zorunlu kıldı, yoksa gizli bir blok da bölerdi |
| Aynı kural | Satır içi elemanın içindeki `img` ve metin alanı yalnızca satır içi düzeydeyse atom; `display: block` olanı blok çocukların arasındaki gibi bir blok |
| Artımlılık | Bölme tam ve artımlı yolda aynı koddan geçiyor; satır içinin içindeki bir değişiklik de yolunda onun bloğunu yeniden kuruyor. Yalnızca kenarlardan oluşan (metinsiz) parçaların anonim kutu anahtarı aynı olabiliyor (ilk metin düğümü yok); `keep_unchanged` paragrafı ve çocukları karşılaştırdığı için başka parçanın önbelleği alınmıyor (`parts_of_a_split_inline_element_without_text_are_told_apart`) |
| Testler | Yerleşim: `a_block_inside_an_inline_element_splits_it_into_anonymous_boxes`, `a_block_alone_inside_an_inline_element_gets_its_box`, `a_block_deep_inside_inline_elements_splits_each_of_them` (sonraki parça kalınlığını koruyor), `whitespace_around_a_block_inside_an_inline_element_makes_no_box`, `a_split_inline_element_has_its_start_edge_first_and_its_end_edge_last`, `a_hidden_element_inside_an_inline_element_neither_shows_nor_splits_it`, `a_block_level_control_inside_a_label_gets_its_box`, `a_block_level_image_inside_an_inline_element_is_on_a_line_of_its_own`. Display list: `a_block_inside_an_inline_element_is_painted_on_lines_of_its_own` (görevin ilk iki örneği). Kâhin: `an_inline_element_split_around_a_block_is_built_again_where_it_splits` (metin, bloğun `display`'i, satır içinin `display`'i, ikinci blok, silme) ve kenar parçaları testi; `the_parts_of_a_split_inline_element_are_not_laid_out_again_for_the_block`: aradaki bloğun metni değişince yalnızca o ve onu tutanlar (5 kutu) yerleşiyor, parçalar son karedeki kutularıyla eşleşip yerleşmiyor |
| Fuzz | Yorumlayıcıya bölünen satır içleriyle bir sayfa eklendi (karttaki bağlantı, yalnızca blok tutan kenarlıklı `span`, `display: block` onay kutulu `label`). Sabit tohumlu 200 betik temiz; yerelde ayrı bir tohumla, üç bölünme sayfasından başlayan 3000 betik temiz |
| Referans | `block-in-inline` sayfası (Chrome 157): bağlantıdaki kart, kenarlıklı ve arka planlı bölünen `span`, iç içe üç satır içinde blok, yalnızca blok tutan `span`. %91,26; 9 kutunun 9'u, 14 satırın 14'ü Chrome'la 1 piksel içinde (düzeltmeden önce 0 ve 0); fark kenar yumuşatma. İlk yakalamada `<i>` vardı: Chrome italik yüzle çiziyor, Erk'in gömülü italiği yok; sayfa yerleşimle ilgili olduğundan renkli bir `span` alındı, sayfa yeniden yakalandı. Onay kutusu sayfada yok: Erk'in görünümü #102'yle geliyor |
| WPT | CI yakaladı: 27 reftest FAIL'den PASS'e geçti (`CSS2/normal-flow`'un `block-in-inline-*` testlerinin 18'i, `height-inherit-001`, `width-inherit-001`, `css-position`'da dördü, `css-flexbox`'ta biri, `text-spacing-trim`'de ikisi), biri PASS'ten FAIL'e düştü: `percentage-descendant-of-anonymous-flex-item`. O test tesadüfen geçiyordu: Erk'in `button`'ının UA'da `display`'i yok, satır içi; içindeki blok yassılaştığı için test de referans da boştu. Şimdi testteki yeşil blok 200 × 100 (testin istediği), referansta 200 × 0: satır içi düğmenin `height: 100px`'i uygulanmıyor, bloğun %100'ü otomatik yüksekliğe çözülüyor. Düğmenin `inline-block` olması M5.10'un düğme görünümüyle geliyor; burada eklenmedi, öteki referans sayfalarındaki düğmeleri değiştirirdi. Beklenti gerekçesiyle düşürüldü. Yerel WPT kopyasında `resources/` eksik olduğundan `erk-wpt write` yerelde CI'dan farklı sonuç verirdi: beklentiler CI'nın listesinden elle yazıldı |
| Sınırlar | Göreli konumlu satır içi eleman içindeki bloğu kaydırmıyor; satır içi eleman konumlandırılmış elemanların taşıyan bloğu olmuyor (önceden de) |
| Mutasyonlar | 11 mutasyonun 11'i yakalandı: blokun yeniden satır içi okunması, bloktan sonraki parçanın satır içlerini kaybetmesi, önceki parçanın kapanmaması (sonda kenarlarıyla kapanıyor), başlangıç ve bitiş kenarının her parçaya konması, satır içindeki `display: none`'ın okunması, bölen bloğun ebeveyni blok çocuklu saymaması, blokun önceki içerikten önce gelmesi, blok düzeyindeki `img`'nin atom olması, anonim kutunun eski satırlarını tutması. İlk turda biri kaçtı: bir bloğun bütün anonim kutularının aynı anahtarı paylaşması. Çizimi değiştirmiyor (`keep_unchanged` paragrafı karşılaştırıyor, eşleşmeyen kutu yeniden yerleşiyor), yalnızca artımlılığın işini büyütüyor; yerleşen kutu sayısını sayan test eklendi |

### M5.10

M5.8 ve M5.9 gibi PR'lara bölünür: onay kutusu ve radyo (ilk PR),
düğmenin görünümü ve form gönderimi, `select` ve listesi.

İlk PR: onay kutusu, radyo, `label`, `:checked`, `:disabled`.

| Konu | Not |
|---|---|
| Etkinleşme | HTML'in "legacy-pre-activation" sırası: onay kutusu ve radyo tıklama olayı çıkmadan değişiyor, host'un tıklama callback'i yeni değeri okuyor. Host iptal ederse geri alınıyor (radyonun grubu da), etmezse ardından `input` ve `change`; zaten seçili radyoda hiçbiri. Bekleyen etkinleşme `Page::activation`'da, tıklamanın `follow`'unda (`after_click`) bitiyor. Reddedilen: değişikliği tıklamadan sonra yapmak; daha basit ama host'un callback'i eski değeri okurdu ve iptal tarayıcılardaki gibi çalışmazdı |
| Tıklamanın yolu | Basış, Space (yalnızca onay kutusu ve radyoda; Enter değil) ve basış düzeni artık hep `Page::click`'ten geçiyor. Basış düzeni (`press_from_meta`) önceden tıklamayı atlayıp doğrudan `click_default`'u çağırıyordu: onay kutusu değişmezdi |
| Etiket | `label`'a basış kontrolünü (`for`'un adlandırdığı ya da içindeki ilk etiketlenebilir eleman) önce odaklıyor, sonra ona bir tıklama gönderiyor; Chrome'un sırası. Chrome betikle yapılan basışta odağı görünür gösteriyor (referans sayfası halkayı `outline: none` ile kapatıyor); Erk fareyle basılmış gibi göstermiyor |
| Devre dışı | HTML'in "actually disabled" kuralı DOM'da (`Document::disabled`): öznitelik ya da `disabled` bir `fieldset`, o fieldset'in ilk `legend`'i hariç; `optgroup` ve `option` kendi kurallarıyla. Stil (`:disabled`, `:enabled`), tıklama (devre dışı kontrole ve içine tıklama gitmiyor) ve odak (gitmiyor) aynı kuralı okuyor. Önceden odak yalnızca elemanın kendi özniteliğine bakıyordu |
| Durumlar | `:checked`, `:disabled`, `:enabled` öğe durumlarında (`states`). Onay durumu günlüğe kendi alanıyla giriyor (`State::checked`, `Changes::checked`); host'un ya da tıklamanın değiştirdiği radyonun grubu da önceden not ediliyor (`Document::checked_with`). Yalnızca boyamayı değiştiriyor: yerleşim korunuyor, display list yeniden yapılıyor |
| `appearance` | Stylo Servo kipinde `appearance`'ı yalnızca `layout.unimplemented` tercihi açıkken ayrıştırıyor; tercih stil motoru kurulurken açılıyor. 67 özelliği ayrıştırılır kılıyor (çoğu Erk'in yok saydığı: `contain`, `user-select`, `text-overflow`, maskeler); `zoom` hesaplanmış uzunlukları gerçekten değiştirir. Açıkken WPT'nin 3498 sonucu ve Chrome referansı değişmedi. Reddedilen: `appearance: none`'ı yok saymak; kendi kutusunu çizen sayfanın üstüne Erk'in işaretini koyardı |
| Görünüm | Erk'in kendi görünümü (karar 4), `appearance` `none` değilse: 13 px kutu, Chrome'un kenar boşlukları; işaretli mavi (Chrome'un vurgu rengi), beyaz işaret (`PushTransform` içinde iki kenarlı `Border`) ya da beyaz halka ve nokta; devre dışı gri. Display list'e yeni öğe türü girmedi. Taban çizgisi kenarlık kutusunun altı (Chrome gibi; boş satır içi blok kenar boşluğunun altına oturur): yerli radyolar ilk ölçümde 3 piksel aşağıdaydı. `appearance: none` boyutu ve taban çizgisini sayfaya bırakıyor (doğal boyutu yok, Chrome gibi; aşağıda "Doğal boyut") |
| Doğal boyut | CI'nın WPT'si yakaladı: `stretch-flex-item-checkbox-input` ve `-radio-input` PASS'ten FAIL'e düştü. 13 px UA'da `width` ve `height` olarak duruyordu; esnetme yalnızca `auto` boyutu esnetir, flex öğesi 50 × 13 kaldı (referans 50 × 50). İki test önceden tesadüfen geçiyordu: kutular çizilmiyordu. 13 px artık layout'un verdiği doğal boyut (`CHECK_CONTROL_SIZE`, Taffy yaprağının ölçümü); sayfanın ya da ebeveynin verdiği boyut her eksende onun önüne geçiyor. Blok akışındaki `display: block` kutunun `auto` genişliği, `img`'deki gibi doğal genişliğe yazılıyor (`border-box`'ta uzunluk olan dolgu ve kenarlık eklenerek); yoksa Taffy'nin blok yerleşimi kaba yayardı. `appearance: none`'da doğal boyut yok (Chrome'da da). Chrome'un `getComputedStyle`'ı `13px` döndürüyor (çözülmüş değer kullanılan değer); Erk'in hesaplanmış stili `auto`. Üçüncü düşüş, `flex-vertical-align-effect`, gerekçeyle düşürüldü: radyo çizilmediği için tesadüfen geçiyordu, referansı float istiyor ve Erk float'u `none` gibi yerleştiriyor (`css-support.md`). Testler: `a_drawn_checkbox_or_radio_button_stretches_as_a_flex_item`, `a_drawn_checkbox_keeps_its_natural_size_where_the_style_leaves_it`, `a_checkbox_left_to_the_page_has_no_natural_size`, kâhinle `a_drawn_checkboxs_natural_size_follows_what_its_box_becomes`. Mutasyonlar: doğal boyutlu yaprağın kalkması, blok akışı genişliğinin kalkması, dolgunun eklenmemesi ve UA'ya 13 px'in geri konması yakalandı; ölçümde bilinen boyutu yok saymak yakalanmadı, eşdeğer (Taffy'nin yaprağı bilinen boyutu zaten önce koyuyor), dal kaldırıldı |
| `fieldset` | UA'da kuralı yoktu: satır içiydi, referans sayfasında kutusu çıkmadı. HTML'in kuralları eklendi (blok, gri çerçeve, dolgu). `legend` kendi bloğu; tarayıcılar gibi çerçevenin üst kenarına çizilmiyor (açık) |
| Bulunan hata | `input`, `change` ve `submit` `erk`'te kabarcıklanmıyordu (M5.7'den beri): bir form kontrollerini tek abonelikle duyamıyordu. HTML'deki gibi kabarcıklanıyorlar; sözleşmeye v0.18'in altına yazıldı, yapı değişmediği için sürüm aynı |
| Fuzz | Sözlüğe `label`, `fieldset`, `legend`, `type`, `disabled`, `for`, `checked`, `name`, `checkbox`, `radio`, `appearance` ve etiketli kutular, sayfanın çizdiği bir kutu ve `disabled` bir `fieldset`'li bir sayfa eklendi |
| Chrome referansı | `checkboxes` sayfası (Chrome 157): etiketle, doğrudan ve `for`'la basılan kutular, radyo grubu, `disabled` `fieldset`, yerli görünümler. 20 kutunun 20'si, 8 satırın 8'i Chrome'la 1 piksel içinde; içerik skoru %90,27, fark yerli kutuların çiziminde (Erk'in görünümü Chrome'unki değil) ve kenar yumuşatmada. Erk'in kendi görünümü altın görüntüyle sabit (`checkboxes`) |
| Sınırlar | Belirsiz durum (`indeterminate`), radyo grubunda ok tuşlarıyla gezinme, `:default`, `:required` ve geçerlilik sözde sınıfları yok. Görünümde fareyle üzerine gelme ya da basılı durum yok |
| Mutasyonlar | 27 mutasyonun 27'si yakalandı: önceden etkinleşmenin, geri almanın, `input`/`change`'in (hiç ya da değişmeden de), radyonun, etiketin (`for`'u, odağı), devre dışı tıklamanın ve odağın, Space'in (ve Enter'ın da işaretlemesi), grubun günlükte not edilmesinin, host'un kare isteğinin, `appearance: none`'ın, taban çizgisinin, yalnızca `appearance` değişince kutunun yeniden yerleşmesinin, işaretli rengin, `:checked`, `:disabled`, `fieldset`'in bloğunun, `legend` istisnasının, günlüğün onay alanının ve kabarcıklanmanın bozulması. İlk turda ikisi kaçtı: basış düzeninin tıklamayı atlaması (yalnızca kutunun kendisine basışta görünüyor, etikete basış zaten kontrolü tıklıyor) ve `follow`'un geri alma karesini istememesi (basışla `follow` arasında kare olunca görünüyor: arada bekleyen bir host). İkisine test eklendi |
| Bulunan, ayrı iş | Satır içi bir elemanın içindeki blok (CSS 2 §9.2.1.1) kurulmuyor: satıra yassılaşıyor, arka planı çizilmiyor (`<span><div>`; bağlantıyla sarılmış kart; satır içi `label`'ın içinde `display: block` kutu hiç çizilmiyor). `css-support.md`'de yoktu. Onay kutularıyla ilgisi yok; ayrı PR'da (#103) düzeltildi ve bu PR'dan önce birleşti, notları yukarıda |

İkinci PR: düğmelerin görünümü ve form gönderimi.

| Konu | Not |
|---|---|
| Gönderim | Formdaki bir gönder düğmesine (`button`'ın HTML'deki Auto ya da Submit durumu, `input type=submit` ve `image`) tıklama host önlemezse, tıklamanın varsayılan işi olarak forma `submit` gidiyor; gönderen düğme olayın `source`'u (DOM'un `SubmitEvent.submitter`'ı). Form sahibi en yakın `form` atası (`page/form.rs`); `popover`'ın `in_form`'u da artık onu kullanıyor. Erk hiçbir yere bir şey göndermiyor, gezinme yok: gönderimin içeriği host'un. Reddedilen: düğmeye ayrı bir olay türü; `ERK_EVENT_SUBMIT` M5.7'den beri vardı, yalnızca doğmuyordu |
| Örtük gönderim | Satırlık bir metin alanında (HTML'in gönderimi engelleyen alan türleri) Enter, formun ağaç sırasındaki ilk gönder düğmesine bir tıklama gönderiyor; tıklama host'a gidiyor, ardından gönderim. O düğme devre dışıysa hiçbir şey. Düğme yoksa, form başka engelleyen alan tutmuyorsa düğmesiz `submit` (`source` 0). `textarea`'da Enter satır sonu |
| `method=dialog` | Host önlemezse `submit`'in varsayılan işi: formun (ya da düğmenin `formmethod`'unun) yöntemi `dialog` ise formun içinde durduğu diyalog düğmenin değeriyle kapanıyor ve `close` geliyor (M5.9'un `close_dialog_now`'u) |
| Düğme kutusu | UA'da `button` ve `input` düğmeleri (`submit`, `reset`, `button`) satır içi blok, kontrol fontu, Chrome'un kenarlığı (2 px `outset`) ve dolgusu (1px 6px). İlk deneme 1 px kenarlık ve 2px 7px dolguydu (aynı dış boyut, Chrome'a benzeyen görünüm): TodoMVC'nin `border: 0` düğmesi Chrome'un 6 px'i yerine 7 px aldı; `border: 0` düğmelerde yaygın olduğu için Chrome'un değerlerine dönüldü |
| Yerli görünüm | Yüz ve kenarlık UA'nınkiyken (arka plan rengi, arka plan resmi yok, dört kenar 2 px `outset` gri) Erk kenarlık ve arka plan yerine kendi görünümünü çiziyor: Chrome'un yerli yüzü (240, `buttonface`'in 239'undan bir ton açık; referans görüntüsünden), yuvarlak köşeli 1 px gri çerçeve; devre dışıyken soluk. Sayfa ikisinden birini değiştirirse yazdığı çiziliyor; Chrome da yerli görünümü böyle bırakıyor. `appearance: none` da bırakıyor. `outset` Erk'te düz çiziliyor (`css-support.md`) |
| Etiket | `input` düğmesinin etiketi `value`; yoksa varsayılan etiket. HTML onu tarayıcıya ve yerelleştirmeye bırakıyor: Chrome kendi diliyle yazıyor (bu makinede referans görüntüsü "Gönder" ve "Sıfırla" gösterdi, ilk denemede Erk "Submit" yazdığı için 3 px farkla eşleşmedi). Erk'in arayüz dili yok; elemanın dili (`lang`) var: Türkçede "Gönder" ve "Sıfırla", ötekilerde Chrome'un İngilizcesi. `type=button`'da boş. Belgede tuttuğu çocuklar gösterilmiyor (host ekleyebilir) |
| Ortalama | Chrome düğmenin içeriğini dikeyde ortalıyor (sabit yükseklikli düğmeler yaygın). Düğmenin satır içi içeriği anonim bir kutuya giriyor (konumlandırılmış bloklardaki gibi) ve Taffy'nin blok yerleşimi düğmeyi `align-content: center` ile yerleştiriyor; değer yalnızca Taffy stilinde, hesaplanan stil Chrome'unki gibi `normal`. Sayfa `align-content` verirse onunki. `inline-block` Taffy'de `FlowRoot`: ilk denemede yalnızca `Block` denetlendiği için satır içi düğme ortalanmadı. Reddedilen: paragrafı kendi kutusunda kaydırmak; boyama, isabet ve imleç yollarının hepsine bir kayma eklemek demekti |
| Sözleşme | `ErkEvent`'in `source`'u gönderimde gönderen düğme; yapı değişmediği için v0.18 aynı (p1-contract). `erk.h`'nin belgesi yeniden üretildi |
| Golden | `buttons`: UA düğmeleri, devre dışı, `input` düğmeleri, boyutlu ve yazı büyük düğmeler, sayfanın stillediği (mavi, çerçevesiz, sarı, yalnızca kenar rengi değişen, `appearance: none`). TodoMVC'nin golden'ı yeniden üretildi: "Temizle" Chrome'un 6 px dolgusunu alıyor |
| Chrome 157.0.8103.52 | Chrome kendiliğinden güncellenmişti; yakalama komutu sürüm karıştırmamak için reddetti. Bütün sayfalar ayrı bir PR'da (#104) yeniden yakalandı: hiçbir görüntü değişmedi, yalnızca `VERSION.txt` |
| WPT | Yerelde 3498 sonucun hepsi beklentiyle aynı. Bulunan tuzak: `main`'in worktree'si aynı `target`'ı paylaşınca `erk-style` öteki ağacın `ua.css`'iyle derlendi, testler sebepsiz kırıldı; dokunup yeniden derlemek gerekti |
| Fuzz | Sözlüğe `form`, `method`, `formmethod`, `value`, `submit`, `reset`, `dialog`, `align-content` ve bir diyalog formu, Enter'lık bir alan, `input` düğmeleri ve yüksek bir düğmeli bir sayfa eklendi |
| Referans | `buttons` sayfası (Chrome 157.0.8103.52): UA düğmeleri, `input` düğmeleri, devre dışı, boyutlu ve blok düğmeler, sayfanın stillediği üç düğme, ve basış düzeniyle gönderilen bir `method=dialog` formu (diyalog iki tarafta da kapanıyor). %89,23; 18 kutunun 18'i, 9 satırın 9'u Chrome'la 1 piksel içinde. Fark kenar yumuşatmada, yerli düğmelerin köşelerinde ve `outset` kenarlıkta. Yakalamada bulunanlar: varsayılan etiketlerin dili (yukarıda); Chrome görüntüsünde UA yüzü (239, kenarlıksız düğme) ile yerli yüz (240) toleransın altında ayrıştığı için muhafız testi kırıldı, kenarlıksız düğmeye sayfanın rengi verildi; `align-content: start`'lı düğmede Chrome metni üste koyuyor ama taban çizgisini ortalanmış gibi bırakıyor, Erk taban çizgisini metinden alıyor ve düğme 10 px aşağı iniyor: sayfadan çıkarıldı, sınır |
| Sınırlar | `align-content`'i verilmiş düğmenin taban çizgisi (Chrome'da ortalanmış içeriğinki kalıyor). Sıfırlama düğmesi (`reset` olayı ve kontrollerin varsayılana dönmesi), kısıt doğrulaması (`required`, `pattern`, `novalidate`), `form` özniteliği, `formaction`/`formenctype`, fareyle üzerine gelme ve basılı görünüm yok. Bunlar ve `select` sonraki PR'lar |
| Mutasyonlar | 19 mutasyonun 19'u yakalandı: tıklamanın gönderememesi, `input type=submit`'in düğme sayılmaması, Enter'ın tıklamayı atlaması, iki alanla da gönderim, önlenen gönderimin diyalogu kapatması, `formmethod`'un, dönüş değerinin ve gönderenin kaybolması, Enter'ın gönderememesi, ortalamanın ve anonim kutunun kalkması, varsayılan etiketin değişmesi, çocukların gösterilmesi, yerli görünümün kalkması, devre dışının solmaması, UA dolgusunun değişmesi (TodoMVC), etiketin dili yok sayması, yerli görünümün UA yüzüyle çizilmesi. İlk turda biri kaçtı: yerli görünüm kararının kenar rengine bakmaması; golden sayfaya yalnızca kenar rengi değişen bir düğme eklendi |

Üçüncü PR: kapalı açılır `select`. Açılır liste ayrı bir PR'da: listeyi
üst katmana koymak layout'a (görüntü alanına konumlanan anonim kutu),
boyamaya (en üstte çizilmesi) ve olaylara (dışarıya basış, Escape) ayrı
ayrı dokunuyor.

| Konu | Not |
|---|---|
| Etiket | `multiple`'ı olmayan ve `size`'ı en çok 1 olan `select` seçili seçeneğin etiketini gösteriyor: `label` özniteliği (boş değilse), yoksa metni, boşlukları sıkıştırılmış (`Document::option_label`, HTML §4.10.10). Etiket `input` düğmelerininki gibi anonim bir kutuda, düğme gibi dikeyde ortalanıyor; seçenekler çizilmiyor. Seçenek yoksa ya da etiketi boşsa sıfır genişlikli bir boşluk: kutu bir satır yüksekliğini koruyor, Chrome'unki gibi |
| Genişlik | Chrome kapalı `select`'i seçili olana değil, en geniş seçeneğe göre boyutluyor; seçim değişince kutu zıplamıyor. Etiket kutusu bütün seçeneklerin etiketlerini tutuyor (`option_labels`), ölçümde en genişini alıyor. Bir `optgroup`'un içindeki seçenek 14 px fazladan sayılıyor; grubun kendi etiketi hiç sayılmıyor (geçici bir yakalama sayfasıyla ölçüldü: "M" ve "MMMMMMMMMMMM" etiketli gruplar aynı genişlikte) |
| İç boşluk | Chrome'un etiket çevresinde bıraktığı yer dolgudan bağımsız: boş `select` 22 px (2 px kenarlık + 20), sayfanın dolgusu bunun üstüne ekleniyor (dolgulu kutu Erk'in ilk denemesinde 130, Chrome'da 151 px). Önce solda 4, sağda 16, üstte ve altta 1 px; UA'da değil, etiket kutusunun kenar boşluğu (`SELECT_ROOM`). Dolgu olarak denendi: boyama ve isabet anonim kutuların dolgusu olmadığını varsayıyor, metin kenarlığa yapışık çizildi. `appearance: none`'da Chrome hiç yer bırakmıyor ve ok çizmiyor; Erk de |
| Ok | Erk'in görünümü (karar 4): metnin renginde, aşağı bakan bir V; döndürülmüş 6,5 px'lik karenin iki kenarı, 2 px. Chrome'unki gibi dolgudan bağımsız, sağ kenarlığın hemen içinde (merkezi 8 px içeride). İlk denemede 5 px ve 1,5 px'ti; Chrome'un oku metin olarak dökülüp karşılaştırıldı |
| Artımlılık | Bir seçeneğin seçililiği değişince etiket değişiyor: `select`'in içindeki her değişiklik (seçililik, metin, öznitelik, çocuklar) onu sığ olarak yeniden kurduruyor (`Page::touch`), seçililik değişikliği "yalnızca boyama" sayılmıyor |
| Bulunan hatalar | Kâhin ve uzun fuzz koşusu üç hata buldu, üçü de bu PR'dan önce vardı: (1) host'un `select`'e `set_value`'su seçeneklerin seçililiğini günlüğe yazmıyordu (M5.7'den beri; seçim çizilmediği için görünmüyordu). (2) Bir listeye seçenek eklemek, silmek ya da bir seçeneğin `selected`/`disabled`'ını değiştirmek başka bir seçeneği seçip bırakabiliyor (HTML'in seçililik algoritması); günlük onu not etmiyordu. Ekleme, silme ve öznitelik değişikliğinden önce `select`'in bütün seçenekleri not ediliyor (`touch_list`). (3) Host'un bir onay kutusunun içine koyduğu eleman başka yerdeki kutusunu koruyordu: onay kutusu Taffy'nin girmediği bir yaprak (#102'nin doğal boyutu), içindekiler kurulup hiç yerleştirilmiyordu. Metin alanı ve düğme olmayan `input`'un çocukları artık kurulmuyor, `img`'ninkiler gibi; Chrome da çizmiyor. (2) ve (3)'ün betikleri `FOUND`'da |
| Klavye | Odaktaki açılır `select`'te oklar sonraki ya da önceki devre dışı olmayan seçeneğe, Home ve End ilk ve sona gidiyor; ardından `input` ve `change` (Chrome Windows'ta listeyi açmadan böyle yapıyor). Seçimi değiştirmeyen tuş olay doğurmuyor. Alt'lı ok tarayıcıda listeyi açıyor; burada hiçbir şey (sonraki PR). Devre dışı `select` değişmiyor |
| Referans | `select` sayfası (Chrome 157.0.8103.52): farklı uzunlukta seçenekler, uzun seçeneği seçili olan, `optgroup`'lu, devre dışı, `label`'lı, boş, genişliği ve yüksekliği verilmiş, sayfanın stillediği. %78,18; 15 kutunun 15'i Chrome'la 1 piksel içinde. Sayfada `select`'ler `vertical-align: top`: taban çizgisinde Chrome onları yarım piksele koyuyor, Erk tam piksele yuvarlıyor; kenarlıkların kenar yumuşatması skoru %48'e çekip etiket ve okta bir gerilemeyi görünmez kılıyordu. Kalan fark kesirli x konumlarında, kenar yumuşatmada ve okun şeklinde |
| WPT | Yerelde bir test PASS'ten FAIL'e düştü, gerekçesiyle düşürüldü: `select-element-zero-height-001` tesadüfen geçiyordu (`select`'in UA kuralı yoktu, seçenekleri test ve referansta aynı satır içi metindi); şimdi referanstaki satır içi `select` taban çizgisine oturuyor, Chrome yarım piksel, Erk bir piksel aşağı. Öteki 3497 sonuç aynı |
| Fuzz | Sözlüğe `select`, `option`, `optgroup`, `selected`, `label`, `multiple`, `size` ve farklı genişlikte seçenekli, gruplu, devre dışı ve boş `select`'li bir sayfa eklendi. Sabit tohumlu 200 betik temiz; yerelde iki ayrı tohumla 3000'er betik, hatalar düzeltildikten sonra temiz |
| Sınırlar | Açılır liste (sonraki PR), liste kutusu (`multiple`, `size` > 1), yazarak seçenek bulma. `appearance: none`'da Chrome satırı da daraltıyor (13,33 px'te 15 px), Erk 18 px tutuyor |
| Mutasyonlar | 16 mutasyonun 16'sı yakalandı: en geniş seçeneğin, grup girintisinin, iç boşluğun yok sayılması, `appearance: none`'da iç boşluk, okun çizilmemesi, `select`'in yeniden kurulmaması, seçililiğin yalnızca boyama sayılması, `set_value`'nun ve liste değişikliklerinin günlüğe yazılmaması, `input` çocuklarının kurulması, devre dışı seçeneğin seçilmesi, `change`'in gitmemesi, Alt'ın yok sayılmaması, devre dışı `select`'in değişmesi, `label` özniteliğinin yok sayılması, boş etiketin satır yüksekliğini kaybetmesi |

Dördüncü PR: açılır `select`'in listesi. M5.10 bununla bitti.

| Konu | Not |
|---|---|
| Neden üst katmanda değil | DOM'un üst katmanı elemanlar için (`dialog`, popover); liste bir eleman değil, `select`'in seçeneklerinin sayfa içi görünüşü. Seçeneklere kutu verip onları bir üst katman kutusuna taşımak layout'a görüntü alanına konumlanan anonim bir kök, boyamaya seçenekleri `select`'in yığın bağlamından çıkarmak demekti. Bunun yerine liste, imleç ve seçim gibi, içerik listesinden sonra sayfanın çizdiği bir işaret: seçenekler kutu almıyor, host yalnızca `select`'in olaylarını görüyor. Durum sayfada (`Page::picker`); kâhin aynı durumdan aynı listeyi çiziyor |
| Satırlar | Liste açıkken her karede, `select`'in stiliyle şekilleniyor (`layout/picker.rs`): her seçenek, her grubun etiketi ve grubun girintili (14 px) seçenekleri. Satır 4 px ve 1 px dolgulu. Layout'un yeniden kullanım kuralları değişmedi: satırlar layout'un ağacında değil |
| Konum | `select`'in isabet bölgesinin altında; görüntü alanında altta yer yoksa ve üstte varsa üstünde. Genişlik en geniş satır ya da `select`, hangisi genişse. Her satır seçeneğini adlandıran bir isabet bölgesi: satıra basış seçeneğe basıştır (tıklamanın hedefi seçenek). İsabet bölgeleri liste eklendikten sonra yeniden hesaplanıyor |
| Davranış | `select`'e basış (tıklamanın varsayılan işi), Space ya da Alt'lı ok açıyor; `select`'e yeniden basış kapatıyor. Devre dışı olmayan seçeneğe basış seçip kapatıyor, seçim değiştiyse `input` ve `change`; devre dışı seçenek bir şey yapmıyor, liste açık kalıyor. Başka yere basış (basış anında, tıklamadan önce) seçmeden kapatıyor. Açıkken oklar, Home ve End vurguyu devre dışı olmayan seçenekler üzerinde taşıyor, Enter seçiyor, Escape ve Tab kapatıyor (Tab odağı da taşıyor). `select` belgeden çıkar, devre dışı kalır ya da açılır olmaktan çıkarsa liste kendiliğinden yok sayılıyor (`open_picker`), karede de kâhinde de |
| Görünüm | Erk'in kendi görünümü (karar 4): beyaz zemin, 1 px gri çerçeve, vurgulu satır Chrome'un vurgu mavisinde beyaz yazıyla, devre dışı seçenek ve grup etiketi soluk. Chrome listesini ayrı bir işletim sistemi penceresinde çiziyor, yakalamaya girmiyor: Chrome referans sayfası yok, görünüm golden görüntüyle sabit (`select-list`). İlk çizimde liste `select`'ten 2 px genişti (çerçeve `select`'in genişliğine de ekleniyordu) |
| Fuzz | Sabit tohumlu 200 betik temiz; yerelde üç tohumla 9000 betik temiz |
| Sınırlar | Görüntü alanından uzun liste kaydırılmıyor, kesiliyor. Dönüşüm ya da kaydırma kabı içindeki `select`'in listesi bunlar yokmuş gibi çiziliyor. Grup etiketi Chrome'daki gibi kalın değil. Yazarak seçenek bulma yok |
| Mutasyonlar | 15 mutasyonun 15'i yakalandı: basışın açmaması, seçeneğin seçilmemesi, dışarıya basışın kapatmaması, devre dışı seçeneğin seçilmesi, `change`'in gitmemesi, aynı seçeneğin olay doğurması, listenin tuş almaması, vurgunun devre dışı seçeneğe gitmesi, Tab'ın ve Escape'in kapatmaması, listenin hiç üste açılmaması, devre dışı `select`'in listesini tutması, Space'in açmaması, satırların isabet bölgesi olmaması, vurgunun çizilmemesi |

### Kararsız test: odaktan çıkış (2026-11-20)

`a_press_moves_the_focus_and_reports_blur_then_focus` (`erk-renderer/tests/input.rs`) CI'ın ubuntu koşucusunda bir kez düştü (PR #109, koşu 44548529284): ikinci basıştan sonra alınan karede eski odaklı eleman hâlâ `:focus` yeşiliydi ("blurred"). Aynı commit'in ilk koşusunda ve Windows'ta geçiyordu. Hata motorda değil, test düzeneğindeydi.

| Konu | Not |
|---|---|
| Kök neden | Testlerin protokol iş parçacığı (`tests/support/protocol.rs`) kareyi raster iş parçacığına verip beklemeden sonraki mesajları okuyordu; kare çıkış kanalına raster bitirince düşüyordu. `events()` basışı (Down, Up) ve bir `InspectAt` gönderip yanıta kadar okuyor, `frame()` ise kanaldaki bir sonraki kareyi alıyordu. Renderer Down'ı tek başına uygular ve kare boyarsa (A), Up ile `InspectAt` sonraki turda gelir ve bir kare daha (B) boyanır. Yavaş bir raster'da A, yanıttan sonra gelir: ilk `frame()` A'yı alır, B kanalda kalır ve ikinci basışın `frame()`'i bu eski B'yi (yeşil) ikinci basışın karesi sanar |
| Zorlama | Raster'ın teslimine 200 ms gecikme ve `events()`'te girdiler arasına 50 ms koyunca düzeltmeden önce test her koşuda CI'daki hatayla düştü (`blurred`, `[0, 255, 0]`), düzeltmeden sonra aynı gecikmelerle geçti |
| Düzeltme | Protokol iş parçacığı boyadığı karenin gönderilmesini bekliyor (60 sn zaman aşımı; durmuş raster iş parçacığı bitirir): bir turun karesi sonraki mesajların yanıtlarından önce kanalda. Yeni `Sync` mesajının yanıtı (`Synced`) turun karesinden sonra gidiyor. `events()` artık `Sync` ile bitiyor ve okuduğu en yeni kareyi tutuyor; test kareyi `painted()`'den alıyor, yani basışın boyadığı son kareyi. Basış hiç kare boyamadıysa test "the inputs painted no frame" ile düşüyor, eski bir kareyi kabul etmiyor |
| Reddedilen | Bekleme süresini uzatmak ya da "son kareye kadar sessizlik" beklemek (zamana bağlı, yine kararsız); raster'ı yalnızca `Sync` olan turda beklemek (raster sıradaki kareleri birleştirdiği için hangi teslimin hangi tura ait olduğu bilinemiyor) |
| Mutasyonlar | 2 mutasyonun 2'si yakalandı (gecikmeler açıkken): protokolün beklememesi ("the inputs painted no frame"), stilin odağı kaybeden elemana anlık görüntü almaması (`restyle.rs`, "blurred" yine yeşil) |
| Kapsam | `input.rs`'te çok mesajlı bir girdinin ardından kare okuyan tek test buydu; tek mesajdan sonra `frame()` okuyan testler tek turda kaldıkları için etkilenmiyor |

### M5.11

İlk PR: çekirdeğin ağacı.

| Konu | Not |
|---|---|
| Yer | `Engine::access_tree` son karenin belgesinden, stillerinden ve kutularından ağacı kuruyor (`page/access.rs`). Tipler `messages.rs`'te: `AccessNode` (düğüm, rol, ad, değer, işaretli, seçili, açık, düzey, devre dışı, odakta, kutu, çocuklar) ve `AccessRole`. Düz veri ve prelude tipleri: çekirdeğin yüzey muhafızı (`check-renderer-surface.sh`) onları gözden geçirilmiş listeye aldı; muhafızın paylaşılan tip yasağı bir rol varyantının `Cell` adına takıldı, tablo rolleri `TableRow` ve `TableCell` oldu. Reddedilen: AccessKit tiplerini çekirdekte kullanmak; dış yüzeye bir bağımlılığın tipleri girerdi ve C-ABI onları taşıyamazdı |
| Rol | Önce `role` özniteliğinin Erk'in bildiği ilk rolü (bilinmeyen rol atlanıyor, `none` ve `presentation` genel), yoksa HTML-AAM'in örtük rolü: başlıklar, bağlantı (`href`'li `a`), düğmeler (`summary` ve `input` düğmeleri dahil), metin alanları (parola ayrı), onay kutusu, radyo, açılır `select` (ComboBox; seçenekleri çocukları), seçenek, resim, liste, diyalog, grup (`fieldset`, `details`, `optgroup`), form, etiket, `nav`, `main`, `article`, tablo |
| Ad | accname'in alt kümesi: `aria-labelledby` (adlandırdığı elemanların metni), `aria-label`, kontrollerde etiketlerin metni (`for`'la ya da sararak; kontrolün kendi metni hariç), `img`'de `alt`, düğme, bağlantı, başlık, etiket ve seçenekte içindeki metin, en son `title`. Bir adın içindeki gömülü kontrol değeriyle katılıyor (accname): ilk denemede `select`'i saran etiketin adı bütün seçenekleri içeriyordu ("Şehir Van Muş"), şimdi seçili olanı ("Şehir Muş"). Belge düğümünün adı `title` |
| Gizli | Kutusu olmayan (`display: none`, stili olmayan), `visibility: hidden` ya da `aria-hidden="true"` olan eleman ve içindekiler ağaçta yok; `head`, `script`, `style` de. Seçenekler `select`'in içinden geliyor (kutuları yok) |
| Yapraklar | Düğme, seçenek, metin alanları, onay kutusu, radyo ve resim yaprak: düğmenin ve seçeneğin metni adları, metin alanının değeri değeri |
| Durumlar | İşaretli (onay kutusu, radyo), seçili (seçenek), açık (`details` ve özeti, `select`'in listesi), düzey (`h1`-`h6` ya da `aria-level`), devre dışı (HTML'in kuralı ya da `aria-disabled`), odakta, son karenin görüntü alanındaki kenarlık kutusu |
| Tembellik | Bu PR'da ağaç her istendiğinde baştan kuruluyor; kirli düğümlerle eşitleme AccessKit'le birlikte ikinci PR'da (B8 orada ölçülüyor) |
| Testler | `the_access_tree_names_controls_by_their_labels_and_roles` (bir ayarlar formunun bütün ağacı), `the_access_tree_follows_focus_values_checkedness_and_what_is_open`, `the_access_tree_takes_names_from_references_titles_and_known_roles` |
| Mutasyonlar | 17 mutasyonun 17'si yakalandı: `display: none`'ın, `aria-hidden`'ın, `visibility`'nin, `role`'ün, `aria-labelledby`'nin, `aria-label`'ın, kontrolün kendi etiketinde dışlanmasının, gömülü kontrolün değerinin, yaprakların, işaretliliğin, `aria-level`'in, odağın, açık listenin, `title`'ın, belge adının, kutuların yok sayılması ve yalnızca ilk rolün okunması. İlk turda biri eşdeğerdi: `role='kaydırıcı navigation'` testi `nav` üstündeydi, örtük rol de Navigation olduğu için ilk rolü okumak da geçiyordu; eleman `div` yapıldı |

İkinci PR: AccessKit.

| Konu | Not |
|---|---|
| Bağımlılık | `accesskit` 0.25.2 ve `accesskit_winit` 0.34.2, yalnızca `erk`'te (çekirdek AccessKit'i bilmiyor). winit 0.30.5 ve sonrasıyla uyumlu (Erk 0.30.13), Rust alt sınırı 1.87. Platform bağdaştırıcıları: Windows'ta `accesskit_windows` (windows-rs), Linux'ta AT-SPI için `accesskit_unix` (zbus, saf Rust), macOS'te `accesskit_macos`. C/C++ derlemesi yok. Lisanslar: `cargo deny check licenses` geçti, `deny.toml`'a yeni izin gerekmedi (MIT, Apache-2.0). Kilit dosyası 666 satır büyüdü, çoğu Linux'un zbus ağacı; `fuzz/Cargo.lock` da (CI'ın fuzz job'ları `--locked` ile yakaladı) |
| Boyut | CI'ın `size` job'ı: Linux yayın ikilisi 38 395 064 bayt, bütçe 34 213 414 (%112). Artış (yaklaşık 4,2 MB) AT-SPI bağdaştırıcısı `accesskit_unix` ve zbus ağacından. Bütçe kuralına göre ölçümün %110'una, 42 234 570 bayta, gerekçesiyle yükseltildi: Linux'ta ekran okuyucu desteği AT-SPI'den geçiyor, taşın kabul ölçütünün parçası. Reddedilen: Linux'ta `accesskit_unix`'i kapatmak; boyutu korur ama Linux'ta hiçbir ekran okuyucu Erk'i duyamaz. Daha küçük bir AT-SPI yolu (zbus'ın özellikleri, ayrı bir süreç) M5.13'ün bellek ve boyut çalışmasında açık soru |
| Pencere | AccessKit bağdaştırıcıyı pencere gösterilmeden kurmayı istiyor: pencere görünmez açılıyor, bağdaştırıcı kuruluyor (`with_event_loop_proxy`), sonra gösteriliyor. Pencere olayları önce bağdaştırıcıdan geçiyor; AccessKit'in olayları (`InitialTreeRequested`, `ActionRequested`, `AccessibilityDeactivated`) kullanıcı olayı olarak döngüye geliyor |
| Tembellik | Ekran okuyucu isteyene kadar ağaç kurulmuyor (`Host::access` boş). İstenince bütün ağaç; sonra her turun sonunda (`about_to_wait`) ağaç yeniden çıkarılıp gönderilenle karşılaştırılıyor, yalnızca farklı düğümler gidiyor (`AccessSync`). Planın "günlüğün değişiklikleri" yerine karşılaştırma: ağaç son karenin stillerinden ve kutularından çıkıyor, günlük ise karenin girdilerini tutuyor; bir düğümün adını değiştiren şey (bir etiketin metni, `aria-labelledby`'nin hedefi) başka bir düğümde olabilir. Karşılaştırma yalnızca biri dinlerken çalışıyor; maliyeti B8 ölçecek (üçüncü PR) |
| Odak | Odak düğümün kendi durumu (`focused`): odak taşınınca o düğümler değişmiş sayılıyor, güncellemenin `focus`'u onlardan geliyor. Ayrı bir "yalnızca odak değişti" dalı yazılmıştı, hiç çalışamayacağı için kaldırıldı |
| Ölçek | Kutular cihaz pikseline çevriliyor; ölçek değişince bütün ağaç yeniden gidiyor |
| Eylemler | Düğme, bağlantı, onay kutusu, radyo, açılır `select` ve seçenek "tıkla" eylemi sunuyor (devre dışıysa değil). Ekran okuyucunun tıklaması düğümün son gönderilen kutusunun ortasına bir basış ve bırakış olarak giriyor: host'un abonelikleri, odak ve varsayılan iş sıradan bir tıklamadaki gibi. Odak eylemi yok (sınır) |
| B8 | Ölçüm aracı `erk`'in genel API'sini kullanıyor; ağacın genel yüzü `erk`'in kendi `Node` kimlikleriyle olmalı, motorun kimlikleriyle değil. O yüz C-ABI'yle aynı eşlemeyi istiyor: B8 üçüncü PR'da |
| Testler | `AccessSync` için: ilk ağaç bütün düğümler ve kök, sonra yalnızca değişenler (işaretlenen kutu, eklenen düğüm ve ebeveyni, odak), yeni ölçek, tıklanabilirlik. Pencere tarafı (bağdaştırıcının kurulması, olaylar, tıklamanın basışa çevrilmesi) gerçek bir pencere ve ekran okuyucu istiyor: üçüncü PR'daki elle denemede |
| Sınırlar | Odak eylemi, canlı bölgeler, açıklamalar, accname'in tamamı yok. Ekran dışındaki ya da örtülen düğüme tıklama, basışın düştüğü yere gidiyor |
| Mutasyonlar | 9 mutasyonun 9'u yakalandı: her şeyin gönderilmesi, ölçeğin yok sayılması, kutuların çevrilmemesi, devre dışının tıklanabilir olması, rolün kaybolması, ağaç bilgisinin eksik olması, tıklamanın ortaya düşmemesi, odağın ve işaretliliğin kaybolması |

Üçüncü PR: ağacın `erk` ve C-ABI yüzü, B8.

| Konu | Not |
|---|---|
| `erk` | `Context::access_tree` ağacı `erk`'in kendi `Node` kimlikleriyle veriyor (`erk::AccessNode`, rol `erk::AccessRole` olarak motordan yeniden dışa açılıyor). Motorun kimliği hiçbir zaman host'a çıkmıyor. Erk'in penceresi kendi içinde motorun ağacını kullanmayı sürdürüyor: AccessKit'in kimlikleri host'un göreceği bir şey değil |
| C-ABI (v0.19) | `erk_access_tree` ağacın anlık görüntüsünü `ErkApp`'te tutuyor; `erk_access_node` konumdaki düğümü, `erk_access_child` bir çocuğun konumunu veriyor. Ad ve değer ödünç (`ErkStr`), bir sonraki `erk_access_tree`'ye kadar: düğüm başına `ErkString` ve `erk_string_free` 10 bin düğümlük bir sayfada 20 bin serbest bırakma olurdu, `ErkFrame`'in pikselleri de aynı ödünç kuralıyla. Durumlar `ERK_ACCESS_*` bayraklarında: `Option<bool>` iki bitle (var mı, ne). Reddedilen: düğümleri tek çağrıda bir diziye yazmak; çocuk listeleri değişken uzunlukta, sabit yapıya sığmıyor |
| C örneği | `hello.c` ağacı kökten dolaşıp düğmeyi adıyla buluyor; CI'da üç işletim sisteminde, Linux'ta AddressSanitizer'la koşuyor (ödünç dizgilerin geçerliliğini de denetliyor). Yerelde MSVC'yle `/W4 /WX` derlendi, `ok` |
| B8 | B1'in sayfası ve değişikliği (10 bin eleman, bir metin), her karenin ardından ağaç alınıp gönderilenle düğüm düğüm karşılaştırılarak. Ağaçta 18 003 düğüm (eleman ve metin). Geliştirme makinesinde (Windows 11, yayın derlemesi) bir koşu: B1 medyan 30,86 ms, p95 39,18 ms; B8 medyan 53,20 ms, p95 68,64 ms; ağacın payı medyan 18,58 ms, p95 22,74 ms. Ayrıştırınca: ağacı kurmak ~13 ms, karşılaştırmak ~3 ms, gerisi düğümlerin taşınması ve bırakılması |
| B8'in bulduğu | İkinci PR'daki pencere ağacı her turda (`about_to_wait`) baştan çıkarıp karşılaştırıyordu, kare hazırlanmayan turlarda da (fare hareketi, uyanmalar), ve gönderdiği ağacın her düğümünü kopyalıyordu. Şimdi: `App` hazırladığı kareleri sayıyor (`prepared`), ağaç yalnızca bir kare hazırlandıysa ya da ölçek değiştiyse alınıyor (`AccessSync::behind`), ve gönderilen tablo kopyalanmadan düğüm düğüm güncelleniyor (değişen düğüm taşınıyor, ağaçtan çıkan siliniyor) |
| Açık soru | Ağacı kurmanın ~0,7 µs/düğüm maliyeti: her öznitelik okuması bir atom oluşturup değeri kopyalıyor, her düğüm kutusunu ayrıca arıyor. Ağaç yalnızca bir ekran okuyucu dinlerken ve bir kareden sonra kuruluyor; iyileştirme (ödünç öznitelikler ya da günlükten yalnızca değişen düğümler) M5.13'ün ölçümleriyle birlikte ele alınacak |
| Testler | `the_access_tree_names_nodes_by_the_hosts_ids` (kök, roller, ad, değer, kutu, çocuklar host'un kimlikleriyle, silinen düğüm sonraki karede yok), `a_host_reads_the_access_tree_node_by_node` (C-ABI: kökten dolaşma her düğüme bir kez varıyor, bayraklar, ödünç ad ve değer, konum dışı, eski kısa yapı, sonraki karede işaret kaldırma ve silme), `the_tree_is_taken_again_only_after_a_frame_or_a_new_scale`, `an_app_counts_the_frames_it_prepares_and_only_those`; `after_the_first_tree_only_what_changed_is_sent`'e silinen düğüm eklendi |
| Mutasyonlar | 19 mutasyonun 19'u yakalandı: host kimliğinin eşlenmemesi, bir çocuğun düşmesi (ilk denemede kaçtı; test `body`'nin çocuklarını sırasıyla denetleyecek biçimde güçlendirildi), devre dışılığın kaybolması, rol eşlemesi, işaretliliğin, devre dışı bayrağının, düzeyin kaybolması, değer bayrağının hep konması, adın değerden gelmesi, çocuk konumlarının kayması, anlık görüntünün tutulmaması, çocuk sayısının 0 olması, son çocuktan sonrasının bulunur sayılması; pencere tarafında hep geride sayılma, ölçeğin yok sayılması, çıkan düğümlerin tutulması, karenin not edilmemesi, her şeyin gönderilmesi, hazırlanan kare yerine turun sayılması |
| UI Automation denemesi | Elle denemeden önce, Narrator'ın okuduğu ağaç Windows UI Automation'la okundu (yayın kabuğu, etiketli metin alanı, onay kutusu, `select` ve `aria-label`'lı düğme olan bir form; .NET'in `System.Windows.Automation`'ı). Kontroller doğru geldi: `Edit` "Adınız" değeri "Ece", `CheckBox` "Bülten almak istiyorum", `ComboBox` "Şehir" değeri "İzmir" ve üç `ListItem`, `Button` "Formu kaydet" (Invoke'lu). UIA'nın `Toggle`'ı kutuyu Off'tan On'a çevirdi: ekran okuyucunun tıklaması motora varıyor |
| UIA'nın bulduğu | Bütün düz metin adsızdı (`Text name=''`): başlığın, etiketlerin, paragrafların metni. Motor metni düğümün adına koyuyor, `erk` metni `Role::Label`'a çevirip adı AccessKit'in `label`'ına yazıyordu; AccessKit ise bir `Label`'ın adını değerinden okuyor (`label_comes_from_value`, bütün platform bağdaştırıcılarında). Düzeltme: AccessKit rolü `Label` olan düğümün adı değerine yazılıyor. Sonra aynı denemede başlık ve etiketler metinleriyle okunuyor. Test: `text_reaches_a_screen_reader_as_the_value_its_name_is_read_from`; düzeltme geri alınınca kırılıyor. C-ABI'de bir şey değişmiyor: orada ad yine ad |
| Elle deneme, ilk tur (2026-11-23) | Proje sahibi Narrator'la denedi: "Adınız", "Bülten almak istiyorum" ve "Şehir, açılan kutu, İzmir" okundu, Narrator'ın tıklaması kutuyu işaretledi. Ama Narrator durmadan "Erişilebilirlik denemesi, belge" dedi, ve kutu kaldırılırken bir şey söylemedi |
| Elle denemenin bulduğu | Hiçbir kontrol UIA'da klavyeyle odaklanabilir değildi (`IsKeyboardFocusable` yanlış) ve `SetFocus` reddediliyordu ("Hedef öğeye odaklanılamıyor"): ağaç düğümlerin odak alabildiğini söylemiyor, AccessKit'in odak eylemi (`Action::Focus`) de karşılanmıyordu. Narrator imlecini bir kontrole taşıyınca sistem odağını da oraya taşımak ister (varsayılan ayar); taşıyamayınca odak belgede kalıyor, Narrator belgeyi yeniden okuyordu. Plan "odak ve tıkla eylemleri ekran okuyucudan gelir" diyordu, ikinci PR yalnızca tıklamayı yapmıştı. Düzeltme: ağaç düğümü odak alabilirliğini taşıyor (`focusable`, motorun Tab sırasındaki `focusable` ile aynı: gizli, inert ve devre dışı olan alamaz), odak alabilen düğüm AccessKit'te `Focus` eylemini sunuyor, ve istek odağı taşıyor (`Engine::focus`, `App::focus`; C-ABI'de `ERK_ACCESS_FOCUSABLE` ve `erk_node_focus`, kendi penceresini süren host için). Odak klavyeninki gibi gösteriliyor (`:focus-visible`): ekran okuyucu kullanıcısı fareyle değil klavyeyle geziyor. Pencerenin eylem işleyişi başsız sınanabilsin diye `AccessSync::act`'a taşındı. Sonra UIA'da dört kontrol de odaklanabilir, `SetFocus` her birine odağı taşıyor. Testler: `a_screen_reader_moves_the_focus_to_what_can_take_it` (motor), `a_host_moves_the_focus_where_its_screen_reader_asks` (`erk`), `a_screen_readers_click_and_focus_reach_the_page` ve `what_can_take_the_focus_lets_a_screen_reader_move_it_there` (pencere tarafı), C-ABI testinde bayrak ve `erk_node_focus`. İki düzeltmenin mutasyonları: 14'ün 14'ü yakalandı. İlk turda ikisi kaçtı: `:focus-visible` metin alanında denetleniyordu, metin alanı odağını zaten gösteriyor, denetim onay kutusuna taşındı; karenin gerektiğini işaretleyen iki yol birbirini örtüyor, birlikte mutasyona uğratılıp "kare gerekiyor" denetimine karşı denendi |
| Elle deneme, ikinci tur (2026-11-23) | Düzeltmeden sonra proje sahibi Narrator'la yeniden denedi: düzeldi. Form etiketleri okunuyor, belge adı yinelenmiyor, Narrator'ın tıklaması kutuyu işaretliyor ve kaldırıyor. Taşın kabulü bu deneme; kutusu işaretlendi |

### M5.12

İlk PR: geçişlerin çekirdeği.

| Konu | Not |
|---|---|
| Yer | `erk-style`'da `Transitions` (`transition.rs`): Stylo'nun `DocumentAnimationSet`'i ve saniye cinsinden saat. `Restyler` onu kareler arasında tutuyor; `set_time` saati sayfanın `now_ns`'inden alıyor. Stylo'ya her traversal'da kümenin kendisi veriliyor (`Arc` paylaşımı), kâhine bir kopyası (`Transitions::clone` hiçbir şey paylaşmıyor: kâhinin stillemesi canlı kümeye dokunmamalı) |
| Her kare | Stillemeden önce `tick`: başlama zamanı gelmemiş ya da süren geçişlerden sonu gelen bitmiş sayılıyor, iptal edilenler atılıyor, boşalan küme siliniyor; geçişi kalan her eleman `RESTYLE_SELF` ipucu alıyor. Değeri Stylo hesaplıyor: yeniden stillenen eleman eşleşmede geçiş kuralını saatin anındaki değerle alıyor. Hasar ve artımlı yerleşim, bir stil değişikliğinin zaten izlediği yoldan. "Bekliyor"dan "çalışıyor"a geçiş yazılmadı: Erk olay göndermiyor (`transitionstart` yok), değer iki durumda da saatten |
| `may_have_animations` | Artık hep evet. Eşleşme geçiş kuralını yalnızca bu evet derken istiyor; geçişteki eleman yeniden stillenirken de, sıfırdan stillenirken (kâhin) de saatin anındaki değeri almalı. Bedeli eleman başına kümede bir arama: B1, B2, B3 bu dalda (yayın, geliştirme makinesi) medyan 19,80 / 30,80 / 7,71 ms; B1 #111'in koşusunda 30,86 ms'ydi, fark makinenin gürültüsü, gerileme görünmüyor |
| Kimlik | Stylo kümeyi `OpaqueNode`'la, yani arena yuvasıyla anahtarlıyor. Yuvası başka bir düğüme geçen (aynı karede silinip yerine gelen), artık stillenmeyen (`display: none` içinde, silinmiş) elemanın kümesi siliniyor; yeni belge (`changes.everything`) kümeyi boşaltıyor. Tarayıcı da gösterilmeyen elemanın geçişini iptal ediyor |
| Görüntü alanı | Yeni görüntü alanı yeni bir restyler istiyor (medya sorguları); kesintisiz kareler gördüyse eskisinin kümesini devralıyor (`Restyler::taking_over`), geçiş yarıda kesilmiyor. Kare kaçırmış bir restyler'ınki alınmıyor: aradaki silinmeleri görmedi |
| Saat ve kare | Geçiş sürerken saat ilerleyince kare gerekiyor (`Page::set_time`), sayfanın "hiçbir şey değişmedi" kısa yolu restyle'ı atlamıyor, ve `next_tick` son turdan 16,67 ms sonrasını veriyor (imlecin yanıp sönmesiyle birlikte en yakını). Sözleşme §7 buna göre; yeni çağrı yok, sürüm değişmiyor. Bir stil değişikliğinin başlattığı geçiş, onu gösteren karenin hazırlandığı turun saatinde başlıyor |
| `@keyframes` | Denendi: Stylo servo kipinde `animation-name`'i olan elemanda animasyonu başlatıyor, ama ilerletmeyi (yineleme, bitiş) betik iş parçacığına bırakıyor; Erk'te yarım çalışırdı. Karar: UA stil sayfası `animation-name: none !important` (UA'nın önemli bildirimi sayfanınkini yener), hiçbir animasyon başlamıyor. Animasyonları getiren taş (M9) kuralı kaldıracak. `css-support`'ta yazılı |
| Reddedilen | Dört özelliği Erk'in kendisinin enterpole etmesi: Stylo CSS Transitions'ı zaten izliyor (tersine dönme, kısaltma katsayısı, gecikme, `steps()`), ikinci bir hesap ondan kayardı |
| Testler | `erk-style/tests/transitions.rs` (her karede bütün stiller aynı andaki kâhinle karşılaştırılıyor): `a_colour_goes_from_the_old_value_to_the_new_on_the_hosts_clock`, `a_frame_with_nothing_changed_still_moves_a_transition`, `opacity_and_transform_follow_their_timing_functions`, `the_standard_curves_shape_the_value_between_the_ends`, `a_delay_holds_the_old_value_until_the_transition_starts`, `going_back_halfway_turns_the_transition_around_from_where_it_is`, `a_transition_ends_when_its_element_stops_being_shown`, `a_removed_elements_transition_does_not_pass_to_the_next_in_its_place`, `an_element_put_in_a_removed_ones_place_in_the_same_frame_starts_afresh`, `a_new_document_starts_without_the_old_ones_transitions`, `keyframe_animations_do_not_run_yet`. Motor: `a_transition_asks_for_frames_on_the_hosts_clock_until_it_ends` (kare isteği, `next_tick`, duran saat, görüntü alanı değişimi, her karede `verify`) |
| Mutasyonlar | 21 mutasyonun 21'i yakalandı: bitişin işaretlenmemesi, iptallerin tutulması, 200 ms erken bitiş, saatin yanlış birimi, ipucunun verilmemesi, yuvası geçen elemanın kümesinin, stillenmeyen elemanın kümesinin, eski belgenin kümesinin tutulması, hiç "sürüyor" denmemesi, görüntü alanında kümenin düşmesi, Stylo'ya boş küme, eşleşmenin geçiş kuralını atlaması, sessiz karenin restyle'ı atlaması, saatin kare istememesi, duran saatin kare istemesi, yarı hızda ya da hiç `next_tick`, restyler'ın saati görmemesi, kâhinin geçişleri yok sayması, yeniden boyutlanmada restyler'ın baştan kurulması, `@keyframes`'in susturulmaması. İlk turda ikisi kaçtı: erken bitişi hiçbir test bitişe yakın bir anda yoklamıyordu (renk testine bitişten 10 ms önceki kare eklendi); yuvası geçen elemanın kümesini, silme ile yeni eleman ayrı karelerde olduğu için başka bir yol (stillenmeyenin silinmesi) zaten temizliyordu (silme ve eklemeyi aynı karede yapan test eklendi; ilk yazılışında arena önce silinen metin düğümünün yuvasını verdi, eleman boş yapıldı). Tekrarlanan bir silme işareti (yürüyüşte silinen düğümün yuvası) hiçbir testle ayırt edilemediği için kaldırıldı: aynı işi traversal sonrası temizlik yapıyor |

İkinci PR: altın görüntüler, fuzz ve ölçüm.

| Konu | Not |
|---|---|
| Altın görüntüler | `crates/erk/tests/transitions.rs`, başsız `App` ile (TodoMVC'nin altın testi gibi, gömülü yazı tipleri): yedi kutu maviden kırmızıya, her biri bir eğriyle (`linear`, `ease`, `ease-in`, `ease-out`, `ease-in-out`, `steps(4, end)`, `cubic-bezier(0.1, 0.7, 0.3, 1)`), solan bir kutu (`opacity`), kayıp dönen bir kutu (`transform`), renk değiştiren bir paragraf (`color`); hepsi bir saniye. Geçişler 100 ms'de başlıyor; 250, 500 ve 750 ms'deki kareler altın görüntü (`transitions-250ms`, `-500ms`, `-750ms`). Başlangıç karesi değişiklikten önceki kareyle, bitiş karesi sayfanın baştan yeni değerlerle çizilmişiyle piksel piksel aynı; her karede `verify_frame`. Görüntüler gözle de denetlendi: 250 ms'de `ease-in` ve `ease-in-out` hâlâ maviye yakın, `ease-out` ve `cubic-bezier` öne geçmiş, `steps(4)` doğrusalla aynı basamakta |
| Fuzz | Yorumlayıcı (`tests/script/`): değerlere geçişli iki satır içi stil (biri yerleşimi de değiştiriyor, biri gecikmeli ve basamaklı), özelliklere `transition` ve `opacity`, sayfalara sınıfla, fareyle ve odakla geçiş başlatan bir sayfa. Saat artık her tikte 16 ms değil: 16 ms, hiç (duran saat), 1 ms ya da 40 ms (geçişin sonunu atlayan sıçrama). Sabit tohumlu testte betiklerin yarısı her şeyin geçiş yaptığı bir sayfada (`* { transition: all 120ms linear }`), bütün elemanların geçişi başlamışken başlıyor. `FOUND`'daki betiklerin başlangıç sayfası değişmedi: buldukları hatalar o sayfada |
| Fuzz'ın kasıtlı ihlalleri | İlk kurulumda (geçiş sayfası, ama geçişsiz başlayan betikler) kâhinin geçişleri yok saymasını bile yakalamadı: bir betiğin geçiş başlatan değişikliği yapıp ardından geçiş sürerken tiklemesi çok seyrek. Elle denemede aynı ihlal ilk geçiş karesinde görünüyordu (`PushOpacity(0.8)` ile `0.5`). Betikler geçişler sürerken başlayınca: kâhinin geçişleri yok sayması ve sessiz karenin restyle'ı atlaması yakalandı. Bitmeyen geçiş, stillenmeyen elemanın ve yuvası geçen elemanın kümesini tutmak kâhinle ayırt edilemiyor: kâhin aynı (yanlış) kümenin kopyasını görüyor, ve bitmeyen geçişin değeri zaten son değerde. Üçünü de ilk PR'ın `erk-style` testleri yakalıyor |
| Altın testin kasıtlı ihlalleri | Restyler'ın saati görmemesi, saatin iki kat hızlı işlemesi, saatin tek başına kare istememesi: üçü de yakalandı |
| B18 | B1'in sayfasında (10 bin eleman) 100 satır bir dakika boyunca solarken, başka hiçbir şey değişmeden. Yayın derlemesi, geliştirme makinesi, aynı oturumda: B18 medyan 19,57 ms, p95 22,67 ms; stil 9,37 ms, yerleşim 0, liste 5,41 ms, raster 4,48 ms; 500 eleman yeniden stilleniyor (100 satır ve çocukları: saydamlık değişen satırın çocukları da yeniden basamaklanıyor). B13 (tek elemanın satır içi rengi) 17,73 ms, stili 8,19 ms; B1 32,15 ms. Açık sorunun cevabı: geçişteki düğümlerin kare başına maliyeti düğüm sayısından çok restyle'ın 10 bin elemanlık sayfadaki sabit tabanından geliyor (bir elemanı stillemek bile ~8 ms); 500 düğümün geçişi bunun üstüne ~1–2 ms ekliyor. Taban M5.13'ün ölçümleriyle birlikte ele alınacak |
| Taşın kabulü | Dört özellik, standart eğriler, host'un saati ve belirli zamanlarda altın görüntüler: kutusu işaretlendi |

### M5.13

İlk PR: ölçüm (B16).

| Konu | Not |
|---|---|
| Araç | `crates/erk/examples/memory.rs` (B16). dhat 0.3.3 global ayırıcı (`dhat::Alloc`, `unsafe` istemiyor: `erk`'in `forbid`'i yerinde) ve profili okumak için `serde_json`, ikisi de dev-dependency: hiçbir host'a ve ikiliye gitmiyor; lisanslar (MIT, Apache-2.0) listede. Sayfalar 2026-10-12'nin sayfaları (`examples/m2-demo.html`, `examples/erk-10000.html`), 800×600, pencere yok, CPU raster'ı, gömülü yazı tipleri. Adımlar: uygulama, sayfa ayrıştırıldı, ilk kare, 30 tık kaydırma, boşta 10 tur; her adımda canlı ve tepe yığın. Sonunda canlı yığın ayırma yerine göre: çağrı yığınında ayırmadan dışarı ilk tanınan crate (kapsayıcılar, `std` ve dhat sayılmıyor). Bölüm satır tabloları ister: `CARGO_PROFILE_RELEASE_DEBUG=line-tables-only` |
| Yığın, sayfa sayfa | Küçük sayfa (104 eleman): ilk karede 7,7 MB, boşta 7,6 MB, tepe 9,6 MB. Kartlı sayfa (30 008 eleman): ayrıştırmadan sonra 18,3 MB, ilk karede 437,1 MB, boşta 437,1 MB, tepe 446,6 MB; eleman başına 14,9 KB. Kaydırma ve boşta bekleme yığını büyütmüyor |
| Kartlı sayfanın bölümü | Erk'in yerleşimi 246,6 MB (%56), Parley ve yazı tipleri 120,4 MB (%28), Erk'in metni 31,6 MB (%7), DOM 17,9 MB (%4), erk-style'ın yuvaları 9,1 MB, motorun geri kalanı 6,2 MB, raster 3,7 MB, display list 1,1 MB, Stylo 0,2 MB |
| En büyük kalemler | `layout::Builder::full`'un düğüm dizisi 221,6 MB, tek blok: arenanın her yuvası (`reserved`: kapasite + %25 + 64) için bir `LayoutNode`, 2064 bayt (`Style` 488, `Option<InlineLayout>` 368, Taffy'nin önbelleği 384, `Option<Paragraph>` 288, iki `Layout` 184). Paragrafın Parley düzeni: oluşturulurken (`push_cluster` 32,8 MB, glifler 13,4 MB), `shape_text`'in kopyası (19,2 MB), yerleşimin kopyası (`layout` kapanışı, 19,2 MB) ve satırları: üç kopya. DOM'un arenası 15 MB tek blok |
| Küçük sayfanın bölümü | Raster 3,7 MB (kare boyunda iki tampon, 1,83 MB'lık), Erk'in yerleşimi 1,7 MB (yerleşimin boş yuvaları, 1,62 MB tek blok), motorun geri kalanı 1,3 MB (yazı tiplerinin raster tablolarına kopyası: `table_updates` her yüzün baytlarını `to_vec` ile kopyalıyor, 1,2 MB), Stylo 0,3 MB |
| Süreç (kabuk, 2026-11-23) | Yayın kabuğu, ilk kareden sonra bellek oturunca: `m2-demo.html` CPU 46,4 MB çalışma kümesi / 27,5 MB özel, GPU 198,3 / 345,8 MB; `erk-10000.html` CPU 493,6 / 482,9 MB, GPU 644,1 / 802,0 MB. 2026-10-12'ye göre küçük sayfa CPU'da 23,7'den 27,5 MB'a çıkmış (aradaki taşlar: erişilebilirlik, formlar, geçişler; ayrıştırılmadı) |
| Okuma | Kartlı sayfada özel belleğin %90'ı yığın: hedef (eleman başına 3–4 KB) yerleşim düğümünden ve paragraf kopyalarından geçiyor. Küçük sayfada tersi: 27,5 MB'ın 7,6 MB'ı yığın, 12–14 MB hedefi yığın dışını (iş parçacığı yığınları, sistem yazı tiplerinin taranması: B16 gömülü yazı tipleriyle, kabuk sistemin yazı tipleriyle; pencere tamponları, ayırıcı) ölçmeden tutmaz. GPU yolu sayfadan bağımsız ~320 MB ekliyor |
| M5.12'nin UA kuralı | `animation-name: none !important` her elemanın UI yapısını kopyalatıyor mu diye bakıldı: küçük sayfada 0,03 MB, kartlı sayfada 0,004 MB; kopya Stylo'nun stil paylaşımıyla paylaşılıyor. Düzeltme gerekmiyor |
| Gömülü hedefin önerileri (2026-11-05) | Ölçümle ilk değerlendirme. **Stylo'yu çatallamak:** RAM için gerekçesi yok, Stylo'nun payı 0,2–0,3 MB; ikili boyutu için ayrı bir karar olarak kalıyor. **Önbellekleri kısmak:** Erk'in ağır olanları önbellek değil, tutulan yerleşim ağacı ve paragraf kopyaları; kısmak değil tekilleştirmek (2. ve 3. PR). **winit'i bırakmak:** küçük sayfanın yığın dışı payı ölçülünce (4. PR) karar; bugün winit'in payı görünmüyor. **CPU mu GPU mu:** Windows'ta GPU yolu ~320 MB ekliyor; paylaşımlı belleği olan kartta bu doğrudan sistem RAM'i, karar cihazda ölçülerek |

İkinci PR: yerleşim düğümü.

| Konu | Not |
|---|---|
| Değişiklik | `LayoutNode` artık bir işaretçi: `Option<Box<BoxData>>`, alanlar `BoxData`'da. Okuma (`Deref`) boş bir yuvada iş parçacığının boş kutusunu gösteriyor, yazma (`DerefMut`) kutuyu ilk yazışta açıyor; bu yüzden düğümün alanlarına erişen yüzlerce satır değişmedi, yalnızca kutunun kurulduğu iki yer (`LayoutNode::new`). Boş kutu iş parçacığı başına bir kez yapılıp tutuluyor (`Box::leak`): Taffy'nin `calc()` uzunlukları işaretçi, kutu iş parçacıkları arasında paylaşılamıyor (`static` derlenmedi) |
| Tuzak | Arena büyüyünce (`grow`) bütün yuvaları gezip çocuk indekslerini kaydıran döngü, `DerefMut` yüzünden her boş yuvaya bir kutu açardı: yalnızca yazılmış yuvaları geziyor (`LayoutNode::written`). Başka bir döngü boş yuvaya yazmıyor: yerleşimden sonraki geçişler ya ağacı izliyor ya `in_tree`'ye ya da yalnızca paragrafa bakıyor; bunu B16 da gösteriyor |
| B16 | Kartlı sayfa: canlı yığın 437,1 MB'tan 275,3 MB'a (−161,8 MB), eleman başına 14,9 KB'tan 9,4 KB'a; Erk'in yerleşimi 246,6 MB'tan 84,9 MB'a. Küçük sayfa: 7,6 MB'tan 6,2 MB'a, yerleşim 1,7 MB'tan 0,3 MB'a. Kalan 84,9 MB ağaçtaki ~41 bin kutu (2064 bayt): paragrafa özgü alanları (`Paragraph`, `InlineLayout`, sonuç, seçenek etiketleri; ~800 bayt) ayrı bir kutuya almak paragraf olmayan kutularda ~16 MB daha kazandırır, paragraf kopyalarının PR'ından sonra ölçülerek |
| Kare süresi | Makine bu oturumda çok gürültülü (CPU yükü %65, Chrome açık): aynı senaryo turdan tura 2–3 kat oynuyor, bu değişikliğin dokunmadığı aşamalar da (B15'in raster'ı 9,9–24,4 ms). Dal ve main sırayla iki kez ölçüldü. Sakin turda B1 dal 28,68 / main 28,16 ms (p95 37,60 / 31,44). B14'te (sayfanın açılışı) dalın yerleşim aşaması main'in ~2 katı, ama aynı turda dokunulmayan stil aşaması da ~1,8 katı: fark yükü izliyor, ölçülebilir bir gerileme görülmedi. Kesin karşılaştırma sakin bir makinede, bellek bütçesiyle birlikte (M5.13-F) |
| Testler | `only_the_slots_that_make_a_box_hold_one`: metin ve boşluk, `display: none` içindeki eleman ve arenanın büyüme payı kutu tutmuyor, kutu tutan her yuva ağaçta. `room_made_for_the_arena_holds_no_box`: arena büyüyünce araya giren yuvalar boş, kutu sayısı aynı, anonim kutuları tutan blok onları taşındıkları yerde adlandırıyor. Yerleşimin doğruluğu kâhinle (bütün workspace testleri, fuzz) |
| Mutasyonlar | 4 mutasyonun 4'ü yakalandı: `grow`'un her yuvaya yazması, her yuvanın kutuyla yapılması, büyüme payının kutuyla yapılması, çocukların kaydırılmaması. İlk turda sonuncusu kaçtı: test anonim kutunun çocuklarına bakıyordu (elemanlar, zaten kaymıyorlar); test anonim kutuları tutan bloğun çocuk listesini denetleyecek biçimde güçlendirildi |

Üçüncü PR: Electron ve Chrome'la karşılaştırma.

| Konu | Not |
|---|---|
| Araç | `tests/memory-compare/compare.ps1`: Erk'in yayın kabuğu, Chrome (yeni bir profille uygulama penceresi) ve Electron (`electron/main.js`: menüsüz tek bir 800×600 pencere) aynı iki sayfayı (`examples/m2-demo.html`, `examples/erk-10000.html`) GPU açık ve kapalı açıyor (Erk `--cpu`, Chrome `--disable-gpu`, Electron `app.disableHardwareAcceleration()`). Bellek oturunca (özel bellek üç saniyede 1 MB'tan az oynuyor, en çok 40 saniye) bütün süreç ağacının özel belleği ve çalışma kümesi toplanıyor, sonra ağaç durduruluyor. Tablo, Erk/Electron oranları ve en kötü senaryonun %50 çıtasına karşı sonucu yazılıyor; ham ölçümler `target/memory-compare.json`'a, `-From` ile yeniden raporlanıyor. Electron 45.4.1 (`electron/package.json`'da sabit, `node_modules` depoda değil; proje sahibinin onayıyla indirildi), Chrome 157.0.8103.52. Elle koşuyor (Chrome referans görüntülerinin yakalanması gibi): pencere açıyor, Electron Erk'in bağımlılığı değil. Electron bir JS motoru taşıyor ama Erk'in değil: Cargo çalışma alanının dışında, yalnızca bu ölçümde; `check-no-js-engine.sh` Erk'in kilit dosyalarını denetliyor |
| Yöntem notu | Chrome ve Electron'da paylaşılan bellek (eşlenmiş dosyalar, süreçler arası paylaşılan bölümler) özel belleğe girmiyor, çalışma kümesinde süreç başına sayılıyor: iki sayı birlikte okunur. Üçü de aynı yöntemle |
| İlk ölçüm (2026-11-23, main 6d55480) | `m2-demo.html` GPU açık: Erk 366,6 MB özel / 227,5 MB çalışma kümesi, Electron 149,4 / 331,2, Chrome 292,1 / 523,5. GPU kapalı: Erk 28,0 / 57,5, Electron 103,6 / 294,5, Chrome 221,7 / 514,6. `erk-10000.html` GPU açık: Erk 641,3 / 492,3, Electron 222,7 / 400,3, Chrome 391,4 / 678,3. GPU kapalı: Erk 328,3 / 347,9, Electron 206,2 / 390,7, Chrome 367,8 / 715,1. Süreç sayısı: Erk 2, Electron 4, Chrome 7–14 |
| Oranlar | Erk / Electron, özel bellek: küçük sayfa GPU açık %245, kapalı %27; kartlı sayfa GPU açık %288, kapalı %159. En kötü senaryo %288: çıta (%50) tutmuyor. Yalnızca küçük sayfanın CPU yolu çıtanın altında |
| Okuma | İki ayrı sorun. GPU yolu sayfadan bağımsız ~320–340 MB ekliyor; Electron'da GPU'yu açmanın farkı ~45 MB (küçük sayfa), ~16 MB (kartlı). Kartlı sayfada CPU yolu bile Electron'un %159'u: Chromium 30 bin elemanı bütün süreçleriyle ~206 MB'ta tutuyor, Erk'in yığını tek başına 275 MB. Çıta için kartlı sayfada Erk ~100–110 MB'a inmeli |
| GPU denemesi (ayrı PR) | Erk wgpu cihazını varsayılanla açıyor (`DeviceDescriptor::default()`: `MemoryHints::Performance`, ayırıcı büyük bloklar alıyor). `MemoryHints::MemoryUsage` ile, aynı gün, yalnızca Erk: küçük sayfa GPU yolu 345,8'den 52,9 MB'a (Electron'un %35'i), kartlı sayfa 802,0'dan 473,9 MB'a (%213). Kare süresine etkisi ölçülmeden alınmıyor: sonraki PR |
| Sıra | 1. GPU bellek ipucu (kare süresiyle). 2. Paragrafın tek kopyası (~150 MB metin). 3. Kalan yerleşim kutuları (84,9 MB) ve GPU yolunun kalan ~145 MB'ı. Karşılaştırma her adımdan sonra yeniden koşar |

Dördüncü PR: GPU bellek ipucu.

| Konu | Not |
|---|---|
| Değişiklik | wgpu cihazı `MemoryHints::MemoryUsage` ile açılıyor (`gpu::device_descriptor`); varsayılan `Performance` ayırıcıya GPU belleğini büyük bloklarla önden aldırıyor. Erk'in GPU yolu görüntü alanı boyunda bir kareyi şeritlerden boyuyor: blokların hızı gerekmiyor |
| Bellek (kabuk, DX12, aynı gün, iki tur, sekizinci saniyede) | `m2-demo.html`: `Performance` 343,2 / 343,7 MB özel, `MemoryUsage` 180,5 / 180,9 MB. `erk-10000.html`: 641,1 / 641,2 MB'a karşı 476,2 / 484,1 MB. İki sayfada da ~163 MB az |
| Düzeltme | Üçüncü PR'ın notundaki ilk deneme ("345,8'den 52,9 MB'a") yanlıştı: o ölçümde GPU yolu açılmamış, kabuk CPU'ya düşmüş olmalı (52,9 MB, CPU yolunun 24,8 MB'ına yakın). Bu PR'ın ölçümü saniye saniye izlenerek tekrarlandı: bellek üçüncü saniyede oturuyor ve oynamıyor |
| Kare süresi | `measure --paint --gpu` (aynı cihaz kurulumu, pencere yok, bu makinede Vulkan), üç tur, 120 boyama: `m2-demo.html` medyan `Performance` 7,02 / 5,01 / 7,64 ms, `MemoryUsage` 5,29 / 5,81 / 5,96 ms; `erk-10000.html` 4,02 / 2,98 / 3,87'ye karşı 3,29 / 3,33 / 4,57 ms. Fark gürültünün içinde, gerileme yok. İlk A/B turu geçersizdi (yama uygulanmamıştı: iki taraf da `Performance` koştu); aynı ayarla bile kartlı sayfanın medyanı 5,0–22,2 ms oynadı |
| Karşılaştırma aracının düzeltmesi | Windows süreç kimliklerini yeniden kullanıyor: ebeveyni kapanmış süreçler (masaüstü uygulamaları) eski ebeveynin kimliğini taşıyor, Erk o kimliği alınca ağacına sayılıyordu (bir koşuda 12 süreç, 650 MB). Ağaca artık yalnızca kökten sonra başlayan süreçler giriyor. Üçüncü PR'ın tablosu bundan etkilenmemiş: Erk'in satırlarının hepsi 2 süreç (kendisi ve `conhost.exe`) |
| Karşılaştırma (bu PR, düzeltilmiş araçla) | `m2-demo.html` GPU açık: Erk 183,7 MB, Electron 135,9, Chrome 277,2 (Erk/Electron %135); kapalı: 27,6 / 106,2 / 226,2 (%26). `erk-10000.html` GPU açık: 476,1 / 221,9 / 396,4 (%214); kapalı: 331,2 / 201,2 / 371,4 (%165). En kötü senaryo %288'den %214'e; çıta (%50) tutmuyor |
| Kalan | GPU yolu CPU yolunun üstüne hâlâ ~150 MB ekliyor (Electron'da 16–30 MB): wgpu ve sürücünün geri kalanı, vello_hybrid'in tamponları, DX12 ile Vulkan ayrı ayrı ölçülecek. Kartlı sayfanın yığını (275 MB) en kötü senaryonun ikinci yarısı: paragraf kopyaları sıradaki PR |
| Test | `the_device_asks_for_memory_before_speed`: cihazın tanımı bellek ipucunu taşıyor; `Performance`'a geri döndürülünce kırılıyor (mutasyon yakalandı) |

Beşinci PR: paragrafın satırları tek kopya.

| Konu | Not |
|---|---|
| Değişiklik | Şekil önbelleği paragrafın kırılmamış düzeni yerine satırlara kırılmış düzeni (`InlineLayout`) tutuyor, bir `Arc` içinde; kutu (`shaped`) ve çizilen metin (`ShapedText::layout`) aynı `Arc`'ı paylaşıyor. Aynı genişlikte ve aynı atom boyutlarıyla yeniden yerleşen kutu düzeni kopyasız geri alıyor; başka bir genişlikte kopya yeniden kırılıyor. Parley buna izin veriyor (`break_lines` iki yana yaslamayı geri alıp satırları siliyor); Erk'in kendi `break_lines`'ı asılı kenarlar için zaten aynı düzeni döngüde yeniden kırıyordu |
| İki yana yaslama | Testin ilk hali buldu: Parley yaslanmış satırın boşluklarını genişletip yeniden kırmadan önce daraltıyor, toplam tam değil; glifler yeni bir düzeninkinden ~0,00002 px kayıyordu, kâhin bunu görür. Yaslanmış paragraflar kırılmamış düzeni de tutuyor (`ShapedEntry::unbroken`); diğer hizalamalar yalnızca bütün satırları kaydırıyor ve tam yeniden kırılıyor (test başa, ortaya, sona ve iki yana yaslamayı deniyor). Reddedilen: yaslanmış paragrafı her genişlik değişiminde yeniden şekillemek; yaslanmış metin seyrek, kopyası şekillemekten ucuz |
| B16 | Kartlı sayfa: canlı yığın 275,3 MB'tan 213,5 MB'a, eleman başına 9,4 KB'tan 7,3 KB'a; Parley'nin payı 120,4 MB'tan 61,5 MB'a. Küçük sayfa 6,2 MB'tan 6,1 MB'a |
| Karşılaştırma | `m2-demo.html` GPU açık: Erk 180,7 MB, Electron 112,6, Chrome 253,6 (%160); kapalı: 27,7 / 104,1 / 207,4 (%27). `erk-10000.html` GPU açık: 398,8 / 191,4 / 346,3 (%208); kapalı: 260,5 / 174,5 / 316,8 (%149). Erk'in kartlı sayfası 476,1'den 398,8'e, 331,2'den 260,5 MB'a indi; Electron bu turda da 20–30 MB az ölçüldü, oran %214'ten %208'e. Çıta (%50) tutmuyor |
| Önbelleğin ömrü | Önbellek bir karede yeniden yerleşmeyen kutuların girdisini kare sonunda atıyor (`end_frame`); sonradan genişlik değişirse o paragraflar yeniden şekilleniyor. Bu PR bunu değiştirmiyor; paylaşımla girdiyi tutmanın maliyeti artık yalnızca `Paragraph`'ın kopyası, M5.13'ün kalan işiyle birlikte ölçülecek |
| Mutasyonlar | 5 mutasyonun 5'i yakalandı: isabette genişliğin yok sayılması, atomların yok sayılması, yaslanmış paragrafın kırılmış düzenden yeniden kırılması, isabetin kopya vermesi, çizilen metnin kutunun düzenini kopyalaması |
| Testler | `a_paragraph_laid_out_alike_again_is_the_layout_it_had`, `a_kept_paragraph_broken_at_another_width_is_broken_as_if_new`, `a_paragraph_s_lines_are_held_once`, `an_atomic_inline_grown_taller_makes_its_line_taller` |
| Kalan | Kartlı sayfanın yığını 213,5 MB: yerleşim kutuları 67,7 MB, Parley 61,5 MB (tek kopya: glifler, kümeler, satırlar), Erk'in metni 45,9 MB (`Paragraph` kutuda ve önbellekte, `ShapedText`'in metin ve kaynak kopyaları). GPU yolunun ~140 MB'ı |

Altıncı PR: şekil önbelleği kutunun paragrafını tutuyor.

| Konu | Not |
|---|---|
| Bulgu | Beşinci PR'dan sonra B16 kartlı sayfada Erk'in metin kodunun altında 45,9 MB buldu; çoğu metin değildi. Şekil önbelleğinin tablosu 20 MB tek blok: girdi başına 632 bayt (`Paragraph` 288, satır içi `Option<Layout>` 280), tablonun boş yuvalarıyla 20 bin girdiye 32 bin yuva. Her paragrafta bütün metni kaplayan bir stil aralığı (305 bayt, 6,1 MB): metin dilini en yakın `lang`'dan alıyor, paragrafın taban stili hiç almıyordu, `<html lang>`'lı bir sayfada ikisi hiç eşleşmiyordu |
| Değişiklik | Kutu ve önbellek paragrafı bir `Arc` içinde paylaşıyor (`LayoutNode`'daki alan 288 bayttan 8'e); eşit bir paragrafla yeniden kurulan kutunun paragrafını önbellek alıyor, eskisi düşüyor. Yaslanmış paragrafın kırılmamış düzeni kutuda (`Box`). Önbelleksiz şekillendirme (`shape`: seçim kutusunun etiketleri, seçicinin satırları) ile kalıcı kutununki (`shape_kept`) ayrıldı. Taban stil bloğun dilini alıyor (`TextStyle::in_language`); CSS'te de kök satır içi kutunun dili bloğunki |
| WPT'nin bulduğu | CI'da `css/css-text/hyphens/hyphens-shaping-001.html` PASS'ten FAIL'e düştü. Satır kutularını strut'la boyutlandıran yol (CSS 2 §10.8) yalnızca atom, yükseltilmiş metin ya da stil aralığı olan paragraflarda çalışıyor: Parley 0.11 bir satıra son koşusunun yüksekliğini veriyor. `lang`'lı belgede eskiden her metinli paragrafın aralığı vardı, yol hep çalışıyordu; testte `&shy;`'nin saydam aralığı var, referansta artık yok, ikisi farklı boyutlandı. Düzeltme: dili olan metin de bu yoldan geçiyor (dile özgü yedek yazı tipleri, aralıklar gibi, başka ölçülerde yazı tipi getirebilir); çizim eskisiyle aynı, 3498 sonuç tabanla eşleşiyor. Reddedilen: yolu her paragrafta çalıştırmak; strut tek düze metinde Parley'nin yüksekliğinden farklı, denendi ve 15'ten fazla WPT testi düştü (`block-non-replaced-height-013`, flexbox `gap-007`, `position-relative-003` ...). Yolun koşulu bir geçici çözüm olarak kalıyor: aralıklı ve aralıksız aynı metnin farklı boyutlanması `lang`'sız belgelerde de var; Parley'nin satır yüksekliği düzelince yol herkes için açılabilir |
| B16 | Kartlı sayfa: canlı yığın 213,5 MB'tan 184,3 MB'a, eleman başına 7,3 KB'tan 6,3 KB'a. Erk'in metni 45,9 MB'tan 13,6 MB'a; Parley 61,5 MB'tan 67,6 MB'a ve yerleşim 67,7 MB'tan 65,5 MB'a: paylaşılan ayırmalar artık başka bir yerden sayılıyor. Küçük sayfa 6,1 MB'tan 6,0 MB'a |
| Karşılaştırma | `m2-demo.html` GPU açık: Erk 182,0 MB, Electron 139,8, Chrome 286,6 (%130); kapalı: 26,8 / 104,9 / 255,8 (%26). `erk-10000.html` GPU açık: 381,8 / 221,1 / 393,5 (%173); kapalı: 229,5 / 205,6 / 339,3 (%112). Erk'in kartlı sayfası 398,8'den 381,8'e, 260,5'ten 229,5 MB'a. Electron turdan tura 190–220 MB oynuyor; oran bu yüzden Erk'in düşüşünden fazla oynuyor. Çıta (%50) tutmuyor |
| Mutasyonlar | 6 mutasyonun 6'sı yakalandı: taban stilin dilsiz kalması, önbelleğin paragrafın kopyasını tutması, isabette eski paragrafın kalması, kırılmamış düzenin girdide satır içi durması, kutunun paragrafının paylaşılmaması (yerleşim testi), yaslanmış paragrafın kırılmış düzenden yeniden kırılması |
| Testler | `text_in_its_block_s_language_needs_no_styled_range`, `the_cache_holds_the_paragraph_its_box_holds`, `a_shape_cache_entry_is_small` (girdi en çok 96 bayt), `a_paragraph_s_lines_are_held_once` paragrafı da denetliyor |
| Açık soru | Yığın dışı pay: kartlı sayfada CPU yolunda özel bellek 229,5 MB, yığın 184,3 MB; aradaki ~45 MB (yazı tipi tabloları, çerçeve tamponu, ayırıcının parçalanması) ölçülmedi. Ayırıcı değişikliği (`mimalloc` gibi) bir bağımlılık kararı, ölçümle birlikte |
| Kalan | Yerleşim kutuları (65,5 MB: `Style` 488 bayt ve Taffy önbelleği 384 bayt kutu başına), Parley (67,6 MB), GPU yolunun ~150 MB'ı |

Yedinci PR: aynı stildeki kutular tek Taffy stilini paylaşıyor.

| Konu | Not |
|---|---|
| Bulgu | Kutu 1424 bayt: Taffy `Style` 488, Taffy önbelleği 384, iki `Layout` 184, paragraf sonucu 104. Kartlı sayfanın ~30 bin kutusundan ~20 bini paragraf: paragrafa özgü alanları ayırmak yalnızca ~10 bin kutuya yarardı. Stylo benzer elemanlara aynı hesaplanmış stili veriyor: 50 kartlık bir sayfada 153 kutuya 5 kaynak stil, 4 farklı Taffy stili |
| Değişiklik | Kutunun stili `SharedStyle`: bir `Rc<Style>`, okuma stilin kendisi, yazma `Rc::make_mut` ile (paylaşılan stile yazmak önce o kutuya kopyasını verir, değişiklik başka kutuya ulaşmaz). Kurulumun sonunda (`Builder::share_styles`) bu karede kurulan her kutunun stili aynı hesaplanmış stilden kurulan kutularınkiyle karşılaştırılıyor, eşitse paylaşılıyor. `Arc` değil `Rc`: Taffy stili `Send` değil (`calc()` değerleri işaretçi), yerleşim kare iş parçacığında. Eşitlik hâlâ değerle: yeniden ama aynı kurulan kutu Taffy'nin önbelleğini tutuyor (`keep_unchanged`) |
| Reddedilen | Bütün kutuları birbiriyle karşılaştırmak: farklı stilli bir sayfada karesel. Farklı hesaplanmış stilden gelen eşit stiller (`html` ile `body` gibi) ayrı kalıyor; sayfa başına birkaç stil. Kareden kareye ortak bir stil tablosu tutmak: artımlı karede yeniden kurulan kutu eski kutularla paylaşamıyor, en çok yeniden kurulan kutu sayısı kadar kopya; tablonun ömrü (ölü girdiler) ayrı bir iş |
| B16 | Kartlı sayfa: canlı yığın 184,3 MB'tan 170,6 MB'a, eleman başına 6,3 KB'tan 5,8 KB'a; yerleşim 65,5 MB'tan 51,8 MB'a |
| Karşılaştırma | `m2-demo.html` GPU açık: Erk 182,0 MB, Electron 139,6, Chrome 282,6 (%130); kapalı: 27,2 / 108,4 / 255,7 (%25). `erk-10000.html` GPU açık: 362,3 / 224,9 / 398,1 (%161); kapalı: 217,3 / 205,2 / 366,6 (%106). Erk'in kartlı sayfası 381,8'den 362,3'e, 229,5'ten 217,3 MB'a. Çıta (%50) tutmuyor |
| Mutasyonlar | 4 mutasyonun 4'ü yakalandı: stillerin paylaşılmaması, paylaşılan stile yazmanın her kutuya ulaşması (`Rc::get_mut` ile), yalnızca kaynak stile göre değere bakmadan paylaşmak (dört yerleşim testi), eşitliğin yalnızca aynı ayırma olması. Sonuncusu ilk turda kaçtı: yalnızca performansı etkiliyor (yeniden kurulan kutu önbelleğini kaybeder) ve mevcut testlerin hiçbiri o yoldan geçmiyordu; eşitliği doğrudan sınayan test eklendi |
| Testler | `boxes_styled_alike_share_one_style`, `a_shared_style_changed_changes_one_box`, `equal_styles_held_apart_are_equal` |
| Kalan | Yerleşim 51,8 MB: kutu verisi (Taffy önbelleği 384 bayt kutu başına) ve `Layouts`'un yuva başına `Option<Layout>` dizisi (8,2 MB, metin düğümlerinin yuvaları dahil ~90 bin yuva). Parley 67,6 MB. GPU yolunun ~145 MB'ı, yığın dışında ~45 MB |

Sekizinci PR: GPU yolunun belleği; arka uçlar, adaptör ve görünüm bağlamaları.

| Konu | Not |
|---|---|
| Arka uçlar (kabuk, sekizinci saniye, iki tur, adaptör kabuğun logundan) | DX12 (NVIDIA GTX 1650): `m2-demo.html` 179,6 / 181,2 MB, `erk-10000.html` 381,9 / 366,8 MB. Vulkan (NVIDIA): 161,7 / 159,8 ve 347,5 / 345,0 MB. GL (wgpu'nun Windows GL yolu tümleşik Intel UHD'yi açıyor, adaptör seçilemiyor): 56,7 / 59,1 ve 246,2 / 241,8 MB |
| Adaptör | `PowerPreference::LowPower` DX12'de Intel'i açıyor: 173,6 / 364,0 MB, NVIDIA'nın 178,9 / 374,6'sıyla aynı. Fark adaptörde değil DX12'de. Boyama (`measure --paint --gpu`, 120 boyama medyanı) Intel'de 15,4 / 11,2 ms, NVIDIA'da 8,7 / 5,0: düşük güçlü adaptör hem kazandırmıyor hem yavaş, `HighPerformance` kalıyor. B15 (kaydırma) CPU'da boyuyor, adaptörden etkilenmiyor |
| Tuzak | GPU'nun soğuk açılışı bu makinede 4,5–11,7 s; sekizinci saniyede okunan bir koşu kabuk henüz CPU'dayken okunabiliyor. Bu PR'ın ölçümleri yalnızca logunda `drawing on the GPU` olan koşuları sayıyor ve on beşinci saniyede okuyor |
| Bulgu | wgpu DX12'de shader'ın gördüğü görünüm tanımlayıcı yığınını cihazın `max_non_sampler_bindings` limiti kadar açıyor; varsayılan limitlerle bir milyon tanımlayıcı, 32 MB, her pencerede |
| Değişiklik | Cihaz 65 536 görünüm bağlaması istiyor, adaptörünki daha azsa onunkini (böylece hiçbir adaptörde cihaz bu yüzden açılamaz hâle gelmez); diğer limitler wgpu'nun varsayılanı. vello_hybrid boru hattı başına birkaç doku ve tampon bağlıyor; kalan yer resimler için, 2 MB |
| Ölçüm (DX12, NVIDIA, on beşinci saniye, iki tur) | Bir milyon: 179,7 / 198,6 ve 370,2 / 369,4 MB. 65 536: 155,9 / 151,5 ve 343,5 / 351,2 MB. 4096: 150,6 / 149,6 ve 339,9 / 333,1 MB; 65 536'dan farkı gürültünün içinde (kuram: 2 MB) |
| Karşılaştırma | `m2-demo.html` GPU açık: Erk 152,6 MB, Electron 115,5, Chrome 299,1 (%132); kapalı: 26,9 / 103,2 / 235,2 (%26). `erk-10000.html` GPU açık: 333,4 / 191,9 / 352,6 (%174); kapalı: 217,7 / 176,9 / 302,7 (%123). Erk 182,0'dan 152,6'ya ve 362,3'ten 333,4 MB'a indi; Electron bu turda 191,9 MB ölçüldü (önceki turlar 205–225), oran bu yüzden %161'den %174'e çıktı. Çıta (%50) tutmuyor |
| Mutasyonlar | 3 mutasyonun 3'ü yakalandı: wgpu'nun varsayılan limiti, adaptörün limitinden fazlasını istemek, diğer limitleri adaptörünkinden almak. Sonuncusu ilk turda kaçtı: testin adaptörü varsayılan limitlerdeydi; testin adaptörüne daha büyük bir doku limiti verildi |
| Testler | `the_device_asks_for_few_view_bindings`; GPU modülünün boyayan testleri (resimler dahil) yeni limitle geçiyor |
| Kalan | DX12'nin GL'ye göre ~90 MB'ı (küçük sayfada 152,6'ya karşı ~57 MB): sürücünün ve D3D12 çalışma zamanının süreç başına payı. Açık soru: Windows'ta GL'yi seçenek olarak sunmak (adaptör seçilemiyor, wgpu'da GL ikinci sınıf) ya da iş uygulamalarında CPU yolunu varsayılan yapmak. Bu ürün kararı ölçümlerle birlikte sahibine sorulacak |

Dokuzuncu PR: GPU yolunda atlasa sığmayan resim (GL denemesinde bulunan çökme).

| Konu | Not |
|---|---|
| Bulgu | vello_hybrid her resmi 4096 × 4096'lık katmanlardan (en çok sekiz) oluşan bir atlasa koyuyor ve ayırmayı `unwrap` ediyor. Bir kenarı katmandan büyük resim (5000 × 20) ve atlas dolduğunda gelen resim raster iş parçacığını paniğe düşürüyordu. vello_cpu ikisini de çiziyor: fuzz, sağlamlık testleri ve altın görüntüler CPU yolunda olduğu için hiç görülmedi |
| Düzeltme | Katmandan büyük resim küçültülerek yükleniyor (`fitted`: biçim korunuyor, her yeni piksel kapladıklarının ortalaması), boyama dönüşümü oranla geri ölçekleniyor. Atlasta yer yoksa (vello_hybrid atlası dışarı açmıyor, önceden denenemiyor) yükleme hiçbir şeyi değiştirmeden paniğe düşüyor: yakalanıyor, resim çizilmiyor ve sayfa onu boyadıkça yeniden denenmiyor. Atlasta olmayan resim için boya temizleniyor: önceden önceki boya resmin alanını dolduruyordu |
| GL'nin resimleri | wgpu'nun GL arka ucu tek katmanlı dokuyu düz `TEXTURE_2D` yapıyor (wgpu #1614, #1574), vello_hybrid atlası dizi olarak örnekliyor: GL'de resim hiç çizilmiyor. GL seçeneğinin PR'ı iki katmanlı bir atlas istiyor |
| Mutasyonlar | 8 mutasyonun 8'i yakalandı; ortalamanın ikisi ilk turda kaçtı (testin değerleri tam bölünüyordu), değerler değiştirildi |

Onuncu PR: host pencereyi OpenGL'le çizdirebiliyor (sahibin kararı, 2026-11-24: "gl dene ama C++ bağımlılığı olmasın").

| Konu | Not |
|---|---|
| Seçenek | `Config::gl`, C'de `ERK_APP_GL` (ABI 20), kabukta `--gl`: GPU yolu yalnızca wgpu'nun GL arka ucuyla (`GL_BACKENDS`), Windows'ta WGL ve `opengl32.dll` üzerinden. ANGLE yok, yeni C/C++ bağımlılığı yok. GL yoksa pencere CPU'da çiziliyor (mevcut geri düşüş). `ERK_APP_CPU` üstün. Varsayılan değişmedi (DX12): GL tüm sayfayı 3–5 kat yavaş boyuyor ve Windows'ta wgpu'nun GL'i hangi adaptörü açacağını seçtirmiyor (bu makinede tümleşik Intel) |
| Resimler | wgpu'nun GL'i tek katmanlı dokuyu `TEXTURE_2D` yapıyor; vello_hybrid bunu yalnızca WebAssembly'de iki fiziksel katmanla aşıyor. GL'de atlas iki katmanla başlıyor (`on_backend`), ikisi de baştan yapıldığı için katman 1024 × 1024 (`GL_ATLAS_SIDE`). Daha büyük resim dokuzuncu PR'ın küçültülmüş kopyasından çiziliyor |
| Katman boyu (kabuk, GL, on beşinci saniye, iki tur) | 1024: `m2-demo.html` 62,2 / 66,4 MB, `erk-10000.html` 248,8 / 253,9 MB. 2048: 91,2 / 86,3 ve 273,3 / 276,1 MB. Varsayılan 4096 iki katmanda 128 MB tutardı. Reddedilen: 2048 (1024'ten büyük resimler keskin kalırdı, her sayfaya ~24 MB) |
| Bellek (kabuk, on beşinci saniye, iki tur) | DX12: 151,4 / 152,8 ve 330,1 / 331,2 MB. GL (1024): yukarıda. CPU: 25,4 / 25,2 ve 213,9 / 214,1 MB |
| Karşılaştırma (`compare.ps1 -Gl`) | `m2-demo.html` GPU açık: Erk 67,2 MB, Electron 117,0, Chrome 290,4 (%57; DX12'de %132). `erk-10000.html` GPU açık: 254,1 / 189,3 / 349,3 (%134; DX12'de %174). GPU kapalı: %25 ve %123. Çıta (%50) GL ile de tutmuyor: kartlı sayfada açığı artık yığın veriyor (CPU yolunda bile %123) |
| Testler | `gl_paints_what_the_cpu_paints`: tüm sayfa (resimler, gradyanlar, gölge, dönüşüm) GL'de CPU'yla aynı; bu makinede 144 000 pikselin 14'ü farklı (Vulkan'la aynı), 2 ölçekte hiçbiri. Linux CI'ı Mesa'nın GL'ini (llvmpipe, EGL) kuruyor ve testi orada zorunlu tutuyor; Windows'un WARP'ında ve macOS'ta GL yok, test bunu yazıp çıkıyor. `a_gl_atlas_starts_with_two_small_layers`; kabuğun `--gl` ayrıştırması |
| Mutasyonlar | 7 mutasyonun 7'si yakalandı: GL'de tek katman, katmanın küçültülmemesi, en çok bir katman, her arka uca GL'in atlası, cihazın arka ucu yok sayması (yalnızca GL'in çizim testi yakaladı: resimler eksik), `--gl`'in GL'siz ve CPU'da çizmesi. Pencerenin seçimi (`window.rs`) ve C bayrağının eşlemesi pencere gerektiriyor, testsiz; GL penceresi kabukta elle açıldı ve logu "Intel(R) UHD Graphics (Gl)" diyor |
| Karar | GL seçenek olarak kalıyor, varsayılan DX12 (sahibin kararı, 2026-11-25). GL bellekte DX12'den ~90 MB az, ama tam sayfayı 3–5 kat yavaş boyuyor ve adaptör seçilemiyor |

On birinci PR: Parley'in tutulan düzeninde kullanılmayan yer.

| Konu | Not |
|---|---|
| Bulgu | B16 kartlı sayfada (main, b694677) canlı yığının 170,7 MB'ının 67,6'sını Parley'e veriyordu: kümeler 32,8 MB (paragraf başına 1,6 KB, ~40 küme), glifler 13,4, satırlar 7,9 + 3,7 MB. Parley düzenin dizilerini şekillerken büyütüyor ve kullanmadığı kapasiteyi tutuyor; Erk düzeni şekil önbelleğinde kareler boyu saklıyor |
| Düzeltme | Yeni şekillenen düzen satırlarına kırıldıktan sonra kopyalanıyor (`Layout` `Clone`, `Vec::clone` uzunluğu kadar ayırıyor) ve kopya tutuluyor. Önbellekten gelen düzen zaten kopya. Reddedilen: Parley'in dizilerini daraltmak (alanlar `pub(crate)`, fork gerekir); düzeni hiç tutmamak (genişlik değişince yeniden şekillemek, #118'in kazancını geri verir) |
| Yığın (B16, kartlı sayfa) | 170,7 → 131,0 MB; Parley 67,6 → 27,9 MB. Eleman başına 5,8 → 4,5 KB |
| Süre (B14, sayfanın açılışı, sırayla iki tur) | Kopyayla 859 / 1532 ms, kopyasız 854 / 1573 ms (ikinci turda makine gürültülü); fark gürültünün içinde |
| Karşılaştırma (`compare.ps1`, DX12 ve `-Gl`) | `erk-10000.html` GPU kapalı: Erk 171,4 MB, Electron 198,8 (%86; önceki tur %123). GPU açık: DX12 293,9 / 222,0 (%132), GL 207,1 / 224,8 (%92). `m2-demo.html` GPU açık GL ile %48, DX12 ile %113; kapalı %26. Electron bu turda kartlı sayfada 222–225 MB ölçüldü (önceki tur 189–190): oranlar onunla da oynuyor. Çıta (%50) tutmuyor; Erk kartlı sayfada ilk kez Electron'un altında |
| Test | `crates/erk-ffi/tests/text_memory.rs`, `a_laid_out_card_keeps_little`: sayaçlı global ayırıcıyla (ayrı test ikilisi, sayaç yalnızca bu testin) kartlı sayfa gibi 500 ve 1500 kartlık iki sayfanın canlı yığın farkından kart başı pay. 19 477 bayt (kopyasız 27 685), sınır 20 KB. M5.13-F'nin bütçesi değil (o B16'nın kalıcı belleği, `.github/memory-budget.txt`), bu düzeltmenin muhafızı |
| Mutasyonlar | 2 mutasyonun 2'si yakalandı: yeni düzenin kopyalanmaması, yalnızca önbellekten gelenin kopyalanması |
| Kalan | Kartlı sayfanın yığını 131 MB: Erk'in yerleşimi 51,8 (`BoxData` 944 bayt × 30 004: Taffy önbelleği 384, iki `Layout` 184, paragrafın sonucu 104, seyrek alanlar ~116), Parley 27,9, DOM 17,9 (arenanın 15 MB'lık tek bloğu), Erk'in metni 13,6 |

On ikinci PR: yerleşimin sonucu yuvalar için değil kutular için yer tutuyor.

| Konu | Not |
|---|---|
| Bulgu | `Layouts` arenanın her yuvası için bir `Option<Layout>` (96 bayt), metin, anonim paragraf listesi ve resim tutuyordu: yuva başına 136 bayt. Yuvaların çoğunun kutusu yok (metin düğümleri, öğeler arasındaki boşluk): kartlı sayfada ~90 000 yuva, 30 000 kutu; 11,7 MB yuvalara gidiyordu (B16: 8,24 MB `nodes`, 2,06 MB `anonymous`, `text` ve `images` 0,7'şer) |
| Değişiklik | Yuva kutusunun sırasını tutuyor (`at`, 4 bayt, `NO_BOX`); kutular (`LaidOut`) yerleşimini, metnini, anonim paragraflarını ve resmini birlikte. `Layouts`'a yalnızca yöntemleriyle erişiliyor, başka hiçbir şey değişmedi. Resim artık yalnızca kutusu olan `<img>` için tutuluyor: display list onu yalnızca bir kutuyu boyarken okuyor. Reddedilen: `Layouts`'u `LayoutState`'in kutularından okumak (o iş parçacığına bağlı, calc işaretçileri yüzünden `Send` değil) |
| Yığın (B16, kartlı sayfa) | 131,0 → 123,4 MB; Erk'in yerleşimi 51,8 → 44,1 MB. Eleman başına 4,5 → 4,2 KB |
| Karşılaştırma | `erk-10000.html` GPU kapalı: Erk 162,3 MB (önceki PR 171,4), Electron 177,9 (%91). GL: 202,8 / 186,8 (%109). DX12: 283,9 / 190,9 (%149). Electron bu turda yine 178–191 MB ölçüldü (önceki tur 199–225): oran Erk düşerken yükseldi; Erk'in kendi değerine bakılıyor. `m2-demo.html` GL %56, CPU %26 |
| Test | `the_result_holds_room_for_boxes_not_slots`: 2000 gizli öğe, aralarında 2000 boşluk ve yirmi kutuda sonucun yığını yuva başına 4 bayt artı kutular; kutuların yerleşimi ve metni yerinde, gizlilerin kutusu yok |
| Mutasyonlar | 5 mutasyonun 5'i yakalandı: her yuvaya kutu (yeni test), anonim paragrafların düşmesi (22 test), resimlerin düşmesi (2), yuvanın yerinin bir kayması (139), kutunun metninin düşmesi. Sonuncusu betikte kaçmış göründü: tüm kütüphane testleri koşarken süreç "FAILED" yazmadan düştü; elle yalnızca yeni testle koşunca yakalandı |
| Kalan | Kartlı sayfanın yığını 123,4 MB: Erk'in yerleşimi 44,1 (`BoxData` 944 bayt × 30 004: Taffy önbelleği 384, iki `Layout` 184, paragrafın sonucu 104, seyrek alanlar ~116), Parley 27,9, DOM 17,9, Erk'in metni 13,6 |

On üçüncü PR: kutunun seyrek alanları ayrı tutuluyor.

| Konu | Not |
|---|---|
| Değişiklik | Yalnızca resimlerin, Erk'in çizdiği kontrollerin, mutlak konumlu öğelerin, metin alanlarının ve `select` etiketinin kullandığı alanlar (`replaced`, `static_position`, `field`, `field_height`, `check_control`, `option_labels`) `BoxData`'dan `Option<Box<Rare>>`'a taşındı; ilk yazılınca yapılıyor. `check_control` her öğe için yazılıyordu: artık yalnızca çizilen kontrolde, yoksa her kutu `Rare` yapardı. `pushed`, `found` ve `order` kutuda kaldı: blok çocuğu olan her blok ilk ikisini, her esnek öğe üçüncüsünü dolduruyor (seyrek değiller) |
| Boyut | `BoxData` 944 → 888 bayt. Kartlı sayfada hiçbir kutunun seyrek alanı yok |
| Yığın (B16, kartlı sayfa) | 123,4 → 121,8 MB; Erk'in yerleşimi 44,1 → 42,5 MB |
| Karşılaştırma | `erk-10000.html` GPU kapalı: Erk 160,9 MB (önceki PR 162,3), Electron 207,7 (%77). DX12: 282,5 / 222,6 (%127). `m2-demo.html` GPU kapalı %26, DX12 %109. Electron bu turda yine yüksek (208–223 MB) |
| Test | `only_the_boxes_that_have_rare_fields_hold_them`: kart kutularında yok; resim, onay kutusu, mutlak konumlu öğe, `select` etiketi ve `textarea`'da var; en çok altı kutuda; `BoxData` ≤ 888 bayt |
| Testin açığı | Metin alanının taban çizgisini koruyan `a_text_field_sits_on_the_line_of_the_text_around_it` (M5.8), `field` bayrağı hiç okunmasa da geçiyordu: alan alt kenarına oturunca satır büyüyor, alan yine satırın tepesinde başlıyordu. Test artık satırın alansız metninkinden yüksek olmadığını da denetliyor (bayraksız 27, bayrakla 22 piksel) |
| Mutasyonlar | 5 mutasyonun 5'i yakalandı: her öğenin `check_control` yazması (yeni test), `check_control`'ün okunmaması (10 test), `field`'ın okunmaması (güçlendirilen test; ilk turda kaçtı), `select` etiketlerinin geri konmaması (yeni test), statik konumların kaydırılmaması (arena büyüme testi) |
| Kalan | `BoxData`'nın 888 baytının 384'ü Taffy'nin önbelleği (dokuz ölçüm girdisi, her kutuda): kartlı sayfada ~11,5 MB. Küçültmek önbelleğin eşleştirmesini Erk'te yeniden yazmayı gerektiriyor (Taffy'nin anahtarı `CacheKey` özel); Taffy'nin `Cache`'iyle aynı sonucu verdiği sabit tohumlu bir denklik testiyle |

On dördüncü PR: kutunun yerleşim önbelleği yazılanı tutuyor.

| Konu | Not |
|---|---|
| Bulgu | Taffy'nin `Cache`'i her kutuda bir son yerleşim ve dokuz ölçüm yuvası tutuyor (384 bayt), çoğu boş: kartlı sayfanın 30 000 kutusunda 11,5 MB |
| Değişiklik | `layout/cache.rs`, `BoxCache`: son yerleşim ve yazıldığı kadar ölçüm yuvası (`Vec`, birer birer büyüyor; `Vec`'in ilk büyümesi dörde çıkardı). Hangi girdinin hangi saklanan sonuçla yanıtlandığı ve yeni ölçümün hangi yuvayı aldığı (ikinci şans) Taffy 0.14'ünkü; Taffy anahtarını (`CacheKey`) dışarı açmadığı için anahtar girdinin açık alanlarından Taffy'nin yaptığı gibi kuruluyor. Reddedilen: Taffy'nin önbelleğini kutulamak (yerleşen her kutu bir tane dolduruyor, kazanç yok); ölçümleri kareler arasında atmak (artımlı yerleşimin tuttuğunu yeniden yerleştirir) |
| Muhafız | `it_answers_what_taffys_cache_answers`: sabit tohumlu üreteçle 200 tohum × 2000 adım, iki önbelleğe aynı saklama, sorgu ve temizleme; her sorguda yanıtlar aynı. Değer havuzları dar (girdiler buluşsun), temizleme seyrek (yuvalar dolup değişsin): 11 535 ölçüm ve 250 son yerleşim isabeti, yuvalar 147 859 saklamada dolu; eşikler bunların yarısı. Taffy'yi yükselten ve önbelleğini değiştiren bir PR bu testi kırar. `it_holds_room_for_what_was_written`: `BoxCache` ≤ 128 bayt, tek ölçüm bir yuva, temizleme yeri bırakıyor |
| Yığın (B16, kartlı sayfa) | 121,8 → 114,2 MB; Erk'in yerleşimi 42,5 → 35,0 MB. Eleman başına 4,2 → 3,9 KB |
| Süre (A/B, alanın türü değiştirilerek, sırayla iki tur) | B1 (10 000 öğe, bir metin değişiyor) medyan: Erk'in önbelleği 29,9 / 17,6 ms, Taffy'ninki 24,6 / 25,7 ms. B14: 853 / 842 ms'ye karşı 993 / 877 ms. Makine gürültülü; gerileme yok |
| Karşılaştırma | `erk-10000.html` GPU kapalı: Erk 153,9 MB (önceki PR 160,9), Electron 202,4 (%76). DX12: 272,1 / 221,5 (%123). `m2-demo.html` kapalı %26, DX12 %111. Çıta (%50) tutmuyor |
| Mutasyonlar | 10 mutasyonun 9'u yakalandı: belirlilik karşılaştırılmaması, ebeveynin iki boyutunun karşılaştırılması, her eksenin yanıtlaması, ikinci şansın düşmesi, kenar boşluğu taşıyan ölçümün tutulması, isabetin kullanıldı sayılmaması, son yerleşimin her girdiye yanıtı (denklik testi); yuvaların `Vec` gibi büyümesi, temizlemenin yeri tutması (yer testi). Kaçan: yatay ve dikey eksen bitlerinin takası, eşdeğer mutant (saklanan ve sorulan anahtarda aynı takas; eşleştirme iki eksene simetrik) |
| Kalan | Kartlı sayfanın yığını 114,2 MB: Erk'in yerleşimi 35,0 (`BoxData` ~616 bayt: iki `Layout` 184, paragrafın sonucu 104, önbellek ~112), Parley 27,9, DOM 17,9 (arenanın 15 MB'lık tek bloğu), Erk'in metni 13,6, stiller 9,1 |

On beşinci PR: DOM arenası kullandığı kadar yer tutuyor.

| Konu | Not |
|---|---|
| Bulgu | Arena düğümleri tek bir `Vec`'te tutuyor ve `Vec` iki katına çıkarak büyüyor: kartlı sayfanın ~90 000 düğümü için 131 072 yuva × 120 bayt, 15 MB'ın ~5 MB'ı boş |
| Değişiklik | Arena dolunca çeyreği kadar (en az 64 yuva) büyüyor (`reserve_exact`); ayrıştırma bitince (`Sink::finish`, yeni belge de `load_html` de) boşta kalan yer bırakılıyor (`Arena::shrink_to_fit`). Yalnızca kırpmak yetmezdi: kırpılmış arenaya host'un eklediği tek düğüm onu iki katına çıkarırdı. Çeyreklik büyüme yuvaları daha sık kopyalıyor, her yuvayı yine sınırlı sayıda (~4 kez, ikiye katlamada ~1) |
| Yığın (B16, kartlı sayfa) | 114,2 → 109,5 MB; DOM 17,9 → 13,2 MB. Ayrıştırma sonrası 18,3 → 13,6 MB, tepesi 20,1 → 17,3 MB. Eleman başına 3,9 → 3,7 KB |
| Süre (B14, sayfanın açılışı, beş tur, sıra değişerek) | Çeyrek / ikiye katlama: 1079 / 960, 859 / 827, 1061 / 1150, 1262 / 1221, 1055 / 1607 ms. Tutarlı fark yok (kuramsal maliyet: ~10 MB'ın üç kez fazla kopyalanması, birkaç ms). B1: 26,9 / 23,2 ve 19,0 / 19,2 ms |
| Karşılaştırma | `erk-10000.html` GPU kapalı: Erk 149,3 MB (önceki PR 153,9), Electron 174,4 (%86). DX12: 267,9 / 189,9 (%141). `m2-demo.html` kapalı %27, DX12 %131. Electron bu turda düşük (174–190 MB) |
| Testler | `an_arena_grows_by_a_quarter`: 100 000 eklemede boş yer hiçbir an çeyrekten (ve 64'ten) fazla değil, kırpınca yok. `a_parsed_document_holds_room_for_its_nodes_alone`: 2000 kartlık sayfa yeni belgeye de eski belgeye de ayrıştırılınca arenanın yeri yuva sayısı kadar |
| Mutasyonlar | 3 mutasyonun 3'ü yakalandı: arenanın ikiye katlanması, ayrıştırmanın yeri tutması, kırpmanın yuvaları bırakmaması |
| Kalan | Kartlı sayfanın yığını 109,5 MB: Erk'in yerleşimi 35,0, Parley 27,9, Erk'in metni 13,6, DOM 13,2, stiller 9,1 |

On altıncı PR: paragrafın sonucu içerik kutusunun boyutunu tutuyor.

| Konu | Not |
|---|---|
| Bulgu | Kutunun `result` alanı, paragrafın metnini bir sonraki karede yeniden vermek için yapıldığı son yerleşimi tutuyordu: her kutuda `Option<(Layout, Arc<ShapedText>)>`, 104 bayt. `ShapedText` kutudan yalnızca içerik kutusunun boyutunu okuyor (yüzdeli göreli ofsetler); metin içerik kutusunun köşesinden yerleşiyor |
| Değişiklik | `result: Option<(Size<f32>, Arc<ShapedText>)>`, 16 bayt; karşılaştırma içerik kutusunun boyutuyla (`content_size`). `BoxData` 624 → 536 bayt. Yan etki: yalnızca yeri değişen bir paragraf (üstündeki blok büyüdü) metnini yeniden yapmıyor. Reddedilen: metnin satırlarını (`shaped`) da işaretçiyle karşılaştırmak; esnek ve ızgara kutularında ölçüm geçişleri şekil önbelleğinin girdisini değiştirir, aynı satırlar yeni bir `Arc`'la gelir ve metin boşuna yeniden yapılırdı |
| Muhafız | `a_paragraph_that_only_moves_keeps_its_text`: üstteki blok büyüyünce paragraf 20 px iniyor ve aynı `ShapedText`'i (`Arc::ptr_eq`) veriyor; kabı daralınca yeni bir metin ve `left: 50%`'nin ofseti 200'den 100'e iniyor; `BoxData` ≤ 536 bayt |
| Yığın (B16, kartlı sayfa) | 114,2 → 111,7 MB (`main` üzerinde, DOM arenası PR'ı olmadan); Erk'in yerleşimi 35,0 → 32,5 MB |
| Süre (A/B, `mod.rs` değiştirilerek, sırayla üç tur) | B1 medyan: içerik boyutu 19,4 / 22,3 / 23,4 ms, tam yerleşim 23,1 / 31,1 / 22,3 ms. B14: 897 / 1237 / 1038 ms'ye karşı 1213 / 1179 / 1051 ms. Gürültü içinde |
| Karşılaştırma | `erk-10000.html` GPU kapalı: Erk 151,6 MB (önce 153,9), Electron 175,2 (%87). DX12: 271,9 / 189,8 (%143). Çıta (%50) tutmuyor |
| Mutasyonlar | 2 mutasyonun 2'si yakalandı: yeri değişen kutunun metni yeniden yapması (yeni test), metnin içerik boyutuna bakmaması (yeni test ve üç motor testi) |
| Kalan | `BoxData` 536 bayt: iki `Layout` 184 (yuvarlanmamışı kareler arası gerekli; yuvarlanmışı her kare yeniden yazılıyor ve sonuçta bir kopyası daha var), önbellek 120, `BoxKey` 32. Parley'in 19 MB'ı `ClusterData` (karakter başına 20 bayt), yapısal |

On yedinci PR: yuvarlanmış yerleşim karenin.

| Konu | Not |
|---|---|
| Bulgu | Her kutu iki `Layout` tutuyordu (184 bayt). Yuvarlanmamışı kareler arası gerekli: Taffy'nin önbelleği atladığı torunları ondan okur. Yuvarlanmışı ise Taffy'nin `round_layout`'u her kare bütün ağaç için yuvarlanmamıştan yeniden yazıyor; kare bitince `Layouts`'taki `LaidOut` bir kopyasını daha tutuyor. Kutudaki 92 bayt kareler arası boşuna duruyordu |
| Değişiklik | `Placed`: yalnızca kutusu olan yuvalar için yoğun bir `Vec<Layout>` ve yuva başına 4 baytlık yer dizini, kare boyunca. `set_final_layout`, mutlak piksele oturtma, statik konum, göreli atomlar ve DOM'a göre konumlama ona yazıyor; `LaidOut` ve `AnonymousText` ondan alıyor, sonra bırakılıyor. Kutusu olmayan yuva boş bir kutunun yerleşimini okuyor (eskiden de öyleydi), ona yazılan bir şey yok sayılıyor (eskiden kutu yapardı; yazan yol yok). `BoxData` 536 → 448 bayt |
| Muhafız | `a_box_not_laid_out_again_is_rounded_again`: kesirli yükseklikler ve dolgu (10,4 / 0,6 / 5,5 px); son kutu büyüyünce üstteki kutular yeniden yerleşmiyor (`laid_out` azalıyor), ama yerleri ve yuvarlanmış boyları ilk karedekiyle aynı; `BoxData` ≤ 448 bayt |
| Yığın (B16, kartlı sayfa) | 111,7 → 109,1 MB (on altıncı PR'ın üzerinde, DOM arenası olmadan; ikisi de `main`'deyken 104,4 MB, DOM 13,2); Erk'in yerleşimi 32,5 → 30,0 MB. Eleman başına 3,7 KB |
| Süre (A/B, `mod.rs` değiştirilerek, sıra her turda değişerek) | B1 üç tur: karede 18,2 / 21,0 / 22,6 ms, kutuda 19,2 / 17,9 / 22,8 ms. B14 yedi tur: karede medyan 893 ms (789–954), kutuda 852 ms (783–928); karede olan 7 turun 3'ünü kazandı. Aralıklar örtüşüyor, açık bir gerileme yok |
| Karşılaştırma | `erk-10000.html` GPU kapalı: Erk 148,5 MB (önce 151,6), Electron 174,1 (%85). DX12: 263,4 / 190,5 (%138). `m2-demo.html` kapalı %27. Çıta (%50) tutmuyor |
| Mutasyonlar | 3 mutasyonun 3'ü yakalandı: yalnızca bu kare yerleşen kutuların yuvarlanması (yeni test ve 63 test daha), alanın kutuya geri konması (yeni testin boyut sınırı), mutlak piksele oturtmanın yazmaması (`positions_snap_to_absolute_pixels`) |
| Kalan | `BoxData` 448 bayt: yuvarlanmamış `Layout` 92, önbellek ~120, `BoxKey` 32, `found` 24 (kartlı sayfada hep boş), iki `Option<usize>` 32. Parley 27,9 MB (`ClusterData`, yapısal), DOM 17,9, Erk'in metni 13,6, stiller 9,1 |

On sekizinci PR: `found` seyrek alanlarda, kutu dizinleri dört bayt.

| Konu | Not |
|---|---|
| Bulgu | `BoxData`'daki `found` listesi (kutunun kuruluşunda kapsayan blok verdiği mutlak konumlu elemanlar) 24 bayt; kartlı sayfada hiçbir kutuda dolu değil. `parent` ve `anonymous_parent` `Option<usize>`, ikisi 32 bayt; ama gösterdikleri arena yuvası `u32` |
| Değişiklik | `found`, `Rare`'e taşındı: yalnızca bir şey bulan kutu `Rare` açıyor; kutu her kuruluşta sıfırdan alındığı için boş bulan kutuda temizlenecek bir şey yok. `parent` ve `anonymous_parent` `Option<u32>`. `BoxData` 448 → 408 bayt |
| Muhafız | `a_block_taken_as_it_is_gives_its_absolute_element_again`: kapsayan blok bir çocuk kazanıp yeniden kuruluyor, mutlak elemanı bulan blok olduğu gibi alınıyor; eleman yine aynı yerde ve boyda, baştan yerleşimle aynı; `BoxData` ≤ 408 bayt. Bu yeniden verme yolunu daha önce hiçbir birim testi korumuyordu |
| Yığın (B16, kartlı sayfa) | 104,4 → 103,3 MB; Erk'in yerleşimi 30,0 → 28,8 MB. Eleman başına 3,5 KB |
| Süre (A/B, `mod.rs` `main`'inkiyle değiştirilerek, sıra her turda değişerek, beş tur) | B1 medyan: seyrekte 26,6 ms, kutuda 26,4. B14 medyan: seyrekte 900 ms (862–1103), kutuda 875 ms (837–991); seyrek 5 turun 2'sini kazandı. Değişen yol (olduğu gibi alınan kutu) B14'ün ilk açılışında hiç çalışmıyor; aralıklar örtüşüyor, açık bir gerileme yok |
| Karşılaştırma (`main`'deki üç PR ve bu PR birlikte) | `erk-10000.html` GPU kapalı: Erk 143,3 MB, Electron 199,7 (%72). DX12: 228,7 / 225,0 (%102). `m2-demo.html` kapalı %26. Electron'un kendi ölçümü bir önceki koşudan bu yana 174,1 → 199,7 ve 190,5 → 225,0 oynadı; oranın bir kısmı ondan. Çıta (%50) tutmuyor |
| Mutasyonlar | 3 mutasyonun 3'ü yeni testle yakalandı: `found`'un saklanmaması, `found()`'un hep boş okuması, kutuya 24 baytlık bir alanın geri konması (boyut sınırı) |
| Kalan | `BoxData` 408 bayt: yuvarlanmamış `Layout` 92, önbellek ~120, `BoxKey` 32, `pushed` 24. Parley 27,9 MB (`ClusterData`, yapısal), Erk'in metni 13,6, DOM 13,2, stiller 9,1 |

On dokuzuncu PR: paragrafın sonucu paragrafı okur, kopyalamaz.

| Konu | Not |
|---|---|
| Bulgu | `layout()`'un doğrudan ayırdığı 10 MB'ın çoğu paragraf başına `ShapedText`: paragrafın metnini, metin düğümlerini (`sources`), korunan boşlukları ve açılır işaretini her seferinde kopyalıyordu; oysa paragraf kutuda ve şekil önbelleğinde zaten bir `Arc` |
| Değişiklik | `ShapedText` kutunun `Arc<Paragraph>`'ını tutuyor; `text()`, `sources()`, `preserved()`, `marker()` ondan okuyor. Kurulum `ShapedText::new`'da; seçicinin satırları da ondan geçiyor. `ShapedText` 192 → 120 bayt, paragraf başına iki blok eksik. On sekizinci PR'dan (#132) bağımsız, `main`'den |
| Muhafız | `a_paragraph_s_text_is_held_once`: sonucun metni ve metin düğümleri kutunun paragrafındakilerle aynı adreste; `ShapedText` ≤ 120 bayt |
| Yığın (B16, kartlı sayfa, dhat sonu) | 104,5 → 101,8 MB, canlı blok 540 851 → 500 849 (paragraf başına iki); Erk'in yerleşimi 30,0 → 27,3 MB |
| Süre (A/B, üç dosya `main`'inkiyle değiştirilerek, sıra her turda değişerek) | İlk koşu, beş tur: B14 medyanı paylaşılanda 1022 ms (838–1406), kopyalayanda 942 (835–1168); paylaşılan yalnız bir turu kazandı. Makine çok gürültülüydü; yalnız B14 ile yedi tur yeniden: 832 ms (741–1068) / 833,5 ms (740–1016), paylaşılan 7 turun 3'ünü kazandı. B1 ilk koşuda 25,3 / 21,9 ms. İş azalıyor (iki kopya yok), artan yol yok; açık bir gerileme yok |
| Karşılaştırma (bu PR `main`'in üzerinde, #132 olmadan) | `erk-10000.html` GPU kapalı: Erk 147,0 MB, Electron 200,2 (%73). DX12: 261,6 / 222,4 (%118). `m2-demo.html` kapalı %26. DX12'de Erk'in özel baytları koşudan koşuya 228–262 MB oynuyor; çıta (%50) tutmuyor |
| Mutasyonlar | 3 mutasyonun 3'ü yeni testle yakalandı: paragrafın bir kopyasının tutulması (adres), metnin bir kopyasının sonuca geri konması (boyut sınırı), `sources()`'ın hep boş okuması |
| Kalan | Parley'in kutuda tuttuğu yerleşim 27,9 MB (`ClusterData` 20 MB, paragraf başına ~1 KB): çizim, satır kırma ve imleç ondan okuyor; küçültmek yapısal. Stilin yuva tablosu 7,2 MB (metin düğümleri dahil her arena yuvası), `Paragraph` 288 bayt (kartlarda çoğu boş yedi `Vec`), `LaidOut` 136 bayt |

Yirminci PR: stil yuvasında elemanın durumu yalnızca elemanlarda.

| Konu | Not |
|---|---|
| Bulgu | Stilin yuva tablosu (`Restyler::slots`) her arena yuvasına 80 baytlık bir `Slot` veriyordu: kartlı sayfada 90 022 yuva, 7,2 MB. Yuvaların üçte ikisi metin ve yorum düğümü; Stylo onlara hiç dokunmuyor, ama her biri elemanın verisini, bayraklarını, durumunu ve özniteliklerini taşıyordu |
| Değişiklik | `Slot` artık yalnızca `owner`, `parent`, `outside` ve kutulu bir `ElementSlot` tutuyor. Kutu yalnızca elemana, belgeye ve parçaya açılıyor (çocukları onları işaretliyor: kirli torun biti, seçici bayrakları); metin ve yorumda yok. `Slot` 80 → 32 bayt. Okumalar kutusuz yuvada boş değer döner; yazmalar yok sayılır; `ensure_data` yalnızca elemanda çağrılır (Stylo yalnızca elemanı biçimler) |
| Muhafız | `only_elements_and_the_document_keep_element_state`: hem yeniden biçimleyicinin hem tam stilin yuvalarında metin ve yorum kutusuz, eleman ve belge kutulu; `id` ve `style` öznitelikleri yuvaya ulaşıyor; `Slot` ≤ 32 bayt. `erk-style`'ın `unsafe` yüzeyi değişmedi (beş `unsafe fn`) |
| Yığın (B16, kartlı sayfa) | 100,7 → 98,4 MB (#132 ve #133 `main`'deyken); stillerin payı 9,1 → 6,8 MB, tepesi 18,6 → 14,0 MB. Yuva tablosu 7,2 → 2,9 MB, artı 30 009 kutu × 64 bayt = 1,9 MB. Canlı blok 500 849 → 530 858 |
| Süre | Her turda derleyerek (üç dosya `main`'inkiyle değiştirilerek, sıra her turda değişerek): B14 yedi tur, kutuluda medyan 833 ms (701–1163), satır içinde 753 (686–889); yalnız B14 ile yedi tur daha: 1090 / 979 ms, makine çok gürültülü (780–1808). Derlemeyi ölçümden ayırmak için iki ikili bir kez derlenip sırayla on tur koşuldu: B14 903 ms (796–1291) / 893 ms (783–1104), kutulu 10 turun 4'ünü kazandı; B1 19,3 / 20,5 ms, 5'ini kazandı. Ayrıca yalnız B1 ile dokuz tur (derleyerek): 16,4 / 16,3 ms. Açık bir gerileme yok; ilk koşulardaki fark derlemenin gürültüsüydü |
| Karşılaştırma | `erk-10000.html` GPU kapalı: Erk 140,9 MB (#133'ün koşusunda 147,0), Electron 173,5 (%81; Electron'un kendi ölçümü bir önceki koşudan bu yana 200,2 → 173,5 oynadı). DX12: 257,9 / 186,3 (%138). `m2-demo.html` kapalı %27. Çıta (%50) tutmuyor |
| Mutasyonlar | 4 mutasyonun 4'ü yeni testle yakalandı: her yuvanın kutu açması, belgenin kutusuz kalması, yuvaya 24 baytlık bir alanın geri konması (boyut sınırı), özniteliklerin okunmaması |
| Kalan | Parley 27,9 MB (yapısal), `BoxData` 30 005 × 408 = 12,2 MB, DOM arenası 10,8 MB (her yuva 120 bayt, metin düğümleri dahil), `Arc<Paragraph>` 304 bayt × 20 001 = 6,1 MB, `LaidOut` 136 × 30 005 = 4,1 MB, kaydırma tablosu her arena yuvasına 40 bayt = 3,6 MB (`Option<usize>` kapsamlar, metin düğümleri dahil) |

Yirmi birinci PR: kaydırma tablosunda kapsamlar dört bayt.

| Konu | Not |
|---|---|
| Bulgu | `Scrolling::boxes` her arena yuvasına bir `Option<Placed>` veriyordu: iki `f32` köşe ve iki `Option<usize>` kapsam, 40 bayt; kartlı sayfada 90 022 yuva, 3,6 MB. Kutusu olmayan metin düğümleri de yuva tutuyor; kapsam sayısı kutu sayısını, kutu sayısı `u32`'yi geçemiyor |
| Değişiklik | Kapsam `ScopeIn(NonZeroU32)`: dizin artı iki, kapsamsız (sabit kutu) için bir. Sıfır hiç kullanılmadığı için `Option<Placed>` "kutu yok"u o değerde tutuyor: `Placed` ve `Option<Placed>` 16 bayt. Dışarıya açılan `scope()`, `inner_scope()` yine `Option<usize>` döndürüyor; değişiklik yalnızca `scroll.rs`'te |
| Reddedilen | Kutuları yalnızca kutusu olan düğümler için bir haritada tutmak metin düğümlerinin 60 000 × 16 baytını (~1 MB) da kurtarırdı, ama her kutunun her boyanışına bir karma araması koyardı. İki kapsamı `Option<NonZeroU32>` yapmak `Option<Placed>`'a dört bayt ekliyordu (20 bayt) |
| Muhafız | `every_box_keeps_its_scopes_in_sixteen_bytes`: akıştaki kutu görünüm alanında, sabit kutu kapsamsız, iç içe iki kaydırıcının kutusu ve içeriği doğru kapsamda (1 ve 2), metin düğümlerinin kutusu yok; `Option<Placed>` ≤ 16 bayt |
| Yığın (B16, kartlı sayfa) | 98,4 → 96,3 MB; kaydırma tablosu 3,60 → 1,44 MB (`Scrolling::new`'un tek bloğu), canlı blok sayısı değişmedi (530 858) |
| Süre (iki ikili bir kez derlenip sırayla koşularak) | On tur: B1 medyanı 14,5 / 16,1 ms, B14 781 / 773 ms, B15 7,6 / 7,0 ms (paketlide üç turda ~10 ms'lik sıçrama). B15 yalnız on iki tur yeniden: medyan 6,16 / 6,22 ms, p95 medyanı 7,53 / 7,88 ms, paketli 12 turun 6'sını kazandı. Belgenin kaydırılması tabloyu yeniden kurmuyor; açık bir gerileme yok |
| Karşılaştırma | `erk-10000.html` GPU kapalı: Erk 139,0 MB, Electron 175,2 (%79). DX12: 258,3 / 192,3 (%134). `m2-demo.html` kapalı %28, DX12 %134. Çıta (%50) tutmuyor |
| Mutasyonlar | 4 mutasyonun 4'ü yeni testle yakalandı: okumanın iki kaydırmayı unutması, kapsamsızın görünüm alanı olarak yazılması, içeriğin kapsamı yerine kutununkinin yazılması, kapsamın boş değerini kaybetmesi (`u32`, 20 bayt; boyut sınırı) |
| Kalan | Parley 27,9 MB (yapısal), `BoxData` 12,2 MB, DOM arenası 10,8 MB (her yuva 120 bayt, metin düğümleri dahil), `Arc<Paragraph>` 6,1 MB, `LaidOut` 4,1 MB. DX12'de Erk'in özel baytlarının çoğu sürücünün; GPU kapalı oran %79 |

Yirmi ikinci PR: kutu yalnızca okunanı tutuyor.

| Konu | Not |
|---|---|
| Bulgu | `BoxData` 408 bayt, kartlı sayfada 30 004 kutu, 12,2 MB. Üç alan okunmayanı da tutuyordu: yuvarlanmamış `Layout` 92 bayt (sırası, kaydırma çubukları ve `content_size`'ın taşma dikdörtgeni yalnızca yuvarlamaya geri okunuyor, Erk hiçbirini okumuyor), `Option<BoxKey>` 32 bayt (anonim kutunun şekil anahtarı `shape_key`'de zaten duruyor), `pushed` 24 baytlık bir `Vec` (kutuların çoğu hiçbir şey itmiyor) |
| Değişiklik | Yuvarlanmamış düzen `Unrounded`: konum, boyut, kenarlık, dolgu, kenar boşluğu, 64 bayt. Taffy `get_unrounded_layout`'ta değer istiyor; gerisi boş bir `Layout`'la tamamlanıyor. Anahtar `BoxKind` (16 bayt): anonim kutu yalnızca bloğunu tutuyor, `key()` şekil anahtarını `shape_key`'den ekliyor. `pushed` kutulu dilim (16 bayt). `BoxData` 408 → 352 bayt |
| Reddedilen | Taffy'nin `content_size` özelliğini kapatmak `Layout`'u ve önbellekteki `LayoutOutput`'u 16'şar bayt küçültürdü, ama `stylo_taffy` onu koşulsuz açıyor. Önbellekteki son düzenden taşma dikdörtgenini atmak 16 bayt daha kazandırırdı, ama önbellek o zaman Taffy'ninkinden farklı cevap verirdi; önbellek testi ikisini aynı cevaplara bağlıyor |
| Muhafız | `a_box_holds_its_key_and_unrounded_layout_in_less_room`: anonim kutuların, yer tutucunun ve elemanların anahtarı eskisi gibi; anonim kutular birbirinden ayrılıyor; Taffy'nin yuvarladığı düzen yazdığı düzen (okunmayan alanlar boş); `BoxData` ≤ 352 bayt. Eski sınır (≤ 888) kaldırılmadı, bu daha sıkı |
| Yığın (B16, kartlı sayfa) | 96,3 → 94,7 MB; kutular 12,24 → 10,56 MB; Erk'in yerleşimi 26,1 → 24,5 MB; canlı blok sayısı değişmedi (530 858) |
| Süre (iki ikili bir kez derlenip sırayla koşularak, makine çok yüklü) | İlk on tur: B14 medyanı yenide 1225 ms, `main`'de 870; ilk iki turda ikisi de 1500 ms'nin üstündeydi. Yalnız B14 ile on iki tur yeniden: 916 / 938 ms, yeni 12 turun 5'ini kazandı. B1 ve B15 birlikte on iki tur: B1 23,1 / 23,8 ms, B15 10,6 / 10,9 ms (B15 kutulara dokunmuyor; bu makinede normalde ~6 ms). Açık bir gerileme yok |
| Karşılaştırma | `erk-10000.html` GPU kapalı: Erk 133,2 MB, Electron 177,4 (%75). DX12: 265,5 / 217,5 (%122). `m2-demo.html` kapalı %27, DX12 %120. Çıta (%50) tutmuyor |
| Mutasyonlar | 5 mutasyonun 5'i yeni testle yakalandı: anonim anahtarın bloğu unutması, anonim kutunun anahtarsız kalması, yuvarlamanın kenar boşluğunu okumaması, dolgunun tutulmaması, kutuya 8 bayt geri konması (boyut sınırı) |
| Kalan | Parley 27,9 MB (yapısal), DOM arenası 10,8 MB (her yuva 120 bayt, metin düğümleri dahil), `BoxData` 10,6 MB (önbellek 120, yuvarlanmamış düzen 64), `Arc<Paragraph>` 6,1 MB, `LaidOut` 4,1 MB |

Yirmi üçüncü PR: DOM yuvası en büyük düğüm kadar değil, bir eleman adı kadar.

| Konu | Not |
|---|---|
| Bulgu | Arenanın her yuvası 120 bayt (beş bağ 40, `NodeData` 72, nesil 4): kartlı sayfada 90 022 yuva, 10,8 MB. `NodeData` doctype'ın üç `String`'i (72 bayt) kadar büyüktü; belgede bir tane var. Ondan sonra eleman geliyordu: ad 24, nitelikler 24, şablon içeriği ve MathML bayrağı 16 |
| Değişiklik | Doctype ve işleme yönergesi kutulu (`Doctype`, `ProcessingInstruction`). Eleman adını ve tek bir kutuyu tutuyor: `ElementExtra` nitelikleri, şablon içeriğini ve MathML bütünleşme noktasını taşıyor; hiçbiri olmayan elemanda kutu yok, son niteliği silinen eleman kutuyu geri veriyor. `attrs` alanı yerine `attrs()` (dilim) ve sandık içinde `attrs_mut()`. Eleman 32 bayt, `NodeData` 40, yuva 88 |
| Reddedilen | Nitelikleri satır içinde kutulu dilim (16 bayt) tutup yalnızca şablonu ve bayrağı ayırmak elemanı 48 bayta indiriyordu, ama yedi türlü `NodeData`'nın türünü saklayacak boş değer kalmıyordu (atomların ve işaretçilerin birer boş değeri var): `NodeData` 56, yuva 104. Fazladan blok yok, kazanç 1,44 MB. Seçilen yol kartlı sayfada her eleman `class` taşıdığı için 30 000 kutu (40 bayt, 1,2 MB) ekliyor ve net 1,6 MB kazandırıyor; niteliksiz elemanların çok olduğu sayfada kazanç yuva başına 32 bayt |
| Muhafız | `a_document_s_slot_holds_an_element_s_name_and_no_more`: yuva ≤ 88 bayt. `an_element_boxes_only_what_it_has`: niteliksiz elemanda kutu yok, nitelikli elemanda var; son nitelik gidince kutu gidiyor, yeni nitelik geri getiriyor; şablon niteliksiz de kutusunu (içeriğini) koruyor. `the_doctype_and_an_integration_point_are_kept`: doctype'ın adı, genel ve sistem kimliği; `encoding=text/html` olan `annotation-xml`'deki `div` içeride kalıyor, olmayanda matematikten çıkıyor |
| Yığın (B16, kartlı sayfa) | 94,7 → 93,1 MB; arena 10,80 → 7,92 MB, eleman kutuları +1,20 MB; DOM 13,2 → 11,6 MB. Canlı blok 530 858 → 560 861 (eleman başına bir) |
| Süre (iki ikili bir kez derlenip sırayla on tur, makine çok yüklü: B14 ~1900 ms, B1 ~70 ms) | B1 medyanı kutuluda 79,6 / satır içinde 67,1 ms (p95 medyanı 99,4 / 109,1), B4 13,2 / 12,7 ms, B13 40,7 / 46,7 ms, B14 1895 / 2051 ms; kutulu B1'de 10 turun 4'ünü, ötekilerde 5'ini kazandı. Açık bir gerileme yok, ama ölçümler bu yük altında kaba |
| Karşılaştırma | `erk-10000.html` GPU kapalı: Erk 137,9 MB, Electron 198,5 (%70). DX12: 251,7 / 187,2 (%134). `m2-demo.html` kapalı %25. Erk'in özel baytları bir önceki koşudan (133,2) yüksek; yığın 1,6 MB düştüğü halde, koşunun gürültüsü. Çıta (%50) tutmuyor |
| Mutasyonlar | 5 mutasyonun 5'i yakalandı: her elemana kutu açılması, boşalan kutunun geri verilmemesi, şablonun kutusunun içeriğiyle geri verilmesi (yeni testler), bütünleşme noktasının tutulmaması (ayrıştırma testi), elemana 8 bayt geri konması (boyut sınırı) |
| Kalan | Parley 27,9 MB (yapısal), `BoxData` 10,6 MB, arena 7,9 MB (beş bağ 40 bayt: bağlar nesilsiz dizin olsaydı 20), `Arc<Paragraph>` 6,1 MB, `LaidOut` 4,1 MB |

Yirmi dördüncü PR: paragraf boş listelere yer ayırmıyor.

| Konu | Not |
|---|---|
| Bulgu | `Paragraph` 288 bayt (`Arc`'la 304), kartlı sayfada 20 001 paragraf, 6,1 MB. Sekiz listesinin her biri 24 baytlık bir `Vec`; kartlarda yedisi (biçimli aralıklar, satır içi kutular, süslemeler, yükseltilenler, korunan boşluklar, göreli kaymalar, taşınan atomlar) hep boş. Metin ve kaynaklar karakter karakter yazılırken büyüyüp tutmadıkları yeri saklıyordu: kart satırı başına 71 ve 96 bayt (bir kaynak, dört kişilik yer) |
| Değişiklik | Sekiz liste `ThinVec` (8 bayt; boşken ayırma yok, uzunluk ve kapasite yığında). `thin-vec` 0.2.20 Stylo üzerinden zaten ağaçta (MIT OR Apache-2.0); `erk-renderer`'ın doğrudan bağımlılığı oldu, iki `Cargo.lock`'ta bir satır. `Paragraph::new`'un sonunda metin ve kaynaklar `shrink_to_fit`. `Paragraph` 160 bayt |
| Reddedilen | Yedi seyrek listeyi tek bir `Option<Box<..>>`'ta toplamak paragrafı 128 bayta indirirdi, ama ~50 erişim yerini (`items`, `relative`, `decorations`) bir yöntemin arkasına almak demekti; `ThinVec` aynı API'yle 128 baytın 32 fazlasına geldi. `content_size` gibi Taffy ayarı burada yok |
| Muhafız | `a_paragraph_holds_no_room_it_does_not_use`: bir kart satırının metni ve kaynakları tuttukları kadar yer tutuyor, boş yedi liste hiç yer ayırmıyor (`list_rooms`, yalnızca testte); `Paragraph` ≤ 160 bayt |
| Yığın (B16, kartlı sayfa) | 93,1 → 89,1 MB: `Arc<Paragraph>` 6,08 → 3,52 MB, metin 1,43 → 0,89 MB, kaynaklar 1,92 → 0,80 MB; Erk'in yerleşimi 24,5 → 22,1 MB. Canlı blok sayısı aynı (560 861) |
| Süre (iki ikili bir kez derlenip sırayla) | On tur: B1 medyanı 19,06 / `main` 18,27 ms, B2 23,10 / 21,56, B12 4,39 / 4,26, B14 914 / 898 ms; yeni B1, B2 ve B12'de 10 turun 2'sini, B14'te 5'ini kazandı. Yük altında yeniden, on iki tur: B1 31,4 / 29,3 ms (5/12), B2 40,6 / 36,2 ms (0/12). Ayrıştırmak için dört ikili, B2 on tur: `main` 35,6, ikisi birlikte 37,4, yalnız `ThinVec` 38,4, yalnız küçültme (`Vec`'lerle) 37,2 ms. Neredeyse hiçbir şeyi değiştirmeyen "yalnız küçültme" de 1,5 ms yavaş çıktığı için farkın bir kısmı ikilinin kod yerleşimi ve gürültü; geriye B2'de ~2 ms (~%5) kalıyor. B1'in ve B15'in p95'i korunuyor (3. ilke): B1 başa baş, B15 paragraf kurmuyor |
| Karşılaştırma | `erk-10000.html` GPU kapalı: Erk 133,6 MB, Electron 173,9 (%77). DX12: 247,0 / 186,2 (%133). GL: 165,5 / 186,2 (%89), `m2-demo.html` GL ile %56. Çıta (%50) tutmuyor |
| Mutasyonlar | 4 mutasyonun 4'ü yakalandı: metnin yerini tutması, kaynakların yerini tutması, boş bir listenin önceden yer ayırması, bir listenin yeniden `Vec` olması (boyut sınırı) |
| Kalan | Yığının dökümü (main, 93,1 MB): Parley'in kümeleri 19,2, glifleri, koşuları ve satırları 8,7; `BoxData` 10,1; arena 7,6; Erk'in `InlineLayout`'u 7,4; stil yuvaları 6,4; DOM'un geri kalanı 4,9; `LaidOut` 3,9; karenin iki kopyası 3,7; şekil önbelleğinin tablosu 3,0; `ShapedText` 2,7; kaydırma, kapsamlar, isabet 2,5; ağaç tabloları 2,1; raster'a kopyalanan fontlar 1,2 MB. Stylo'nun kendi payı 0,1, Taffy'ninki 0. Büyük kalem metin: görünmeyen paragrafların şekillenmiş metni (~38 MB) |

Yirmi beşinci PR: ekransız uygulama yeniden boyutlanıyor, B19 genişlik değişikliğini ölçüyor.

| Konu | Not |
|---|---|
| Neden | Görünmeyen paragrafın metnini uyutmanın (tasarım notu, 2026-12-03) açık sorusu: uyuyan paragraf genişlik değişince yeniden şekillenmek zorunda, bugünkü yeniden kırmanın bedeli bilinmiyordu. Motorda `Engine::resize` vardı, ama `erk`'in ekransız uygulaması boyutu yalnızca açılışta alıyordu; bench onu ölçemiyordu |
| Değişiklik | `App::resize(width, height)`: CSS pikseli, uygulamanın ölçeğiyle aygıt pikseline; sonraki `tick` belgeyi o boyutta yerleştirip boyar. `App::headless`'in reddettiği boyut ve pencereli bir uygulama (boyutu pencerenin) `InvalidArgument`. Sınır denetimi `device_size`'a taşındı, ikisi aynısını kullanıyor. C-ABI'ye gelmedi: bugün ihtiyacı olan bench, bir host isteyince `erk_resize` olarak gelir. B19: `erk-10000.html`'de pencere her karede 700 ile 800 piksel arasında daralıp genişliyor, on kare |
| Ölçüm (bu makine, yayın derlemesi, iki koşu) | B19 medyanı 395,9 / 379,2 ms, p95 479,6 / 409,4 ms; yerleşim 306,0 / 288,8, stil 55,6 / 54,8, display list 8,1, raster 7,0–7,4 ms. Stillenen ve yerleşen 30 005, şekillenen 0: paragraflar yalnızca yeniden kırılıyor. Aynı koşularda B15 medyanı 6,4 / 6,2 ms, p95 7,3 / 7,2 ms |
| Sonuç | Uyuyan her paragraf genişlik değişince yeniden şekillenirse (~44 µs) kartlı sayfada bir genişlik adımına ~880 ms eklenir: ~0,4 s'den ~1,3 s'ye. Pencereyi sürükleyerek yeniden boyutlandırmada bu kabul edilemez. Tasarımın seçenekleri: genişlik değişirken uyuyanları yeniden şekillendirmek yerine yüksekliklerini eski genişlikteki satır sayısından tahmin edip bant yaklaşınca düzeltmek (tahmin kayar, kâhin farkı görür), ya da sürükleme bitene kadar uyutmamak (tepe yeniden 89 MB). Karar uyutmanın ilk PR'ında, bu ölçümle |
| Ayrıca | Genişlik değişikliği 30 005 elemanın hepsini yeniden stilliyor (55 ms): görünüme bağlı bir stil (medya sorgusu, `vw`) olmayan sayfada bile. Ayrı bir iyileştirme, bu PR'ın kapsamı değil |
| Muhafız | `a_windowless_app_lays_out_again_at_its_new_size`: görünümün yarısı genişliğinde bir kutu, 100'den 160 piksele çıkınca x = 60'ı kaplıyor, kare 160×30. `a_new_size_out_of_range_or_for_a_window_is_refused`: 0, aralık dışı (ölçek 2'de 40 000) ve pencereli uygulama reddediliyor, kare eski boyutunda kalıyor |
| Mutasyonlar | 3 mutasyonun 3'ü yakalandı: motorun yeniden boyutlanmaması, pencereli uygulamanın reddedilmemesi, ölçeğin yok sayılması |

Yirmi altıncı PR: banttan uzak paragrafın metni uyuyor, liste boyarken uyanıyor (tasarım notunun 2. adımı).

| Konu | Not |
|---|---|
| Değişiklik | `InlineLayout` ikiye ayrıldı: hep kalan özet (genişlik, yükseklik, satır sayısı, ilk ve son taban çizgisi, satır içi arka planlar, gliflerin boyayabileceği bant, atomlar ve çapalar) ve uyurken bırakılan satırlar (`Lines`: Parley'in düzeni, satır kaymaları, iki yana yaslı paragrafın kırılmamış düzeni). Satırlar `Mutex<Option<Arc<Lines>>>` içinde: kutu, `ShapedText` ve şekil önbelleği aynı `InlineLayout`'u paylaşıyor, uyku ve uyanma hepsi için birden. Yerleşim, kaydırma ve listeden bırakma yalnızca özeti okuyor. `Content::build` bandın değdiği uyuyan paragrafı uyandırıyor (aynı genişlikte yeniden şekillendirip kırarak), değmediğini uyutuyor. Uyandırma `shaped` sayacına giriyor: B15'te görünür |
| Ne zaman uyuyor | Paragrafın karedeki son yerleşimi yapılınca (`settle`), yerleşimin sonunda değil: yığın bütün satırları bir anda tutardı ve tepe geri dönmüyor. Bir karede yerleşen ilk 512 paragraf listeyi uyanık bekliyor: görünüme sığan ya da baştan açılan sayfa iki kez şekillenmiyor, tepe ~0,7 MB büyüyor. Bandın değdiği bir düzenin yerine yapılan düzen de uyanık kalıyor. Yalnızca ölçülen (min/max-content) düzen karenin sonunda uyuyor. Metin alanları hiç uyumuyor (imleç ve seçim satırları okuyor). Tek seferlik `render` yolu ve testlerin yerleşimi uyutmuyor: önbelleği `ShapeCache::sleeping()` ile kuran yalnızca sayfa |
| Reddedilen | Uyutmayı yerleşimin sonuna bırakmak (ölçülen düzen iki kez şekillenmezdi) tepeyi 96 MB'da tutuyordu. Açılışta her paragrafı hemen uyutmak bandın paragraflarını iki kez şekillendiriyordu: küçük bir sayfada her yeni paragraf için iki şekillendirme |
| Genişlik değişikliği (açık soru, karar) | Uyuyan paragraf genişlik değişince yeniden şekilleniyor. B19 (sekiz tur, yüklü makine): medyan 578 → 1045 ms, yerleşim 423 → 917 ms, şekillenen 0 → 19 962. Paragraf başına ~25 µs; tahmin (~44 µs, +880 ms) karamsardı. Kabul edildi: bellek çıtası bağlayıcı, genişlik değişikliğinin bir hedefi yok. Bu iş karelere yayılamaz: yerleşim, genişliğin değiştiği karede her paragrafın tam yüksekliğini istiyor. 3. adım (ılık bölge, bütçeli uyandırma) yalnızca B15'in payını kaydırma karesinden çıkarabilir |
| Muhafız | `a_sleeping_paragraph_keeps_its_measures_and_wakes_to_the_same_lines`: özet uyanık satırlarınkine eşit, uyuyunca değişmiyor; uyanan paragrafın glifleri aynı; uyandıktan sonra başka genişlikte kırılan düzen (iki yana yaslı dahil) taze düzene eşit; metin alanının paragrafı uyumuyor. `text_laid_out_beyond_what_waits_for_the_list_sleeps_at_once`: 612 paragraftan 512'si uyanık bekliyor, yalnızca ölçülen uyuyor, hiçbirine değmeyen liste hepsini uyutuyor. `a_paragraph_far_from_the_viewport_sleeps_and_wakes_as_it_was`: 600 paragraflık sayfa baştan sona kaydırılırken her kare kâhine eşit, uyanık paragraf sayısı bantla sınırlı (< 40), en altta genişlik değişince bandın paragrafları yeniden şekillenmiyor. `a_paragraph_is_shaped_again_only_when_its_content_changes` görünüme sığan bir sayfayla (uyuyan yok) |
| Yığın (B16, kartlı sayfa) | 89,1 → 55,7 MB, tepe 96,2 → 65,9 MB; canlı blok 560 861 → 401 255. Metin (Parley) 27,9 → 0,1 MB |
| Süre (iki ikili bir kez derlenip sırayla sekiz tur, makine yüklü: B15 normalde ~6 ms) | Medyanların medyanı, `main` / bu PR: B1 28,2 / 30,9 ms (8 turun 4'ünü kazandı), B14 1075 / 939 ms (7/8; yerleşim 914 / 828 ms: daha az bellek trafiği), B15 11,3 / 11,1 ms (4/8), p95 14,6 / 15,6 ms: bant kayarken uyanan paragraflar kaydırma karesinde (3. adımın konusu), B19 578 / 1045 ms (0/8) |
| Karşılaştırma | `erk-10000.html` GPU kapalı: Erk 94,1 MB (önceki PR 133,6), Electron 198,2 (**%47**): kartlı sayfada CPU yolunda çıtanın altına ilk kez indi. DX12: 210,5 / 222,1 (%95; önce %133). GL: 133,1 / 186,4 (%71), kapalı 92,2 / 173,9 (%53, Electron bu turda düşük). `m2-demo.html` kapalı %25, DX12 %112 (153,9 / 137,7): en kötü durum artık küçük sayfada DX12'nin sabit payı. Çıta (%50) en kötü durumda tutmuyor |
| Mutasyonlar | 10 mutasyonun 10'u yakalandı: listenin uyandırmaması, bütçeyi aşanın hemen uyumaması (ilk turda kaçtı: karenin sonu onu yine uyutuyordu; test artık `settle`'dan hemen sonra bakıyor, tepeyi koruyan bu), listenin değmediğini uyutmaması, uyanmanın kırılmamış düzeni bırakması (iki yana yaslı kayıyor), bandın yeni düzene taşınmaması (genişlik değişince bant iki kez şekilleniyor), yalnızca ölçülenin uyanık kalması, metin alanının uyuması, bekleme bütçesinin 0 olması (ilk kare iki kez şekilleniyor), son taban çizgisinin ilki olması, yerleşimin `settle` çağırmaması |
| Kalan | Yığının dökümü (55,7 MB): Erk'in yerleşimi 21,6, DOM 11,6, Erk'in metni (özetler, `ShapedText`, şekil önbelleğinin tablosu, paragraflar) 6,8, stiller 6,8 (tepede 14,0), raster 3,7, motorun geri kalanı 3,4, display list 1,1 MB. Sıradaki adım: ılık bölge ve bütçeli uyandırma (B15 p95'i, genişlik değişikliği) |

Yirmi yedinci PR: bandın yakınındaki metin kareler arasında uyanıyor (tasarım notunun 3. adımı).

| Konu | Not |
|---|---|
| Neden | Yirmi altıncı PR'da bant kayınca yeni hücrenin paragrafları o kaydırma karesinde uyanıyordu: B15'in p95'i ~1 ms arttı. Tasarım: uyandırma kaydırma karesinde değil, bandın önünde ve kareler arasında |
| Değişiklik | `Engine::warm()`: son listenin bandının bir görünüm boyu ötesine kadar (ılık bölge) uyuyan paragrafları, banda en yakından başlayarak, en çok 32 tane uyandırıyor (~25 µs'den 1 ms'nin altında). Bandın üç görünüm boyu ötesine kadar (uyanık kalma sınırı) uyanık metin uyutulmuyor: ileri geri kaydırma uyutup yeniden uyandırmıyor; sınırın ötesindeki uyuyor. Liste, ılık bölgenin tuttuğunu uyutmuyor. Paragraflar `display::paragraphs_near` ile bulunuyor: kapsamlar (`Extents`, M5.6) bölgeye değmeyen alt ağacı atlıyor; sabit ya da dönüşümlü kutunun metnini liste boyarken uyandırıyor. `erk`'in `App::tick`'i kareyi raster'a verdikten sonra çağırıyor: ekransız uygulama raster'ı beklerken, pencereli uygulama boyamayı beklemeden. Bütçe sayıyla: çekirdek saat okumuyor |
| Muhafız | `a_scroll_finds_the_text_near_the_band_awake`: 600 maddelik (üçte biri anonim paragraf) sayfa bir görünüm boyundan kısa adımlarla aşağı ve ara ara yukarı kaydırılıyor, kareler arasında ısıtılarak: hiçbir kare şekillendirmiyor, her kare kâhine eşit, uyanık paragraf < 60; kareden önce ısıtacak bir şey yok. `a_windowless_app_warms_the_text_its_next_frames_scroll_into`: ekransız uygulamada 800 paragraflık sayfada 40 kaydırma karesinin hiçbiri şekillendirmiyor. Pencereli yoldaki çağrı pencere olmadan denenemiyor |
| Mutasyonlar | 7 mutasyonun 7'si yakalandı: ısıtmanın bir şey yapmaması, sınırın ötesini uyutmaması, ısıtmanın tuttuğunun liste tarafından uyutulması, ılık bölgenin 0 olması, anonim paragrafların bulunmaması, bütçenin 0 olması, ekransız uygulamanın ısıtmayı çağırmaması |
| Yığın (B16, kartlı sayfa) | İlk kare 55,7 MB (değişmedi), 30 çentik kaydırmadan sonra 55,8 MB; tepe 65,9 MB (aynı). Parley 0,1 → 0,2 MB: ılık bölgede uyanık kalan paragraflar |
| Süre (iki ikili bir kez derlenip sırayla sekiz tur) | Medyanların medyanı, `main` / bu PR: B15 6,85 / 6,78 ms (8 turun 5'ini kazandı), p95 8,39 / 8,03 ms: yirmi altıncı PR'ın kaydırma karesine eklediği uyandırma kareden çıktı. B1 13,6 / 14,3 ms (1/8), B14 666 / 689 ms (2/8): ısıtma ilk karenin raster beklemesinde koşuyor, açılışın yolunda değil; fark gürültü sınırında |

Yirmi sekizinci PR: B16'nın bellek bütçesi CI'da (M5.13-F).

| Konu | Not |
|---|---|
| Neden | Görünmeyen metnin üç adımı bitti; kartlı sayfanın yığını 437,1 MB'tan 55,7 MB'a indi. Muhafız ilkesi muhafızın koruduğu şeyle aynı PR'da gelmesini istiyordu; diyetin ilk PR'larında gelmedi, ölçüm her PR'da elle koştu. Kalan adımlar (DX12'nin süreç başına payı) yığını değiştirmiyor: yığının kilitlenme zamanı şimdi |
| Değişiklik | `memory` örneği her sayfa için `B16 <sayfa>-live <bayt>` (boşta canlı yığın) ve `B16 <sayfa>-peak <bayt>` (tepe) yazıyor. `.github/memory-budget.txt` dört tavan tutuyor: küçük ve kartlı sayfanın canlı yığını ve tepesi, Linux'taki ölçümün %110'u. CI'ın `size` job'ı ikili boyutundan sonra örneği yayın derlemesiyle (satır tabloları olmadan: bütçe yalnızca toplamları okuyor) koşturuyor, `check-memory-budget.sh` ölçümü bütçeyle karşılaştırıyor. Yükseltme o satırda yeni bir `# raised:` gerekçesi istiyor (ikili boyutunun bütçesi gibi). Ölçülen her anahtarın bütçesi, her bütçenin ölçümü olmalı: bütçesiz eklenen sayfa da, ölçülmeyen bir sayfanın bütçesi de düşürüyor. Proje kurallarının tablosuna satırı eklendi |
| Neden iki sayı | Canlı yığın kalıcı belleği, tepe süreç belleğini veriyor: yığının tepesi işletim sistemine dönmüyor (yirmi altıncı PR'ın tasarım notu). Uyutma tepeyi ayrıca gözetiyor: paragraf yerleşimin sonunda değil son düzeni yapılırken uyuyor, yoksa tepe 96 MB'ta kalırdı; bunu yalnızca tepenin bütçesi korur |
| Neden Linux'ta | İkili boyutu gibi: yığın platforma göre biraz oynuyor (ayırmalar, yazı tipleri gömülü olsa da standart kitaplık), tek bir bütçe tek bir platformda. Linux'ta (PR'ın CI'ı, canlı / tepe): küçük sayfa 6 015 374 / 8 142 727, kartlı sayfa 58 441 912 / 65 807 535 bayt; bütçeler bunların %110'u. Windows'ta (bu makine) 6 015 355 / 8 142 708 ve 58 441 902 / 65 807 525: fark 10–20 bayt, yani oynama küçük ama sıfır değil. İlk commit'in bütçeleri Windows ölçümünden geldi, ikinci commit Linux'unkine çekti |
| Kasıtlı ihlaller | 21 senaryo, her biri geçici bir depoda, hepsi beklenen sonucu verdi. Düşürenler: tavanın üstünde ölçüm; gerekçesiz, tabandaki eski gerekçeyle ve boş gerekçeyle yükseltme; bütçesi olmayan ölçülmüş anahtar (yeni sayfa); ölçümü olmayan bütçe; iki kez verilen bütçe (yalnızca ilki okunurdu); iki kez ölçülen anahtar; sıfır, sayı olmayan ve baytı eksik bütçe; sayı olmayan ölçüm; boş ve eksik ölçüm dosyası; bütçesiz ve eksik bütçe dosyası. Geçenler: tavanın altı, CRLF'li ölçüm (Windows), yeni gerekçeyle yükseltme, düşürme, tabanında bütçe dosyası olmayan PR (ilk PR). Örnek çökerse `cargo run` adımı düşürüyor; satırları yazmayı bırakırsa "ölçüm yok" |
| Kalan | Muhafız yığını koruyor, süreç belleğini değil: DX12'nin süreç başına payı ve Electron karşılaştırması CI'da değil (Windows ve GPU ister), elle koşuyor |

Yirmi dokuzuncu PR: GPU'yu Erk değil sistem seçiyor (M5.13-B).

| Konu | Not |
|---|---|
| Neden | Görünmeyen metinden sonra en kötü durum küçük sayfada DX12'nin sabit payıydı (%112). İki GPU'lu dizüstünde Erk `HighPerformance` ile NVIDIA'yı açıyordu; Electron'un GPU süreci ise Intel tümleşik GPU'da D3D11 kullanıyor (`d3d11.dll`, `igd10iumd64.dll`; süreç 34,6 MB). Karşılaştırma Erk'in en ağır sürücüsünü Electron'un en hafifiyle ölçüyordu |
| Ölçüm: DX12'nin payı | wgpu'yu Erk'in açtığı gibi adım adım açan bir deneme programı (yalnızca ölçüm, depoda değil), NVIDIA'da özel bellek: adaptör seçimi +38 MB (wgpu seçerken her adaptörde bir D3D12 cihazı açıyor: NVIDIA, Intel, WARP), komut kuyruğu +19 MB, cihazın geri kalanı +19 MB, vello_hybrid ve ilk gönderim +22 MB. Çoğu sürücünün kendi ayırması. Aynı program Intel'de boşta 49,8 MB, NVIDIA'da 102 MB. Kabuğun bölge dökümü (DX12, NVIDIA, küçük sayfa): 125 MB özel ayırma (30, 29,5, 18, 16, 10, 8 MB'lık bloklar), 24 MB sürücü DLL'lerinin yazılabilir sayfaları (`nvwgf2umx.dll` 12,2 MB; kullanılmayan Intel'in DLL'leri 10 MB) |
| Değişiklik | `adapter_options`: tercih yok (`PowerPreference::None`), wgpu arka ucun ilk adaptörünü alıyor; DX12'de DXGI'nin ilk listelediği, Windows'un varsayılan GPU'su (iki GPU'lu dizüstünde güç tasarruflu olan, Chrome ve Electron'unki). Pencerenin ve ekransız yolun ikisi de buradan istiyor. Windows'un grafik ayarları uygulamaya diğerini verebilir; bu makinede denenmedi (sistem ayarı) |
| Bellek (kabuk, aynı tur, NVIDIA / Intel) | `m2-demo.html` 155,4 / 122,3 MB, `erk-10000.html` 211,7 / 182,5 MB. Bu PR'ın kabuğu Intel'i seçiyor (log: `Intel(R) UHD Graphics (Dx12)`) |
| Karşılaştırma | `m2-demo.html` GPU açık: Erk 118,8 MB, Electron 136,9 (%87; önce %112); kapalı %25. `erk-10000.html` GPU açık: 184,7 / 224,6 (%82); kapalı 93,3 / 200,7 (%46). En kötü durum %87. Çıta (%50) tutmuyor |
| Boyama | `measure --paint --gpu` (Vulkan, tam kare, 120 boyamanın medyanı, iki tur), Intel / NVIDIA: küçük sayfa 12,4–14,2 / 6,3–6,9 ms, kartlı sayfa 4,1–6,3 / 3,6–3,8 ms. İkisi de 60 Hz'in karesinde; olağan kare yalnızca değişeni boyuyor (M5.6) |
| Önceki karar | 2026-11-24'te `HighPerformance` kalmıştı: o turda Intel küçük sayfada 173,6, NVIDIA 178,9 MB ölçülmüştü. Bugünün turları, aynı kabukla, 33 MB fark ölçüyor |
| Reddedilen | wgpu'nun seçmediği adaptörleri hiç açmamak: deneme programında yalnızca NVIDIA'yı listeleyen bir wgpu-hal kopyası iki turda 12,5 MB kazandırdı (104,3 → 90,6 ve 104,1 → 92,1 MB). wgpu-hal'ı değiştirmeyi gerektiriyor (çatal ya da wgpu'ya katkı). wgpu'nun dolaylı çağrı doğrulamasını kapatmak (`InstanceFlags::VALIDATION_INDIRECT_CALL`, yayın derlemesinde de açık; vello_hybrid dolaylı çağrı kullanmıyor): özel bellek değişmedi, çalışma kümesi ~4 MB düştü |
| Test ve mutasyonlar | `the_system_chooses_the_adapter`: tercih yok, yedek adaptör yok, ve `gpu.rs`'teki iki `request_adapter` çağrısı da `adapter_options`'tan geçiyor (seçenekleri başka yerde yazan yok). 5 mutasyonun 5'i yakalandı: `HighPerformance`, `LowPower`, ekransız yolun kendi seçenekleri, pencere yolunun tercihi ezmesi, yedek adaptör. İlk turda test derlenmiyordu ve mutasyon betiği derleme hatasını "yakalandı" sayıyordu; betik artık derleme hatasını ayrı yazıyor, mutasyonlar yeniden koşturuldu |
| Kalan | Intel'de bile süreç başına sürücü ve wgpu payı ~45 MB (deneme programı), CPU yolu küçük sayfada ~27 MB; Electron'un yarısı ~60–68 MB. GPU yolunda çıta bugünkü DX12 ile ulaşılabilir görünmüyor: sahibiyle konuşulacak |

Otuzuncu PR: pencere gösterdiği karenin kopyasını tutmuyor (M5.13).

| Konu | Not |
|---|---|
| Neden | Kabuğun CPU yolu küçük sayfada 25,5 MB özel bellek tutuyordu; B16'nın ölçtüğü yığın 6 MB. dhat'li bir kabuk (geçici, depoda değil) canlı yığını 13,5 MB ölçtü: 6,0'ı iki kare (her biri 3 000 000 bayt, 1000×750 cihaz pikseli), 3,6'sı raster'a kopyalanan yazı tipi baytları, 2,4'ü motorun yazı tipleri, 0,3'ü winit'in klavye düzeni önbelleği. Bölge dökümünde üçüncü kare softbuffer'ın DIB'i. Karelerden biri raster'ın (sonraki kareyi yalnızca değişen yerde boyamak için, M5.6), biri pencerenin: yalnızca yeniden çizim için tutuluyordu, oysa DIB aynı pikselleri tutuyor |
| Değişiklik | Pencere gelen kareyi tampona kopyalayıp bırakıyor. Yeniden çizimde tampon son gösterilen kareyi aynı boyutta hâlâ tutuyorsa (softbuffer'ın yaşı 1) yalnızca gösteriyor; tutmuyorsa (yeni boyut, ya da platformun başka bir tamponu) beyaz çizip raster'dan kareyi yeniden istiyor. `RasterThread::again`: raster sakladığı pikselleri boyamadan bir kare olarak yeniden gönderiyor; yolda bir kare varsa istenenin yerine o geliyor |
| Bellek (CPU yolu, dönüşümlü üç tur) | `m2-demo.html` 25,5 / 25,2 / 25,7 → 22,6 / 21,8 / 21,8 MB. `erk-10000.html` 93,3 / 91,3 / 92,2 → 86,8 / 91,1 / 89,9 MB (gürültülü). Kazanç pencere boyuyla büyüyor: 1080p'de bir kare 8,3 MB. GPU yolu değişmiyor (orada pencere kare tutmuyordu) |
| Davranış | Yeniden boyutlandırma ve simge durumundan geri açılmadan sonra pencere sayfayı gösteriyor (ekran görüntüsünde beyaz olmayan pikseller, iki kabukta da). Windows'ta tampon kareyi tutuyor; her sunumda yeni tampon veren bir platformda yeniden çizim kare gelene kadar bir an beyaz. macOS ve Linux'ta denenmedi |
| Reddedilen | Pikselleri raster'a geri vermek (raster kopyalamasın, pencere gösterdikten sonra iade etsin): ekransız host'lar kareyi tutuyor, raster onlar için her kareyi baştan boyamaya düşerdi; iki kip ister. Kareyi `Arc` ile paylaşmak: raster'la host arasındaki veri düz (proje kuralı) |
| Test ve mutasyonlar | `a_window_shows_what_its_buffer_holds_and_asks_for_what_it_lost` (pencerenin kararı: gelen kare kopyalanır; tampon son kareyi aynı boyutta tutuyorsa gösterilir; yoksa istenir), `the_last_cpu_frame_comes_again_as_it_was_painted`, `a_raster_asked_again_sends_its_frame_once`. 9 mutasyonun 9'u yakalandı: her yaştaki tamponu göstermek, boyutu yok saymak, gelen kareyi ters okumak, hiç istememek; başka pikseller, hiç göndermemek, listeyi boş göndermek, isteği yok saymak, iki kez göndermek. Pencerenin kareyi gerçekten bıraktığını birim testi göremiyor (pencere ister): onu yukarıdaki ölçüm gösteriyor |
| Kalan | Raster'a kopyalanan yazı tipleri (bu sayfada 3,6 MB): gömülü olanlar sıradaki PR'da numarayla. Sistem yazı tiplerinin kopyası düz veri kuralından geliyor (raster ileride ayrı bir süreç olabilsin diye); paylaşmak o kuralı değiştirmek, proje sahibinin kararı |

Otuz birinci PR: gömülü yazı tipleri raster'a adlarıyla gidiyor (M5.13).

| Konu | Not |
|---|---|
| Neden | Raster bir yazı tipinin baytlarının kendi kopyasını alıyordu (`TableUpdate::Font`), gömülü Noto Sans'ın iki yüzü (1 253 056 bayt) dahil. Bu baytlar zaten ikilide: ayrı süreçteki bir raster de aynı ikiliden gelir. Kabuğun dhat profilinde raster'daki yazı tipi kopyaları 3,6 MB'tı |
| Değişiklik | `FontFile`: bir yazı tipi dosyası raster'a ya baytlarıyla (`Bytes`, host'un yüzleri) ya gömülü yüzün adıyla (`Embedded(EmbeddedFace)`) gidiyor. Motor bir yüzün gömülü olduğunu blob'unun kimliğinden anlıyor (`text::embedded_face`); raster adı ikilideki baytlara çeviriyor (`text::embedded_blob`). İki tip `list.rs`'te, düz veri: yol, `Arc`, ödünç yok |
| Muhafız | `check-renderer-surface.sh`: `FontFile` ve `EmbeddedFace` yalnızca `list.rs`'te tanımlanabilir. 4 kasıtlı ihlalin 4'ü yakalandı: `EmbeddedFace`'i `text.rs`'e taşımak, `FontFile`'a `Arc<Vec<u8>>` ya da `&'static [u8]` koymak, `FontFile`'ı `tables.rs`'te tanımlamak |
| Bellek | B16 (Windows, bayt), canlı / tepe: küçük sayfa 6 015 355 / 8 142 708 → 4 762 219 / 6 889 572; kartlı sayfa 58 441 902 / 65 807 525 → 57 188 766 / 64 554 389. İkisinde de tam iki yüzün boyu. Bütçeler yeni ölçümün %110'una indi (Linux'la Windows'un B16'sı #144'te 10–20 baytla ayrılıyordu). Kabuk, CPU yolu, `m2-demo.html`: 25,2 / 24,6 / 25,2 → 24,1 / 24,3 / 24,3 MB (kabuk çoğunlukla sistemin yazı tiplerini kullanıyor) |
| Reddedilen | Sistem yazı tiplerini de paylaşmak (`Arc` ya da `Blob` ile raster'a): düz veri kuralını değiştirir, proje sahibinin kararı |
| Test ve mutasyonlar | `embedded_faces_cross_by_name_and_the_hosts_as_bytes`: gömülü iki yüz adıyla, host'un yüzü baytlarıyla gidiyor; raster'ın tablosunda her gömülü yüz kendi dosyasının baytları ve motorun blob'unun aynı adresi (kopya yok). 5 mutasyonun 5'i yakalandı: düz yüzü tanımamak, raster'da yüzleri takas etmek, raster'ın gömülü baytları kopyalaması, motorun bayt göndermesi, raster'ın iki ada tek yüz vermesi. İlk turda takas kaçtı: test raster'ı mutasyonun bozduğu işlevin kendisiyle karşılaştırıyordu; şimdi dosyanın içeriğiyle de karşılaştırıyor |
| Kalan | Raster'daki sistem yazı tipi kopyaları (düz veri kuralı) |

M5.13'ün kapanışı (2026-12-09).

| Konu | Not |
|---|---|
| Karar | Proje sahibi (2026-12-09): RAM optimizasyonu yeterli seviyeye geldi, sonraki adımlara geçiliyor |
| Son karşılaştırma | `compare.ps1`, DX12, `main` (#146 ve #147 ile), özel bellek, Erk / Electron / Chrome. `m2-demo.html` GPU açık 117,0 / 137,7 / 285,7 MB (%85), kapalı 23,6 / 105,8 / 222,7 MB (%22). `erk-10000.html` GPU açık 177,1 / 223,5 / 428,4 MB (%79), kapalı 89,9 / 201,3 / 347,0 MB (%45). Çalışma kümesinde GPU açık %49 ve %53 |
| Baştan sona | 2026-10-12'den bugüne, özel bellek: küçük sayfa CPU 23,7 → 23,6 MB (yığın 7,6 → 4,8 MB; 2026-11-23'te süreç 27,5 MB'a çıkmıştı), GPU 344 → 117,0 MB; kartlı sayfa CPU 472 → 89,9 MB, GPU 793 → 177,1 MB. B16'nın kartlı sayfası 437,1 MB'tan 57,2 MB'a |
| Bütçe | B16'nın dört sayısı CI'da (`size` job'ı, `.github/memory-budget.txt`), son ölçümün %110'u |
| Açık sorular (M5'in sonrası) | GPU yolunda çıta: sürücünün ve wgpu'nun süreç başına payı; wgpu'nun seçmediği adaptörleri açmaması ~12 MB ve wgpu-hal'ı değiştirmeyi gerektiriyor (çatal ya da katkı). Sistem yazı tiplerinin raster'daki kopyası: düz veri kuralını değiştirmeyi gerektiriyor. Küçük sayfanın yığın dışı payı (~9 MB: Windows'un yığın segmentleri, iş parçacığı yığınları, sistem kitaplıkları). Gömülü Linux hedefinde (doğrudan Wayland) ölçüm referans cihazla |

### M5.14

İlk PR: B20, metin alanına yazmak (kabulün ilk maddesi).

| Konu | Not |
|---|---|
| Senaryo | B20 (`crates/erk/examples/bench.rs`): B1'in 10 bin elemanlık satırlarının üstünde bir `<input>`, Tab ile odaklı; her karede bir tuş basılıp bırakılıyor (`yazı ğüşiöç `'den sırayla). 3 ısınma, 60 ölçüm; sonunda alanın değeri 63 karakter |
| Ölçüm (2026-12-09, makine yüklü: CPU %85) | Üç tur, medyan / p95: 63,2 / 86,1, 84,3 / 100,8, 95,1 / 127,9 ms. Aynı turlarda B1: 64,3 / 76,0, 82,3 / 92,3, 79,0 / 98,7 ms. Mutlak sayılar yükle şişik (sakin turlarda B1'in medyanı 14,5–16 ms ölçülmüştü); oran sabit: alana bir harf yazmak, B1'in bir metin değişikliğiyle aynı maliyette. Hedef p95 ≤ 16,7 ms tutmuyor |
| Karede ne oluyor | Stillenen 0, yerleşen 5 kutu (alan ve ataları), şekillenen 1 paragraf, display list baştan (922 öğe). Geçici sayaçlarla `Page::build`'in içi (yüklü, tek tur): yazı tipi ve görüntü isteklerinin taraması ~2,5 ms, yerleşim 35–45 ms, kaydırma ve kapsam tabloları (`Scrolling::new`, `Extents::new`) ~12–16 ms, listenin içeriği 4–6 ms. Stil aşaması (0 eleman stillendiği halde) 13–19 ms. Bir tuş, belgeyi birkaç kez baştan sona geziyor |
| Sıradaki | Belgeyi gezen işler tek tek: yerleşimin 5 kutu için harcadığı süre, stilin boş geçişi, kaydırma ve kapsam tablolarının her karede yeniden kurulması, bandın yeniden listelenmesi. Her biri sakin bir turda B1 ve B20 ile ölçülerek |

İkinci PR: kutuları tek gezintide yerleştirmek.

| Konu | Not |
|---|---|
| Yerleşimin içi (geçici sayaçlar, B20, yüklü makine) | 22 bin düğümlük ağaçta bir tuş beş kutuyu yerleştiriyor, ama `layout()` ağacı dokuz kez baştan sona geziyordu: ağacı kurmak ~2,5 ms, Taffy ~1,5–2,5, Taffy'nin yuvarlaması ~2,2, Chrome'un piksel hizalaması ~1,3, statik konumlar ~1,2 (her kutunun mutlak konumu baştan), göreli atomlar ~0,5, DOM ebeveynine göre konum ~1,5–2,5 (DOM'un 45 bin düğümü ve mutlak konumlar yine baştan), metin ~0,7, kutu listesi ~1. Tek bir sıcak nokta yok; her geçiş kutuların dağınık yığın verisine dokunduğu için belleğe takılıyor |
| Değişiklik | Yuvarlama, hizalama ve mutlak konumlar tek gezintide (`place`). Statik konumlu kutular, atom taşıyan paragraflar ve DOM'a göre konumlanacak elemanlar aynı gezintide toplanıyor; sonraki adımlar yalnızca onları geziyor. Mutlak konumlar yalnızca bir statik konum ya da atom bir kutuyu gerçekten taşıdıysa yeniden hesaplanıyor. Bir elemanın DOM'daki en yakın kutulu atası çoğunlukla yerleşimdeki ebeveyni; değilse DOM'da yukarı yürünüyor |
| Reddedilen | Önceki karenin son yerleşimlerini taşıyıp yalnızca değişen alt ağaçları yeniden yuvarlamak: yerleşim 4–5 ms daha düşerdi, ama statik konumlar, atomlar ve DOM'a göre konum alt ağaç sınırını aşıyor (konumu başka bir alt ağaçtaki kutudan okunan elemanlar). Bu PR anlamı değiştirmiyor: aynı formüller, aynı sıra. Artımlı taşıma ayrı bir adım |
| Taffy'nin yuvarlaması artık bizde | `round_layout` çağrılmıyor; aynı formül `rounded`'da. `boxes_round_as_taffy_rounds_them` 300 kutuluk bir zincirde, yedide birlik kesirlerle, Taffy'nin `round_layout`'unun yazdığı her alanı bizimkiyle karşılaştırıyor. `positions_snap_to_absolute_pixels` yatay hizalamayı da denetliyor (eskiden yalnız dikey) |
| Ulaşılmayan kutu | Eski DOM gezintisi, yerleşim ağacında olmayan ama `in_tree` bir kutuyu da yeniden konumlardı. O dala geçici bir `panic!` konup bütün çalışma alanı testleri koşuldu (sağlamlık korpusu ve kâhinli host çağrıları dahil): hiçbiri girmedi. Dal ölü olduğu için alınmadı |
| Mutasyonlar | Yakalanan: DOM'a göre konum yok (9 test), taşınmadan sonra mutlak konum yeniden hesaplanmıyor (5), statik konumlar atlanıyor (5), atomlar atlanıyor (1), DOM ebeveyni kısayolu her zaman yerleşim ebeveyni (9), boyut ebeveyne göre yuvarlanıyor (1), sağ kenarlık ve alt dolgu yuvarlanmıyor (yeni zincir testi), yatay hizalama yok (genişletilen hizalama testi). İlk koşuda son üçü kaçıyordu: Taffy'nin kodundaydılar, testi yoktu |
| Ölçüm (makine sakin, CPU %9–19; iki ikili bir kez derlenip sekiz tur, sıra her turda değişerek) | Medyanların medyanı, `main` / bu PR: B20 medyan 16,8 / 15,8 ms, p95 19,6 / 17,9 ms, yerleşim 5,76 / 4,97 ms (8 turun 6'sını kazandı; 4. turda yük sıçraması). B1 yerleşim 5,86 / 5,18 ms. İlk PR'ın 86–128 ms'si yükün sayısıydı: sakin makinede B20 hedefin (p95 16,7 ms) hemen üstünde |
| Sıradaki | Yerleşimde kalan ~5 ms: ağacı kurmak (yol ve derin dizileri her karede belge boyunda), metin ve kutu listesi (her karede baştan). Sonra stilin boş geçişi ve kaydırma/kapsam tabloları |

Üçüncü PR: ağacı kurarken boşuna yapılan iş.

| Konu | Not |
|---|---|
| Yerleşimin içi (geçici sayaçlar, B20, yüklü makine, #150'den sonra) | Kararlı karelerde: `place` ~3,4–3,8 ms, kurucunun yığın döngüsü ~2,9–3,4, Taffy ~1,9, kutu listesi ~1,7–1,9, metin ~1,2–1,3, `Placed::new` ~0,5. Kurucunun geri kalanı (`finish_built`, `share_styles`, `keep_unchanged`, `forget_orphans`) toplam 0,2 ms'nin altında |
| İlk tahmin yanlıştı | Döngünün belgenin her elemanını ziyaret etmesi suçlandı; onu kesmek döngüyü yalnızca ~%20 kısalttı (2,2 → 1,8 ms). Daha ince sayaçlar asıl işi gösterdi: `<body>` tuşun yolunda (alan onun çocuğu), her tuşta yeniden kuruluyor ve 2000 satırının her biri için iki gereksiz iş yapıyordu. Kurulan kutunun çocuklarını okumak 0,1 ms, girdileri işlemek 1,5 ms |
| Değişiklik 1: boş koşuyu kapatmamak | Her blok çocuktan önce açık satır içi koşu kapatılıyor (`close`). Koşu boşken de boş bir `Paragraph` yapılıyor ve bloğun dili atalarında `lang` aranıp ayrıştırılıyordu: 2000 kez. Belirteç yoksa artık hemen dönülüyor; belirteçsiz `Paragraph::new` hiçbir şey eklemediği için sonuç aynı |
| Değişiklik 2: olduğu gibi alınan çocuğa Taffy stili yapmamak | Blok çocuğun `display: none` olup olmadığını okumak için her çocuğa `taffy_style` (Stylo'dan Taffy'ye bütün dönüşüm) yapılıyordu. Artık yalnızca `stylo_taffy::convert::display` okunuyor (`to_taffy_style`'ın kullandığı aynı işlev); bütün stil yalnızca kurulan çocuğa |
| Değişiklik 3: dokunulmayan alt ağaca inmemek | Olduğu gibi alınan bir kutunun içine yine iniliyordu: içinde bir mutlak konumlu elemanı yeniden kurulan bir kapsayan bloğa veren bir kutu olabilir. Her kutu artık `gives` tutuyor: kendisi ya da kurulumunun gittiği kutulardan biri (ve onlarınki) böyle bir eleman verdi mi. Bir kutu yalnızca bu karede kuruluyorsa ya da `gives` ise ziyaret ediliyor. Bayrak, kurulan kutular için kuruldukları sıranın tersinden hesaplanıyor. Olduğu gibi alınan bir kutunun içinde kurulan kutu olmaz: içindeki bir değişiklik ona da ulaşırdı |
| Sayaçlarla döngü (B20, üç değişiklik sırayla) | ~2,1 → ~1,8 (3) → ~1,5 (2) → ~0,46 ms (1) |
| Bellek | `gives` `BoxData`'da düz bir `bool`, dolguya sığıyor (kutu 888 baytta kaldı). Nadir alanlarda tutulsaydı her mutlak konumlu elemanın her atası o alanları ayırırdı; `only_the_boxes_that_have_rare_fields_hold_them` bunu yakaladı |
| Reddedilen | Bütün `found` listelerini durumda tek listede tutup ağaca hiç inmemek: verilen elemanların kapsayan bloğun çocukları arasındaki sırası gezinti sırasına bağlı, liste o sırayı yeniden kurmak zorunda kalırdı. Yolu üstündeki bir bloğun çocuklarını hiç okumamak (önceki karenin çocuk listesini tutmak): alanın kardeşleri değişmediği halde body'nin 2000 çocuğu hâlâ okunuyor (0,1 ms), ama yeni bir çocuk ya da `display` değişikliği o listeyi geçersiz kılar; kazanç küçük, risk büyük |
| Test ve mutasyonlar | `a_containing_block_built_again_gets_back_what_is_deep_in_a_box_taken_as_it_was`: mutlak konumlu elemanı bulan paragraf, olduğu gibi alınan bloğun üç blok içinde; ortadaki blok bir karede alttakini olduğu gibi alarak kuruluyor. 7 mutasyonun 7'si yakalandı: bayrak yalnız kutunun kendi `found`'undan (yalnız yeni test), bayrak yalnız kurulan çocuklardan (yalnız yeni test), bayrak hiç yok, yalnız kurulanlar ziyaret ediliyor, `display: none` denetimi yok, tek belirteçli koşu atılıyor, kurulan çocuk eski stilini tutuyor |
| Ölçüm (CPU %12–35; iki ikili bir kez derlenip sekiz tur, sıra her turda değişerek) | Medyanların medyanı, `main` / bu PR: B20 medyan 18,31 / 16,67 ms, p95 21,60 / 18,66 ms, yerleşim 5,92 / 4,41 ms (8 turun 8'ini kazandı). B1 medyan 16,99 / 15,64 ms, yerleşim 5,92 / 4,46 ms (8/8). Makine dünkünden gürültülü (`main`'in B20 medyanı dün 15,8, bugün 18,3); fark turdan tura tutarlı. Chrome referansı değişmedi: 32 sayfa beklenen skorlarında, kutular ve satırlar eskisi gibi eşleşiyor |
| Sıradaki | Yerleşimde kalan ~4,4 ms: `place` (her karede 22 bin kutunun hepsi), Taffy, kutu listesi ve metin (her karede baştan), `Placed::new`. Sonra stilin boş geçişi ve kaydırma/kapsam tabloları |

Dördüncü PR: stil aşamasının boş geçişi.

| Konu | Not |
|---|---|
| Karar | `place`'i artımlı yapmak önceki karenin son yerleşimlerini tutmayı gerektiriyordu (B16'da ~3 MB, M5.13'ün çıkardığı şey) ve statik konum, göreli atom, DOM'a göre konum alt ağaç sınırını aşıyor. Proje sahibi (2026-12-10): önce bellek maliyeti olmayan stil aşaması |
| Stil aşamasının içi (geçici sayaçlar, B20, yüklü makine) | 0 eleman stillendiği halde aşamanın ~%85'i `Restyler::restyle`, gerisi kaynak taraması (`resources.requests`, ~2 ms). `restyle`'ın içi: yazar sayfalarını okumak (`author_styles`) ~%25, `walk` ~%40, Stylo'nun gezintisi ~%15, son yuvaların döngüsü ~%10 |
| Değişiklik 1: yazar sayfalarını boşuna okumamak | `author_styles` her karede bütün ağacı gezip her `<style>`'ın metnini topluyordu. Sayfalar yalnızca bir düğüm eklenince, çıkınca ya da taşınınca ya da bir `<style>`'ın metni değişince değişebilir (öznitelikler okunmuyor). Kare bunların hiçbirini taşımıyorsa okunmuyor. B20'nin tuşu yalnızca bir değeri değiştiriyor; B1'in metin değişikliği `<style>`'ın dışında |
| Değişiklik 2: yapı değişmediyse ağacı gezmemek | `walk` her karede ağacı gezip yeni gelen, giden ve taşınan düğümleri ve durumu değişen elemanları buluyordu, ve bunun için durumları (`states`) ayrı bir gezintide hesaplıyordu. Karede çocuk değişikliği yoksa ve sayfalar baştan kurulmadıysa hiçbir düğüm gelmedi, gitmedi ya da taşınmadı: `restate` yuvaları sırayla okuyup yalnızca durumları karşılaştırıyor. Durum, elemanın kendi durumu (`own_state`) ile üst katman ve etkileşimin koyduğu işaretlerin (`marked_states`) birleşimi; iki yol da aynı iki işlevi kullanıyor. Gezinti kök elemanın yanındaki yuvaları her karede yeniden yapıyor; `restate` onları diğerleri gibi okuyor: stil oraya hiç ulaşmıyor, öznitelikleri değişince yine okunuyor |
| Sayaçlarla (B20, `main` / bu PR, üç tur) | Yazar sayfaları 1,1–1,7 → 0 ms; `walk` 1,3–2,0 → 0,62–0,71 ms. Stylo'nun gezintisi (0,4–0,6) ve son yuvaların döngüsü (~0,45) değişmedi |
| Reddedilen | `walk`'ı her durumda artımlı yapmak (yalnızca değişen düğümlerin durumunu hesaplamak): `:disabled` fieldset atalarından, `:checked` radyo grubundan, hover ve odak atalardan geliyor; her kaynağı ayrı izlemek riskli. Yapı değişmeyen karede bütün yuvaları sırayla okumak tek ve düz bir geçiş |
| Test ve mutasyonlar | `a_sheets_text_changed_in_place_replaces_the_sheet`: `<style>`'ın metin düğümü yerinde değişiyor (çocuk eklenmeden ya da çıkarılmadan), sonra `<style>`'ın dışındaki metin; her kare tam stille karşılaştırılıyor. 9 mutasyonun 8'i yakalandı: stilin metni yok sayılıyor ve hiçbir metin stilde değil (yalnız yeni test), çocuk değişikliği yok sayılıyor, çocuk değişikliğinden sonra da yuvalar okunuyor, sayfalar baştan kurulduktan sonra da yuvalar okunuyor (motor testleri), anlık görüntü yok, işaretler yok, elemanın kendi durumu yok. Kaçan: `restate`'te kök elemanın yanındaki yuvaları gezintinin yaptığı gibi yeniden yapmak. Eşdeğer çıktı: stil oraya hiç ulaşmıyor, yuvanın kaybedecek stili yok, öznitelikleri değişince yine okunuyor; dal kaldırıldı |
| Ölçüm (CPU %21–54, çok yüklü; iki ikili, sekiz tur, sıra değişerek) | Kare toplamları yükte kullanılamaz durumda. Stil sütunu, medyanların medyanı, `main` / bu PR: B20 5,93 / 3,89 ms (8 turun 7'si), B1 6,55 / 5,49 ms. Chrome referansı değişmedi: 32 sayfa beklenen skorlarında |
| Sıradaki | Stil aşamasında kalan: kaynak taraması (`resources.requests`, her karede belge boyunca), Stylo'nun gezintisi, son yuvaların döngüsü (her yuvanın stilini öncekiyle karşılaştırıyor) ve `computed`'ın her karede kopyası. Sonra kaydırma/kapsam tabloları ve `place` |

Beşinci PR: kaynak taraması yalnızca yeni bir URL çıkabilecek karede.

| Konu | Not |
|---|---|
| Stil aşamasının içi (#152'den sonra, geçici sayaçlar, B20, yüklü makine) | `requests` ~1,7 ms (aşamanın ~%40'ı), `restate` ~0,9, Stylo'nun gezintisi ~0,8, son yuvaların döngüsü ~0,6, `Styles`'ın kopyası ~0,1 |
| Değişiklik | Host'tan istenecek URL'ler için belge her karede iki kez baştan geziliyordu: görüntüler (`src`, `background-image`) ve fontlar (metin, `lang`, font özellikleri), her düğümde bir liste ayırarak. Yalnızca hiç değişiklik taşımayan kare atlanıyordu; bir tuş değişiklik taşır. URL'ler `src`'den, stillerden ve fontlar için metinden ve `lang`'den gelir: metin, öznitelik, çocuk ve hiçbir elemanın stili değişmediyse ve kaynaklar aynıysa (host'un font kataloğu dahil) kare önceki karenin istemediği bir URL adlandıramaz. Alanların gösterdiği, işaretli olan, üst katmandaki değişiklik bir URL adlandırmaz. Her kare ya tarıyor ya da böyle bir kare: adlandırılan her URL istenir |
| Reddedilen | Taramayı ucuzlatmak ya da değişen düğüme göre artımlı yapmak: ikisi de bulacak bir şeyi olamayan karede bir gezinti ya da düğüm başına bir kayıt tutar |
| Test ve mutasyonlar | `text_changed_in_place_asks_for_its_font` (metin düğümünün verisi yerinde değişiyor), `text_added_asks_for_its_font` (bir metin düğümü ekleniyor; stil değişmiyor), `an_images_new_source_is_asked_for` (`src` değişiyor). Koşulun her parçasını silen 6 mutasyonun 5'i yakalandı: metin, öznitelik, çocuk (yeni testler), stil değişikliği (`a_url_the_pointer_names_is_asked_for`), kaynak sürümü (`fonts_the_host_offers_later_are_asked_for`). Kaçan: `changes.everything`. Eşdeğer: her yükleme `Resources::new_document`'tan geçer ve kaynak sürümünü artırır; koşul kaldırıldı, yorum nedenini söylüyor |
| Ölçüm (CPU %21–41; iki ikili, sekiz tur, sıra değişerek; medyanların medyanı, `main` / bu PR) | B20 stil 2,76 / 1,56 ms (8/8), medyan 17,12 / 15,27 ms (7/8), p95 20,44 / 19,73 ms (6/8). B1 stil 4,39 / 4,31: metin değiştirdiği için taramaya devam ediyor. Chrome referansı değişmedi: 32 sayfa beklenen skorlarında |
| Bulunan açık (önceden var) | Font taraması alanların değerini (`value`) ve `placeholder`'ı okumuyor: bir alana yazılan, host fontu gerektiren bir karakter (ör. Çince) için font hiç istenmiyor; testi de yok. Bu PR davranışı değiştirmiyor (değer değişikliği zaten URL adlandırmıyordu). IME denetiminden önce ayrı PR: değişen alanların değeri taranır, bütün belge değil |
| Sıradaki | Alan değerlerinin fontu (yukarıdaki açık). Sonra stil aşamasında kalan: `restate`, Stylo'nun gezintisi, son yuvaların döngüsü (her yuvanın stilini öncekiyle karşılaştırıyor) |

Altıncı PR: alanların, düğmelerin ve seçimlerin gösterdiği metnin fontu.

| Konu | Not |
|---|---|
| Açık (beşinci PR'da bulundu, daha önce de vardı) | Host'tan istenen fontlar yalnızca metin düğümlerinden okunuyordu. Bir metin alanı değerini, giriş yönteminin oluşturduğunu ya da `placeholder`'ını; bir giriş düğmesi ve açılır seçim bir etiket gösteriyor. Hiçbiri metin düğümü değil: yalnızca host fontunun çizdiği bir karakter (ör. giriş yöntemiyle yazılan Çince) için font istenmiyor, karakter gömülü fontun kutusu olarak kalıyordu |
| Değişiklik | Layout'un tek işlevi `shown_text`: bir elemanın, tuttuğunun yerine gösterdiği metin (alan, giriş düğmesi, açılır seçim). Tam tarama artık bu metni de elemanın stili ve diliyle okuyor. Yalnızca değer, işaret ya da üst katman değiştiren karede (beşinci PR'ın atladığı kare) değeri ya da oluşturması değişen alanların ve seçeneği değişen seçimlerin (`select_around`) metni okunuyor, bütün belge değil: B20'nin kazancı korunuyor |
| Reddedilen | Değeri değişen her karede tam taramaya dönmek: B20'nin her tuşunda belgeyi yeniden gezer, beşinci PR'ın kaldırdığı maliyet |
| Test ve mutasyonlar | Motor testleri (katalogda `Erk Test` Han için yedek): `a_fields_value_asks_for_its_font`, `what_an_input_method_composes_asks_for_its_font`, `a_placeholder_asks_for_its_font`, `an_input_buttons_label_asks_for_its_font`, `the_option_a_select_shows_asks_for_its_font`; beşi de `main`'de kırılıyordu. Piksel testi: `a_fields_value_falls_back_as_text_does` (alanın `中文` değeri host fontunun iki karesiyle çiziliyor). 8 mutasyonun 8'i yakalandı: alan metni, düğme etiketi, seçim etiketi yok; tam tarama elemanları atlıyor; değerler okunmuyor; işaretler okunmuyor; seçimin yerine seçenek okunuyor; okunan metin hiç istenmiyor |
| Ölçüm | B20'de tarama sayaçla 0,001 ms (bench'in font kataloğu yok; olsa tek alanın metni okunur). A/B (CPU %17–54) gürültü içinde: B20 stil 2,33 / 2,58 ms, bu PR'ın dokunmadığı layout turlar arasında 3,9–9,6 ms. Chrome referansı değişmedi: 32 sayfa beklenen skorlarında |
| Sıradaki | Stil aşamasında kalan: `restate`, Stylo'nun gezintisi, son yuvaların döngüsü. Sonra kaydırma/kapsam tabloları ve `place` |

Yedinci PR: yalnızca gezintinin ulaştığı yuvalar.

| Konu | Not |
|---|---|
| Ölçüm (#154'ten sonra, geçici sayaçlar, B20) | Stylo'nun gezintisi bir tuşta ~0 ms: stillenecek bir şey yok. "traverse" kalemi bütünüyle `StyledTree::link` (~0,6 ms): her yuvaya bir tutamaç, ve belgede olanlara düğümünü vermek için bütün belgenin gezintisi. Ardından son yuva döngüsü (~0,5 ms) her yuvanın stilini öncekiyle karşılaştırıyordu |
| Değişiklik 1: `link` gezmeden | Yuvalar düğümünü zaten biliyor (`Slot::owner`): `walk` belgedeki düğümlere yuvalarını veriyor ve diğerlerini boşaltıyor, `fresh_slots` yalnızca kökten ulaşılanlara veriyor, `walk`'sız karede hiçbir düğüm gelmiyor ya da gitmiyor. Tutamaçlar kimliği oradan alıyor. `StyledTree::new` bu koşulu sözleşmesine yazıyor; hata ayıklama derlemesi (testler ve fuzz) belgeyi yine geziyor ve her tutamacın kendi indisindeki düğümü taşıdığını `debug_assert` ile denetliyor |
| Değişiklik 2: yalnızca ulaşılan yuvaları okumak | Gezinti bir elemanın stilini yalnızca `ensure_data`'nın verdiği veride yazıyor, `clear_data` ile siliyor: `StyledNode` ikisinde elemanı bir listeye yazıyor, `traverse` listeyi döndürüyor. `walk`'sız kare yalnızca bu elemanların stilini karşılaştırıyor; `walk` yuva yapıp boşalttığı için onun karesi hepsini okumaya devam ediyor. Aynı eleman iki kez gelirse ikincisi stili okunmuş buluyor; hasar listesini sırasıyla okuyan yok (`all`, `is_empty`, kümeye ekleme), bu yüzden sıralanmıyor |
| Reddedilen | Hiçbir şeyin gerekmediği karede gezintiyi hiç çalıştırmamak: Stylo'nun işi olup olmadığına sayfa boşaltması, anlık görüntüler ve yeniden stil ipuçları karar veriyor; bu kararı dışarıda kopyalamak kaçan bir yeniden stilin saklandığı yer. Ulaştığını not etmek kararı yerinde bırakıyor |
| Test ve mutasyonlar | Restyle testleri her kareyi tam stille, motor testleri tam karede karşılaştırıyor. İlk turda 7 mutasyonun 3'ü yakalandı: `clear_data` not edilmiyor (`a_transition_ends_when_its_element_stops_being_shown`), `walk` karesi de yalnızca ulaşılanları okuyor (`an_element_outside_the_root_element_has_no_style`), tutamaç kimliği yanlış. Kaçanlar: `ensure_data` ve `mutate_data` birbirini örtüyordu (`mutate_data` `None` dönse de not ediyordu, Stylo çocuklarda da çağırıyor); stil yalnızca `ensure_data`'nın verisine yazıldığı için `mutate_data`'nın notu kaldırıldı, sonra `ensure_data` mutasyonu yakalandı (`a_class_restyles_only_the_element_it_is_on` ve diğerleri). Sıralama ve tekilleştirme eşdeğerdi, kaldırıldı. Son kodda 5 mutasyonun 5'i yakalanıyor (listenin hiç okunmaması dahil) |
| Ölçüm (CPU %23–38; iki ikili, sekiz tur, sıra değişerek; medyanların medyanı, `main` / bu PR) | Sayaçla `link` 0,57–0,78 → 0,18–0,22 ms (kalan tutamaçların kendisi), döngü 0,45–0,54 → 0. B20 stil 2,29 / 1,22 ms (8/8), medyan 21,45 / 20,02 ms (7/8); B1 stil 6,28 / 5,37 ms (6/8). Chrome referansı değişmedi: 32 sayfa beklenen skorlarında |
| Sıradaki | Stil aşamasında en büyük kalan `restate` (~0,8 ms): her elemanın kendi durumunu yeniden hesaplıyor. Ondan sonra `link`'in tutamaçları (~0,2) ve `Styles`'ın kopyası (~0,1). Sonra kaydırma/kapsam tabloları ve `place` |

Sekizinci PR: yalnızca durumu değişebilecek elemanlar.

| Konu | Not |
|---|---|
| Ölçüm (#155'ten sonra, geçici sayaçlar, B20) | `restate` her tuşta 18.007 yuvayı ve 10.005 elemanı okuyordu; kendine ait durumu olan tek eleman odaktaki alan. Çağrının kendisi 0,93–1,21 ms (dört tur, 63 kare, medyan). Eleman başına süre ölçülemedi: iki `Instant` okuması 10.005 elemanda çağrı kadar sürüyor |
| Değişiklik | Bir elemanın durumu, üst katmanın ve kullanıcının üzerine koyduğu (`marks`: hover, active, focus ve ataları, modal, popover) ile kendi durumu. İşaretler yalnızca bir önceki ya da bu karede işaretli elemanlarda değişir: restyler onları kısa bir liste olarak saklıyor. Kendi durumu özniteliklerini ve işaretlenmişliğini izliyor, karenin değişiklikleri ikisini de adlandırıyor: günlük işaretlenmişliği değişen her kontrolü (radyo grubundaki komşu, seçenekler dahil) yazıyor, fuzz kâhini bunu belgenin tam farkıyla karşılaştırıyor. Adlandırmadıkları tek girdi çevredeki `fieldset` ya da `optgroup`'un `disabled` özniteliği: `disabled` değiştiren kare eskisi gibi her elemanı okuyor. Önceki karenin anlık görüntü bayrakları da her yuvada siliniyordu; artık yalnızca görüntüsü olan yuvalarda. Hata ayıklama derlemesi daraltılmış geçişten sonra her durumu yeniden hesaplayıp `debug_assert` ile karşılaştırıyor |
| Reddedilen | Tam geçişi tutup elemanı ucuzlatmak (form aramalarından önce bir ad denetimi): maliyetin çoğu 18.000 yuvaya ve düğümlerine dokunmak, ucuzlayan eleman da buna dokunuyor. Daha önce reddedilen artımlı `restate`'in gerekçeleri (`:disabled` fieldset atalarından, `:checked` radyo gruplarından, hover/focus atalardan) burada karşılanıyor: ilki tam okumaya dönüyor, ikincisini günlük, üçüncüsünü işaret listesi veriyor |
| Test ve mutasyonlar | Yeni testler: `disabling_a_fieldset_restyles_the_controls_in_it`, `checking_a_radio_restyles_the_one_it_unchecks`, `a_link_given_an_href_restyles_as_a_link`. 7 mutasyonun 7'si yakalanıyor (önceki karenin işaretleri, bu karenin işaretleri, değişen öznitelikler, işaretlenen kontroller okunmuyor; `disabled` tam okumaya dönmüyor; bayraklar silinmiyor; bir bayrak kalıyor), `debug_assert` kapalıyken de: her biri kendi testince |
| Ölçüm (`main` / bu PR) | Sayaçla `restate` 0,93–1,21 → 0,015–0,022 ms. A/B makine çok yüklüyken (CPU %55–100, kare medyanları dünkünün üç katı): B20 stil 3,70 / 1,24 ms (8/8); medyanlar ve B1 gürültü içinde. Chrome referansı değişmedi: 32 sayfa beklenen skorlarında |
| Sıradaki | Stil aşamasında kalanlar `link`'in tutamaçları (~0,2 ms) ve `Styles`'ın `computed` kopyası (~0,1 ms). Sonra kaydırma/kapsam tabloları ve `place` |

Dokuzuncu PR: ince tutamaçlar, kopyalanmayan stiller.

| Konu | Not |
|---|---|
| Ölçüm (#156'dan sonra, geçici sayaçlar, B20) | Stylo bir tuşta hiçbir şey stillemiyor; restyle ~0,5 ms. `link` 0,23–0,29 ms: 18.007 yuvanın her birinin sahibini okuyup tutamacına yazıyordu. `Styles`'ı kurmak 0,11 ms: restyler'ın 18.007 stilinin kopyası, her biri bir referans sayımı; önceki karenin kopyası da her biri bir sayımla bırakılıyordu |
| Değişiklik 1: ince tutamaç | Tutamaç ağacını ve yuvasını tutuyor, düğümü gezinti sorunca yuvadan okuyor (`StyledNode::id`): `link` yuva başına iki işaretçi yazıyor, hiçbir yuva okumuyor |
| Değişiklik 2: paylaşılan stiller | Restyler ile `Styles` aynı stil listesini paylaşıyor (`Arc`). Sayfa önceki karenin `Styles`'ını restyle'dan önce bırakıyor, restyler listeyi yerinde değiştiriyor; tutan bir çağıran doğru stilleri yine alıyor, yalnızca kopyalanmış. Sayfanın önceki `Styles`'tan okuduğu tek şey, stili değişen elemanların eski stili (yeniden boyamayı layout'tan ayırmak için, `only_repaints`); yeni `Styles` bunu hasarın yanında taşıyor: `Styles::before` |
| Reddedilen | Tutamaçları gezinti düğümlere ulaştıkça yapmak: `ErkNode` tek işaretçi (Stylo'nun paylaşım önbelleği bunu istiyor), tutamaçların adresi gezinti boyunca kımıldamamalı; Stylo tutamaçları tutarken dolan bir düğüm→tutamaç tablosu ya `unsafe` ya da her biri için bir kilit ister |
| Test ve mutasyonlar | Yeni test: `the_styles_keep_what_each_restyled_element_had_before` (her hasarlı elemanın eski stili hasar sırasıyla, `unchanged` onları da boşaltıyor). 5 mutasyonun 5'i yakalanıyor: tutamacın düğümü yok, eski stil yerine `None`, eski yerine yeni stil, `unchanged` eskileri tutuyor, `only_repaints` yeniyi kendisiyle karşılaştırıyor. Sayfanın önceki `Styles`'ı bırakmaması yalnızca hızı düşürür, test edilemez; sayaçla doğrulandı: yuva döngüsü 0,001 ms, kopya orada da yok |
| Ölçüm (`main` / bu PR) | Sayaçla, sırayla: `link` 0,23–0,29 → 0,08–0,09 ms, `Styles` 0,11 → 0,001 ms. A/B (CPU %15–56, sekiz tur, medyanların medyanı): B20 stil 0,40 / 0,22 ms (8/8), medyan 13,24 / 12,63 ms (6/8); B1 stil 3,93 / 3,76 ms (7/8), medyan 15,13 / 14,57 ms (6/8). Chrome referansı değişmedi: 32 sayfa beklenen skorlarında |
| Sıradaki | B20'nin stil aşaması 0,22 ms'ye indi; kare artık layout'ta (~4,3 ms) ve sonrasında. Sıradaki M5.14 kalemleri: kaydırma/kapsam tabloları ve `place` |

Onuncu PR: alanın metni için kaydırma tablolarını yamamak.

| Konu | Not |
|---|---|
| Ölçüm (#157'den sonra, geçici sayaçlar, B20) | Display list aşaması ~4,7 ms: kaydırma tablosu (`Scrolling::new`) ~1,5 ms, kapsam tablosu (`Extents::new`) ~1,0–1,2 ms, liste ~1,0–1,1 ms. İki tablo da her kutuyu, stilini ve layout'unu geziyordu; değişen tek şey odaktaki alanın metni. Tablolar yalnızca hiçbir şey değişmeyen karede korunuyordu. Stillerin `Arc`'ını ödünç okumak (sayım artırmadan) ölçülebilir bir şey kazandırmadı, bırakıldı |
| Değişiklik | Metin düğümü, öznitelik, çocuk ve stil değiştirmeyen, kaynakları aynı kare belgenin yapısını ve tabloların okuduğu her stili koruyor. Layout her kutuyu yerinde ve aynı bıraktıysa yalnızca bazı kutuların metni başka ölçülüyor: `Layouts::text_changed_since` bunları adlandırıyor. Her biri metnini kendi kaydırma kabında kırpıyor ve içinde kutu tutmuyorsa (metin alanı gibi), kabın ulaştığı yalnızca o metin: önceki karenin tabloları korunuyor, o kaplar yeniden ölçülüyor (`Scrolling::with_text_changed`), kapsamları ve atalarınınki yeniden hesaplanıyor (`Extents::with_text_changed`). Aynı karede başka bir kap kaydıysa tuttuğu kımıldıyor: kare geziyor. Hata ayıklama derlemesi (testler ve fuzz) her yamayı bir gezintiyle bit bit karşılaştırıyor (`debug_assert`) |
| Reddedilen | Gezintinin içinde yeni layout'u eskisiyle kutu kutu karşılaştırıp kımıldamayanı atlamak: maliyet gezintinin kendisi (her kutunun stilini ve layout'unu okumak); yama yalnızca değişen kutuları ve atalarını okuyor |
| Test ve mutasyonlar | Yeni testler: `a_value_set_in_a_field_patches_the_tables_a_walk_would_make`, `a_field_scrolled_past_its_shortened_text_scrolls_back`, `a_text_area_given_more_lines_patches_where_its_text_reaches`, `a_value_that_moves_a_box_walks_the_boxes`, `a_container_scrolled_in_the_frame_a_value_changes_walks_the_boxes`, `a_field_restyled_in_the_frame_its_value_changes_walks_the_boxes`, `a_patch_measures_only_a_scroller_whose_text_is_all_it_holds`; sayfa testleri her kareyi kâhinle de karşılaştırıyor. İlk turda 8 mutasyonun 6'sı yakalandı. Kaçanlar: stilin değişmesi yamayı durdurmuyor (test eklendi, yakalanıyor); kapsamın kutunun kendisinin olması (slot denetimi): "kutu tutuyor mu" denetimi bunu zaten kapsıyor (kapsamı açan kutu bu kutuyu da tutuyor), denetim `debug_assert`'e çevrildi. Son kodda 7 mutasyonun 7'si yakalanıyor: eski erişim kalıyor, kapsamlar korunuyor, kayan başka kap durdurmuyor, kımıldayan kutu durdurmuyor, kutu tutan kap yamalanıyor, değişen metin not edilmiyor, stil değişikliği durdurmuyor |
| Ölçüm (`main` / bu PR) | Sayaçla B20'de tablolar 2,5 → 0,46 ms; kalanı layout karşılaştırmasının her kutuyu okuması. A/B (CPU %13–71, sekiz tur, sıra değişerek, medyanların medyanı): B20 medyan 13,00 / 10,78 ms (6/8). B1 yamanın yolundan geçmiyor (metin düğümü değişiyor): 16,23 / 17,47 ms gürültü içinde; dokunulmayan stil ve layout da toplamla birlikte oynuyor, turun ikinci koşusu çoğunlukla yavaş. Chrome referansı değişmedi: 32 sayfa beklenen skorlarında |
| Açık soru | Satır içi bir `textarea`'ya satır eklenince layout değişiyor (taban çizgisi son satırla kayıyor gibi); Chrome'la karşılaştırılmadı. Testte `display: block` kullanıldı |
| Sıradaki | Yamada kalan layout karşılaştırması (~0,4 ms), listenin bant yeniden kurulumu (`Content::build` ~1 ms), ve `place`'in artımlı yapılması (B16'da ~3 MB bellek: kullanıcı kararı) |

On birinci PR: yalnızca değeri değişen alanları yeniden listelemek.

| Konu | Not |
|---|---|
| Ölçüm (#158'den sonra, geçici sayaçlar, B20) | Bandın listesi (`Content::build`) her tuşta ~1,05 ms: 922 öğenin hepsi, yığılma bağlamı gezintisinde. Kırpma (`clipped`) 0,05, üst katman 0,05 ms. Önceki karenin listesi yalnızca hiçbir şey değişmeyen karede korunuyordu |
| Değişiklik | Tabloları yamalanan (onuncu PR) ve yalnızca değerleri değişen (işaretlenen kutu yok, üst katmanda değişiklik yok) kare, o alanlar dışında listenin okuduğu her şeyi önceki kare gibi okuyor: belge, stiller, kutular, bant, gösterilen kaydırma çubukları. Önceki karenin listesi korunuyor, yalnızca alanların öğeleri yeniden yapılıyor (`Content::with_relisted`). Alan metnini kendi kaydırma kabında çiziyor ve kutu tutmuyor: öğeleri kapsamının öğeleri, art arda. Liste her kapsamın öğelerinin yerini, onları kırpmalarına koyarken not ediyor (`Run`); alanın öğeleri orada değiştiriliyor, sonrakiler kaydırılıyor. Alanın kendi metni `add_box`'tan ayrıldı (`own_text`), iki yol aynı kodu çalıştırıyor. Hata ayıklama derlemesi her yeniden listelemeyi taze bir listeyle öğe öğe karşılaştırıyor (`Content::fresh`: boyadığını uyandırıyor, hiçbir şeyi uyutmuyor, korunan liste gibi) |
| Tam listeye dönülen yerler | Dönüşüm içindeki alan (öğeleri başka koordinatlarda, hiçbiri dışarıda bırakılmıyor); içeriği başkasının kapsamında olan kutu (giriş düğmesinin etiketi); öncesinde ya da sonrasında öğesi olmayan alan (koyacak yer yok, ya da geride boş bir kırpma kalır); başka kaydırma çubukları. Alanın kutu tutmaması bir `debug_assert`: değeri değişen bir eleman kutu tutamıyor, denetim ulaşılamaz bir yolu koruyordu |
| Reddedilen | Her öğeyi düğümüyle etiketleyip herhangi bir kutunun öğelerini değiştirmek: değerin değiştirdiği tek kutular alanlar, onların öğelerini kapsamları zaten söylüyor; etiket her öğeye bellek ekler |
| Test ve mutasyonlar | Yeni testler: `a_value_set_in_a_field_lists_only_its_own_items` (aynı genişlikte değer dahil: ölçüsü değişmeyen alan da listeleniyor), `a_field_emptied_lists_the_band_again`, `a_value_set_with_a_box_checked_lists_the_band_again`, `a_field_in_a_transform_lists_the_band_again`, `a_button_given_another_value_lists_the_band_again`, `two_fields_given_more_lines_list_each_where_it_now_is`, `a_field_under_the_pointer_lists_its_scroll_bar_again`, `a_value_set_as_the_pointer_leaves_a_scroller_lists_the_band_again`; her biri kareyi kâhinle de karşılaştırıyor. İlk turda 9 mutasyonun 6'sı yakalandı; kaçanlar (sonraki kapsamlar kaydırılmıyor, başka çubuklar durdurmuyor, alanın kendi çubuğu yeniden yapılmıyor) için son üç test eklendi. Son kodda 9 mutasyonun 9'u yakalanıyor |
| Ölçüm (`main` / bu PR) | B20'de listelenen öğe 922 → 1. A/B (CPU %15–80, sekiz tur, sıra değişerek, medyanların medyanı): B20 display list 2,11 / 0,69 ms (8/8), medyan 13,63 / 12,09 ms (6/8). B1 bu yoldan geçmiyor (metin düğümü değişiyor): display list 5,02 / 5,45 ms; ikinci koşan ikili dört turun dördünde yavaş, ilk koşan dördün üçünde hızlı, fark sıradan. Chrome referansı değişmedi: 32 sayfa beklenen skorlarında |
| Sıradaki | B20'nin karesi artık layout (~5 ms) ve raster (~4,5 ms). Layout için `place`'in artımlı yapılması (B16'da ~3 MB bellek: kullanıcı kararı); tabloların yamasında kalan layout karşılaştırması (~0,4 ms) |

On ikinci PR: yalnızca yeri değişen kutuları yeniden yerleştirmek.

| Konu | Not |
|---|---|
| Ölçüm (#159'dan sonra, geçici sayaçlar, B20) | Layout ~4,1–5 ms: `place` 1,4–1,9, kutu listesi 0,6–0,9, Taffy 0,6–0,8, metin 0,5–0,7, kurucu 0,4–0,6, `Placed::new` 0,2. `place` her tuşta bütün kutuları (B20'de 10 005) yuvarlayıp yerleştiriyordu |
| Karar | Proje sahibi (2026-12-11): önceki karenin yerleşimini tutmanın bellek maliyeti (B16'da ~3 MB) kabul. Ölçülen: +3,7 MB |
| Gözlem | Bir kutunun son yerleşimi yalnızca kendi yuvarlanmamış yerleşimine ve ebeveyninin yuvarlanmamış mutlak konumuna bağlı. Son mutlak konumu ebeveyninkiyle yuvarlanmış ofsetinin toplamı, bu da kendi yuvarlanmamış mutlak konumunun yuvarlanmışı (kökün ebeveyni sıfırda). Yuvarlanmamış yerleşimi aynı kalan, ebeveyni kaymayan kutu olduğu yerde kalır |
| Değişiklik | Kare önceki karenin yerleşimini tutuyor (`Placing`: her kutunun son yerleşimi ve yuvarlanmamış mutlak konumu, gezintinin topladığı elemanlar, statik konumlar, paragraflar). Yeniden yerleştirilenler: bu karede kurulan kutular, Taffy'nin başka bir yuvarlanmamış yerleşim verdiği kutular (`set_unrounded_layout` karşılaştırıyor) ve mutlak konumu değişen her kutunun altındakiler (`place_again`). Gezinti yalnızca onlara iniyor: her birinden yukarı doğru işaretlenen bağlarla. Elemanın DOM atasına göre ofseti, sonraki karenin okuduğu yerleşime değil, karenin verdiği kutulara yazılıyor |
| Ağacın şekli | Yerleşim yalnızca ağaç şeklini koruyorsa tutuluyor: kurulan her kutunun çocukları aynı kutular, atom kaydırması kazanılmamış ya da yitirilmemiş, arena büyümemiş. Kutu eklenmesi, çıkması, yer değiştirmesi ve statik konum (yer tutucuyla) kurulan bir ebeveynin çocuklarını değiştiriyor. Statik konuma taşınan ya da göreli ofsetle kayan bir kutu olan kare yerleşimi tutmuyor: o kutular yerleştirmenin koyduğu yerde değil |
| Yeniden adlandırma | B20'nin alanı gövdenin anonim paragrafında: kurulan bir blok anonim paragraflarını her karede yeni bir slotta yeniden yapıyor. Anahtarıyla (`old_index`, kurucunun önbellek için kullandığı eşleme) eski kutu olan yeni kutu aynı kutu sayılıyor, çocuklar bu eşlemeyle karşılaştırılıyor ve yerleşimdeki kaydı yeni slota taşınıyor (`Placed::rename`). İlk A/B'de bu yokken B20 her karede tam yola düşüyordu: B1'in layout'u yarıya inmiş, B20'ninki değişmemişti |
| Hata ayıklama denetimi | Her artımlı kareden sonra bütün kutular yeniden yerleştirilip ağaçtaki her kutu için karşılaştırılıyor (`Placing::places_as`: kayıtların sırası yeniden adlandırmayla değişebiliyor). Bütün testler, fuzz'lanan host çağrıları dahil |
| Reddedilen | Değişen kutuları son yerleşimleri önceki kareninkiyle karşılaştırarak bulmak: iki karenin yerleşimlerini birlikte tutmayı ve her kutuyu okumayı gerektirir, kaldırılan gezintinin kendisi |
| Test ve mutasyonlar | Yeni testler (her biri her karede tam bir layout'la kutu kutu karşılaştırıyor): `a_frame_places_again_only_the_boxes_that_moved`, `text_changed_in_place_places_its_box_and_those_above`, `an_anonymous_paragraph_made_again_places_only_it_and_those_above`, `a_box_added_places_every_box_again`, `a_box_at_its_static_position_places_every_box_again`, `a_box_built_again_as_nothing_is_placed_again`, `a_box_at_its_static_position_in_a_box_kept_places_every_box_again`, `an_arena_grown_places_every_box_again`, `a_box_taking_a_static_position_places_every_box_again`, `a_paragraph_moving_an_atom_places_every_box_again`. İlk turda 17 mutasyonun 5'i yakalandı. Kaçanlar için son beş test eklendi (sıfıra inen kutu, korunan kaptaki statik konum, arenanın büyümesi: yeniden kurulmayan bir bloğun anonim kutusu, statik konum kazanan kutu, atom kaydırması). Ebeveyn, eleman, ağaçta olma, slotun kutusu, statik konum ve yetim kutu koşulları eşdeğer çıktı (ebeveynin çocukları zaten değişiyor) ve kaldırıldı; yeniden adlandırılan paragrafın atom koşulu da eşdeğer (atom kaydıran kare yerleşimi tutmuyor). Son kodda 12 mutasyonun 11'i yakalanıyor |
| Açık kalan | Üst işaretleri kaldıran mutasyon kaçıyor: yeniden yerleştirilen her kutunun ataları da yeniden yerleştiriliyor (kurulanların ataları kurulan, Taffy'nin değiştirdiklerinin ebeveyni şimdiye dek hep kurulan ya da değişen). Taffy'nin aynı boyutu verip çocuklarını başka yere koyduğu bir kutu bunu bozar; sayfası kurulamadı (float bu motorda satırları kaydırmıyor). İşaretler tasarım gereği duruyor, hata ayıklama denetimi böyle bir kareyi yakalar |
| Ölçüm (`main` / bu PR) | B20'de yerleştirilen kutu 10 005 → 5. A/B (CPU %12–42, sekiz tur, sıra değişerek, medyanların medyanı): B20 layout 4,88 / 3,40 ms (7/8), medyan 10,34 / 8,29 ms (7/8), p95 17,88 / 11,90 ms (6/8); B1 layout 4,59 / 3,00 ms (7/8). B16 bellek (Windows, dhat): cards canlı 56,73 / 60,44 MB, tepe 63,38 / 67,09 MB (Linux bütçesi 62,9 / 71,0 MB, yükseltme gerekmedi); küçük sayfada fark yok (statik konumlu kutusu var, yerleşim tutulmuyor). Chrome referansı değişmedi: 32 sayfa beklenen skorlarında |
| Sıradaki | B20 layout'unda kalan: kutu listesi ve metin (her karede bütün kutular), Taffy, kurucu; tabloların yamasında kalan layout karşılaştırması (~0,4 ms). Sonra raster (~4,5 ms) |

On üçüncü PR: önceki karenin kutu listesine yalnızca değişen kutuları yazmak.

| Konu | Not |
|---|---|
| Ölçüm (#160'tan sonra, geçici sayaçlar, B20) | Layout ~3,4 ms: kutu listesi 1,3–2,7, metin 0,7–1,3, Taffy 0,8–1,2, kurucu 0,5–0,8, DOM'a göre ofsetler 0,14–0,28. Sayfa her tuşta 10 000 kutuluk listeyi baştan kuruyor, kareden sonra eskisini serbest bırakıyor; tabloların yaması da yeni listeyi eskisiyle kutu kutu karşılaştırıyordu (`text_changed_since`) |
| Değişiklik | Sayfa geçersiz kalan son layout'u (`Layouts`) atmak yerine `layout_over`'a veriyor. Kare yerleşimi tutup yalnızca bazı kutuları yeniden yerleştirdiyse (`place_again` artık yerleştirdiği kutuları ve mutlak konumlarının değişip değişmediğini döndürüyor) o listeye yalnızca şunlar yeniden yazılıyor: yeniden yerleştirilen kutular, anonim paragrafı yeniden yerleştirilen bloklar ve DOM atasının mutlak konumu değişen elemanlar. Metin aşaması da yalnızca bunlar için koşuyor. Yama, metni başka ölçülen slotları da veriyor (`Since::Patched`): tabloların karşılaştırması kalkıyor. Tam kurulumda (`Since::Fresh`) son layout karşılaştırma ve kareden sonra serbest bırakılmak için geri veriliyor |
| DOM ataları | Yeniden yerleştirilen bir atanın altındaki her elemanı yazmak B20'de gövdenin 10 000 çocuğunu yazmak demekti: gövde alanın paragrafıyla her tuşta yeniden kuruluyor. Yalnızca mutlak konumu değişen ataların elemanları yazılıyor |
| Arena | Paragrafa eklenen metin düğümü arenayı kutusuz bir slotla büyütüyor, ağaç şeklini koruyor (testlerde yakalandı). Yama yeni slotları kutusuz ekliyor; slotlar artık eskileri olmadığı için `text_changed_since` gibi "değişiklik listesi yok" diyor, tablolar yürünüyor |
| Hata ayıklama denetimi | Her yamadan sonra kutular baştan kurulup her kutu (yerleşim, metin ve görüntü aynı `Arc`, anonim paragraflar) karşılaştırılıyor; yamanın söylediği değişiklik, eski listenin kopyasıyla `text_changed_since`'in bulduğuna eşit olmalı. Bütün testler, fuzz'lanan host çağrıları dahil. Sayfanın kâhini de her karede aynı display list'i bekliyor |
| Reddedilen | Listeyi her karede kurmaya devam edip yalnızca ayırmayı yeniden kullanmak (eski vektörleri temizleyip doldurmak): yazma ve metin aşaması yine O(n) kalırdı, tabloların karşılaştırması da |
| Test ve mutasyonlar | Yeni testler (her biri her karede tam bir layout'la kutu ve metin karşılaştırıyor): `a_frame_writes_again_only_the_boxes_placed_again`, `text_changed_in_place_writes_its_box_and_tells_it_changed`, `an_element_whose_dom_parent_moved_is_written_again`, `an_anonymous_paragraph_that_moved_writes_its_block_again`, `a_text_node_added_writes_its_paragraph_and_tells_the_slots_changed`, `a_box_moved_to_its_static_position_is_not_written_in_the_last_boxes`; sayfada `a_value_set_in_a_field_writes_its_boxes_in_the_last_layout` (104 kutudan 4'ü yazılıyor). İlk turda 16 mutasyonun 12'si yakalandı. Kaçanlardan statik konuma taşınan kutu için son test eklendi. Büyüyen arenadaki yeni slotun ve yazılan slotun kutusu olup olmadığına bakan iki ön denetim eşdeğer çıktı (kutu eklenmesi ya da çıkması ağacın şeklini değiştiriyor) ve `debug_assert`'e çevrildi; yama artık vazgeçmiyor. Son kodda 14 mutasyonun 13'ü yakalanıyor |
| Açık kalan | Anonim paragrafın bloğunu yazan kural kaçıyor: yeniden kurulan bir düğümün bütün ataları da yeniden kuruluyor, anonim paragrafı yeniden yapılan blok da yeniden yerleştiriliyor. Taffy'nin bloğa dokunmadan anonim paragrafı kaydırdığı bir kare bunu bozar; sayfası kurulamadı. Kural tasarım gereği duruyor (#160'taki üst işaretler gibi), hata ayıklama denetimi böyle bir kareyi yakalar |
| Ölçüm (`main` / bu PR) | B20 benzeri sayfa testinde bir tuşta yazılan kutu: 104'ün 4'ü (önce hepsi). A/B (CPU başka işlerle %25–88 yüklü, sekiz tur, sıra değişerek, medyanların medyanı; yük en çok baştan kurmayı ve serbest bırakmayı yavaşlatıyor, mutlak sayılar şişik): B20 layout 13,88 / 4,93 ms (8/8), medyan 31,02 / 20,26 ms (8/8), p95 40,94 / 25,90 ms (7/8); B1 layout 15,07 / 4,37 ms (8/8). %34–100 yükteki ilk A/B'de de B20 layout'u 8/8 kazandı. B16 belleği aynı (canlı 60,44 MB: bir kez layout ediliyor). Chrome referansı değişmedi: 32 sayfa beklenen skorlarında. Sakin bir makinede yeniden ölçülmeli |
| Sıradaki | B20 layout'unda kalan: Taffy, kurucu, DOM'a göre ofsetler (bütün elemanlar). Sonra raster (~4,5 ms) |

On dördüncü PR: CPU raster'ın glif önbelleğini kareler boyunca tutmak.

| Konu | Not |
|---|---|
| Ölçüm (#161'den sonra, geçici sayaçlar, B20) | Raster ~4,4 ms: `paint_damage` 3,8 (bunun 1,4–1,7'si listenin kaydı, 0,4'ü vello'nun çizimi, 0,3'ü tam boy pixmap), raster'ın kendi kopyası için piksel kopyası 1,0, display list dökümü 0,38, karo özetleri 0,08. Hasar yalnızca 12 288 piksel (bir sıra karo). Listenin kaydında zamanın ~%95'i 17 glif koşusu (~120 glif): glif başına ~15 µs |
| Neden | `paint` ve `paint_damage` her karede yeni bir vello_cpu `Resources` kuruyor. Onun glif ön hazırlık önbelleği (hinting örnekleri ve hint'lenmiş anahatlar) her kare boş başlıyor: her glifin anahattı ve fontun hinting programı her tuşta yeniden çalışıyor. GPU yolu (`gpu.rs`) kendi `Resources`'ını zaten tutuyor |
| Değişiklik | `Rasterizer` bir `vello_cpu::Resources` tutuyor ve CPU'daki her karede (tam ya da hasarlı) onu kullanıyor. `paint` aynı imzayla taze bir önbellekle çiziyor (altın görüntüler, Chrome referansı, sayfanın tek seferlik çizimi); raster `paint_with` ile kendi önbelleğini veriyor |
| Piksel eşitliği | Önbellek çizimi değiştirmiyor: aynı anahtarla (font, glif, boyut, hinting) aynı yol saklanıyor. vello'nun bitmap atlas'ı kapalı kalıyor (varsayılan), çizilen yine anahat. Kısmi kare = tam kare testi artık önbelleği kareler boyunca taşıyor |
| Bellek | Önbellek sınırlı ama kalıcı: kullanılmayan anahat 64 çizimden sonra atılıyor; hinting örnekleri biçim başına en çok 16, yaşa göre atılmıyor (glifo 0.3). B16: small-live 4 762 347 → 5 210 907 bayt (+448 KB, bütçe 5 238 440: 27 KB pay), small-peak 6 889 700 → 7 337 324; cards-live 60 444 798 → 60 598 314 (+153 KB), cards-peak 67 089 253 → 67 242 769. Takas kullanıcıyla konuşuldu ve kabul edildi: tuş başına ~1 ms'ye karşı küçük sayfada ~%9. vello önbelleği dışa açmadığı için yalnızca hinting'i küçültmenin kolay yolu yok; bütçe payı bir sonraki işte darlık çıkarabilir |
| Test ve mutasyonlar | Yeni test `the_raster_keeps_the_outlines_of_the_glyphs_it_painted`: ilk tam karenin anahatları saklanıyor, ikinci (kısmi olduğu denetlenen) karede yeni glifin anahattı onlara ekleniyor (sayı vello_cpu'nun hata ayıklama biçiminden okunuyor; sürüm sabit). `a_frame_painted_again_only_where_it_changed_is_the_whole_frame` artık kısmi ve ilk kareyi kareler boyunca taşınan önbellekle, tam kareyi önbelleksiz çiziyor. Beş mutasyonun beşi yakalandı: `paint_damage` ya da `paint_with` taze önbellekle, raster'ın tam ya da kısmi karesi önbelleksiz, raster önbelleği her kareden sonra atıyor |
| Ölçüm (`main` / bu PR) | Geçici sayaçlarla B20'de listenin kaydı 1,4–1,7 → 0,3 ms. A/B (yalnızca B20, on iki tur, sıra değişerek, yük %5–37, medyanların medyanı): raster 4,24 / 3,18 ms (11/12), kare medyanı 6,10 / 5,12 ms (11/12), p95 7,68 / 6,56 ms. Yükün %11–100 arasında oynadığı ilk A/B sonuçsuzdu (raster 4/8): o turlarda değişmeyen layout sütunu da iki ikili arasında 2–3 kat oynadı. 725 test geçiyor; Chrome referansı değişmedi, 32 sayfa beklenen skorlarında |
| Reddedilen | Hasarı bir öteleme dönüşümüyle küçük bir bağlamda çizmek (tam boy bağlam ve pixmap yerine): koordinatlar f32'ye başka büyüklükte yuvarlanır, kenar yumuşatması nadiren bir birim farklı çıkabilir ve kısmi kare = tam kare kuralı bozulur. vello'nun `RasterizerSettings::offset`'i yalnızca pozitif |
| Sıradaki | Raster'da kalan: raster'ın tuttuğu piksel kopyası (1,0 ms), display list dökümü (0,38), tam boy pixmap (0,3) ve vello'nun tam kare çizimi (0,4) |

On beşinci PR: bir tuşun işini CI'da sınırlamak (kabulün "test" yarısı).

| Konu | Not |
|---|---|
| Neden | Kabul, metin alanına yazarken p95'in hedefi tutmasını "test ve ölçüm"le istiyor. Ölçüm B20'nin (#162'den sonra p95 ~6,5 ms, hedef 16,7). Süre CI'da test edilemez: makineler çok farklı ve gürültülü. Test, bir tuşun işinin belgeyle büyümediğini sayaçlarla gösteriyor; son on PR'ın her biri bir tuşta belgeyi baştan sona gezen bir işi kaldırmıştı ve hiçbirini birlikte koruyan bir test yoktu |
| Test | `a_key_typed_into_a_field_does_work_that_does_not_grow_with_the_page` (engine): B20'nin sayfası (alan, altında B1'in satırları, Tab ile odak), altı tuş, her kare kâhinle denetleniyor. 100 ve 400 satırda her tuşun işi (`page::Work`) birebir aynı olmalı; ayrıca ne olduğu yazılı: stillenen 0, stilin okuduğu yuva 0, yerleşen 5, yerleştirilen 5, yazılan 4 kutu, şekillenen 1, tablolar yamalı, yeniden listelenen 1 öğe |
| Sayaçlar | `page::Work` (yalnızca testte): `FrameStats`, `Styles::read`, `Layouts::placed` ve `written`, tabloların nereden geldiği. `Styles::read` yeni ve her derlemede: stilin değişen stiller için okuduğu yuva sayısı (ağaç gezildiyse hepsi, gezilmediyse Stylo'nun eriştikleri). Ağacı gezmek sonucu değiştirmediği için #152'nin kazancını hiçbir test korumuyordu: gezintiyi her karede açan mutasyon hem stil testlerinden hem ilk sayaçlarla yazılan bu testten geçti |
| İlk tuş | Boş alana yazılan ilk harf bandı baştan listeliyor (311 öğe, sonrakiler 1). `with_relisted` yalnızca öğesi olan bir alanı yeniden listeleyebiliyor: boş alanın listede yeri yok (#159'da yazılı sınır). Bu da belgeyle değil bantla büyüyor; iki boyun eşitliği onu da kapsıyor. B20'nin ısınma kareleri bunu ölçümden saklıyordu |
| Mutasyonlar | Kabul testi: layout'a önceki ağacı vermemek, her kutuyu yeniden yerleştirmek, her kutuyu yeniden yazmak, tabloları gezmek, bandı yeniden listelemek, stilde ağacı her karede gezmek: altısı da yakalandı (sonuncusu yalnızca `Styles::read` eklenince). Sayacın kendisi (`erk-style`'da yeni test `a_frame_that_keeps_the_trees_shape_reads_only_the_slots_it_restyles`): restyle'ın hiç okumadığını söylemesi, gezinti, `unchanged`'in sayacı sıfırlamaması: üçü de yakalandı |
| Açık kalan | Sayılmayanlar: Taffy, kurucu, DOM'a göre ofsetler (bütün elemanlar, B20'de hâlâ O(n)), yazar sayfalarının okunması (#152'nin ilk yarısı: okumak sonucu değiştirmezse görünmüyor), kaynak taraması (#153), raster. Boş alana yazılan ilk harfin bandı listelemesi |
| Sıradaki | B1–B11'in tabana karşı yayımlanması, kabul raporu, `roadmap.md`'de M5 "Bitti". IME ve ekran okuyucu: proje sahibinin elle denetimi |

On altıncı PR: B1–B11 tabana karşı (kabulün ikinci maddesi).

| Konu | Not |
|---|---|
| Yöntem | Taban M5.0'ın kodu: ölçüm aracı `dc72296`'da (her kare baştan, B12 ve B13 eklenmiş, hiçbir artımlı yol yok) ayrı bir worktree'de derlendi. B4 o günden beri değişti (`:has()` yerine kartın sınıfı, M5.3): taban derlemesine bugünkü B4 sayfası verildi, iki taraf aynı sayfayı ölçüyor. Taban ve bugünkü kod (`e387f64`) aynı oturumda tur tur dönüşümlü, altı tur; tablodaki sayı turların medyanı. 800×600, CPU raster, yayın derlemesi, i7-10750H |
| Makine | Yük turdan tura %12–62: taban da şişik (B1 medyanı M5.0'da 333 ms, bugün 544). Oranlar aynı yükü paylaşan turlardan; mutlak sayılar sakin bir makinede daha küçük (en sakin turda B1 p95 10,9 ms, B20 4,7 ms) |
| B9 | B1'in oranı: p95'te 41 kat (737,8 → 17,95 ms), medyanda 39 kat |
| B11 | M5.6'da ölçüldü: 16, 32, 64 px döşemede raster farkı gürültü düzeyinde, 32 kaldı (M5.6 notları) |
| Hedef | Kabulün ölçüsü B20 (metin alanına yazmak): p95 7,18 ms, hedef 16,7 ms. Altı turun p95'leri 4,0–9,2 ms |
| Bulgu | Host'un 10 bin elemanlık sayfada yaptığı tek değişiklikler (B1, B5, B13, B2b) p95'te 15–19 ms, yüklü turlarda hedefin çevresinde; B20'nin yarısı stil ve listede. B1'de stil ~4,5 ms (metin düğümü değiştiği için ağacın şekli değişiyor, stil bütün ağacı geziyor: #152'nin hızlı yolu yalnızca şekli koruyan karelerde) ve liste ~4,9 ms (bant baştan, 929 öğe: #159'un yeniden listelemesi yalnızca alanlar için). Kabulün maddesi değil (ölçü B20); M5'in sonrası için açık iş |
| B8 | Erişilebilirlik ağacı her karede baştan alınıp gönderilenle karşılaştırılıyor: karenin payı turlara göre 10–25 ms (M5.11'deki ölçüm 18,6). B1 ile B8 arasındaki fark bu. Ağaç ancak bir ekran okuyucu bağlıyken alınıyor; günlükten artımlı eşitleme M5'in sonrası için açık iş |
| Ölçüm aracı | Başlığı ("full layout and display list") ve B9/B11 için "artımlı yol gelince" satırı eskimişti; düzeltildi, belge yorumu tabanın commit'ini söylüyor |

B1–B13, taban (`dc72296`) ve bugün (`e387f64`), altı turun medyanı; süreler ms, sayaçlar son kare:

| | Senaryo | §4'ün ölçtüğü | taban medyan / p95 | bugün medyan / p95 | p95 oranı | taban → bugün |
|---|---|---|---|---|---|---|
| B1 | 10 bin eleman, bir metin | Stillenen, yerleşen, boyanan | 544,0 / 737,8 | 14,04 / 17,95 | 41× | stillenen 10003 → 0, yerleşen 10003 → 5, şekillenen 8000 → 1, öğe 26002 → 929 |
| B2 | Bir karede 100 metin | Yerleşim geçişi | 472,9 / 765,2 | 17,70 / 20,95 | 37× | karede bir yerleşim geçişi; yerleşen 10003 → 203, şekillenen 8000 → 100 |
| B3 | 1000 düzey, yaprağa sınıf | Yayılma süresi | 11,2 / 14,1 | 3,93 / 4,71 | 3× | stil 1,72 → 0,60 ms; stillenen 1004 → 1, yerleşen 1004 → 0 |
| B4 | 1000 karttan birine sınıf, içi ona bağlı | Stil süresi, stillenen | 39,6 / 55,3 | 3,75 / 5,57 | 10× | stil 2,44 → 0,43 ms; stillenen 2003 → 2 |
| B5 | `contain: size layout` içinde, 10 bin | Sınırın dışındaki yerleşim | 450,0 / 599,3 | 15,85 / 18,92 | 32× | yerleşen 10004 → 4 (B1'de 5). Sınır, yerleşim sınırı olarak kullanılmıyor: M5.4'te iş zaten birkaç kutuya indiği için gerekmedi |
| B6 | 5000 elemanda imleç | Hasar alanı | 219,7 / 295,1 | 7,38 / 9,39 | 31× | raster 22,4 → 2,9 ms: yalnızca özeti değişen döşemeler (M5.6); hasar alanı ayrıca sayılmıyor |
| B7 | 5000 elemanda sürükleme | p99 | p99 387,8 | p99 10,39 (medyan 7,06) | 37× | 120 Hz'in 8,3 ms'si p99'da yüklü turlarda tutmuyor, medyanda tutuyor |
| B8 | B1, erişilebilirlik ağacıyla | Ağaca giden süre | — | 34,31 / 44,67 | — | ağacın payı 10–25 ms (yukarıda) |
| B10 | Bir karede 100 işlem | Aşama aşama sayı | 483,7 / 636,9 | 20,03 / 26,50 | 24× | günlükte 200 kayıt, birleşince 100 değişiklik, bir yerleşim geçişi (203 kutu), 100 paragraf, bir kare |
| B12 | 10 bin kelimelik paragrafa bir harf | (dış öneri) | 183,8 / 229,4 | 4,51 / 5,72 | 40× | raster 84,5 → 2,4 ms |
| B13 | 10 bin elemanda satır içi renk | (dış öneri) | 502,9 / 648,3 | 12,68 / 15,30 | 42× | yerleşen 10003 → 0, şekillenen 8000 → 0 |

Tabanı olmayanlar, bugün (aynı turlar): B2b (bir metin bir karede 100 kez) 13,96 / 17,20; B15 (kartlı sayfada kaydırma) 9,22 / 12,39; B17 (alanın imleci) 3,92 / 4,89; B18 (100 satırın geçişi) 17,19 / 22,73; B20 (alana yazmak) 5,61 / 7,18. Sayfanın açılması (B14) 1041 ms ve genişlik değişikliği (B19) 1078 ms medyan: bir tuşun karesi değiller; B19'un hedefi olmadığı genişlik değişikliği notunda yazılı.

### M5 kabulü (2026-12-15)

- **10 bin düğümlü belgede metin alanına yazarken p95 hedefi tutuyor (test
  ve ölçüm):** ölçüm B20, alana bir harf: p95 7,18 ms, hedef 16,7 ms (altı
  tur, yüklü makine; en sakin turda 4,7 ms; on altıncı PR). Test
  `a_key_typed_into_a_field_does_work_that_does_not_grow_with_the_page`
  (on beşinci PR): bir tuşun işi aşama aşama sayılıyor ve 100 ile 400
  satırda aynı; CI'da, dokuz mutasyonla denenmiş.
- **B1–B11 tabana karşı yayımlı:** M5.14 notları, on altıncı PR. Taban
  `dc72296`'dan yeniden derlenip aynı oturumda koşuldu; B9 (B1'in oranı)
  p95'te 41 kat.
- **Kısmi kare ile tam kare piksel piksel aynı:**
  `a_frame_painted_again_only_where_it_changed_is_the_whole_frame` ve
  `every_field_an_item_paints_with_is_in_its_digest` (M5.6), kural
  tablosunda muhafız.
- **Bellek hedefleri tutuyor ve bütçesi CI'da:** M5.13'ün kapanışı (proje
  sahibinin kararı, 2026-12-09); B16'nın yığını CI `size` job'ında
  (`check-memory-budget.sh`).
- **Türkçe ve CJK IME girişi çalışıyor:** testler:
  `an_input_method_composes_at_the_caret_and_commits_into_the_value`
  (か, 仮名), `an_input_methods_events_reach_the_page_as_composition_and_text`
  (winit'in IME olayları), `an_input_methods_composition_and_text_come_from_c`
  (C-ABI), Türkçe tuşlar
  `typing_in_a_focused_field_edits_its_value_at_the_caret` (ç) ve B20'nin
  `yazı ğüşiöç`'ü. Elle: proje sahibi `examples/forms.html`'nin yorumundaki
  adımlarla (Türkçe klavye, CJK IME) denedi: çalışıyor (2026-12-15).
- **Bir ekran okuyucu form etiketlerini okuyor:** testler:
  `the_access_tree_names_controls_by_their_labels_and_roles`,
  `the_access_tree_takes_names_from_references_titles_and_known_roles`,
  `a_host_reads_the_access_tree_node_by_node` (C-ABI). Elle
  (`examples/forms.html`): proje sahibi sayfanın yorumundaki adımlarla
  ekran okuyucuyla denedi: etiketler okunuyor (2026-12-15).
- **Açık kalanlar (M5'in sonrası):** host'un 10 bin elemanlık sayfadaki tek
  değişikliği (B1, B5, B13) yüklü turlarda p95'te 15–19 ms: metin düğümü
  değişince stil ağacı geziyor, bant alanlar dışında baştan listeleniyor;
  erişilebilirlik ağacı her karede baştan alınıyor (B8, 10–25 ms); boş
  alana yazılan ilk harf bandı listeliyor; GPU yolunda Electron'un yarısı
  çıtası (M5.13'ün açık sorusu).
