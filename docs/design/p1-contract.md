# Erk Engine — P1: Gömme sözleşmesi (M0.5)

- **Tarih:** 2026-09-30
- **Durum:** ABI v0.22 (M7.6), v0.2 M3.5'te koda indi (`crates/erk-ffi`,
  `include/erk.h`, §10). Değişiklik önce bu belgede, gerekçesiyle yapılır;
  M4–M5 boyunca öğrenilenlerle v0.3 diye ilerler; 1.0'a (M8) kadar kırıcı
  değişiklik hakkı saklıdır.
- **Üst belge:** [p1-embedded.md](p1-embedded.md)

Bu belge, host uygulamayla Erk arasındaki sınırın kurallarını kod yazılmadan
sabitler: tipler, bellek sahipliği, iş parçacığı modeli, callback ömrü, hata
modeli, sürümleme. Amaç, M1 ve M2'de yazılacak Rust çekirdeğinin M3'te C-ABI'ye
uydurulmak için yeniden yazılmak zorunda kalmaması.

Kurallar Rust API'si (`erk`) ve C-ABI (`erk-ffi`) için aynıdır; C-ABI aynı
API'nin düz hâlidir. Aşağıdaki `erk.h` elle yazılmış bir taslaktır; M3'te
cbindgen ile üretilir ve CI üretilenin depodakiyle aynı olduğunu denetler.

---

## 1. Kararlar

### 1.1 Belge UI iş parçacığında, raster ayrı iş parçacığında

M0'da renderer iş parçacığı her şeyi yapıyor: ayrıştırma, stil, layout,
boyama. Gömme API'si bunu değiştirir. `erk_node_create` bir `NodeId`'yi hemen
döndürmeli, `erk_node_text` gibi sorgular hemen yanıt vermeli. Belge başka bir
iş parçacığındaysa her çağrı bir gidiş-dönüş olur ya da id'ler iki tarafta
ayrı ayrı üretilmek zorunda kalır.

Karar: **DOM, stil ve layout, `ErkApp`'le birlikte UI iş parçacığında durur.**
Değişiklikler anında uygulanır, sorgular anında yanıt verir. Kare başına bir
kez, bekleyen değişikliklerden sonra stil ve layout çalışır ve bir display
list üretilir. **Raster (vello) ayrı iş parçacığındadır** ve yalnızca display
list alır, kare döndürür. Tarayıcıların ana iş parçacığı ile raster/kompozitör
ayrımı da budur.

Sonuçları:

- M0'daki "kabuk ile renderer yalnızca düz veri mesajla konuşur" kuralı, UI
  iş parçacığı ile raster iş parçacığı arasındaki sınıra taşınır. Display list
  düz veri olmalı. M3.0'dan beri öyle: glyph run'lar yüzü `FontId`, görüntü
  öğeleri pikselleri `ImageId` ile anar; baytlar raster tarafındaki font ve
  görüntü tablolarına bir kez, ilk kullanan listeden önce gider
  (`erk-renderer/src/list.rs`).
- Layout'un maliyeti UI iş parçacığındadır; host'un olay işleyicileriyle aynı
  iş parçacığı. Artımlı stil ve layout (M5) bu yüzden önemli; M2'ye kadar
  tam yeniden hesaplama bilerek kabul edilir.
- M0'ın `spawn()`/`ToRenderer::Load` yolu M3'te kalktı: belge, stil ve
  layout `erk-renderer`'ın motorunda (`Engine`) çağıranın iş parçacığında,
  iş parçacığı yalnızca raster'ın (`RasterThread`); `check-renderer-surface.sh`
  bu sınırı denetliyor (M3.1, M3.3).

### 1.2 Süreç içi, uygulama başına bir belge ve bir pencere

Bir `ErkApp` bir pencere ve bir belge demektir. Süreçte tek olay döngüsü
vardır: winit ikincisini reddeder, ilki kapansa bile. Bu yüzden iki
uygulamayı ayrı ayrı çalıştırmak iki pencere vermez; ilk yazımdaki "birden
fazla pencere birden fazla `ErkApp` ile" cümlesi bu yüzden hiç tutmadı.

**İkinci pencere** (M7.0) ikinci bir uygulamadır ve birinciye bağlanır
(Rust'ta `App::attach`):

- **Sürüş:** sahibin döngüsü (`run` ya da `pump`) bağlı pencereleri de
  sürer. Her pencerenin olayları kendi belgesine gider, pencere kimliğiyle.
  Sahibin `tick`'i bağlı uygulamalara da tur verir, `next_tick` en
  erkenini söyler. Bağlı uygulamanın kendi `run`'ı ve `pump`'ı döngü
  kurulmadan reddedilir.
- **Callback'ler:** bağlı uygulamanın `on_with_owner` abonelikleri kendi
  bağlamını ve sahibinin bağlamını birlikte alır; bir aracın penceresi
  incelediği sayfaya böyle dokunur. Sahibin üzerinden gelmeyen girdide
  (bağlı uygulamaya doğrudan verilen) sahip yoktur, bu abonelikler
  çağrılmaz. Döngü iki bağlama ayrı ayrı `&mut` verir: paylaşılan durum ve
  `unsafe` yok.
- **Ömür:** bağlı pencere kapanınca (kullanıcı ya da `close`) bağlama
  biter, uygulama bırakılır, sahibi sürer. Sahibinin penceresi kapanınca
  hepsi kapanır ve bırakılır. `detach` bağlı uygulamayı host'a geri verir.
- **Sınırlar:** bağlama tek düzeydir (bağlı uygulamanın bağlıları olmaz,
  bağlıları olan uygulama bağlanmaz). İki pencereli ya da iki ekransız
  uygulama bağlanır, karışık olmaz; ekransızda sahibin `tick`'i ikisini de
  boyar. Penceresi açılmış bir uygulama bağlanmaz.
- **C-ABI:** genel çoklu pencere bu taşta yok (M7 planı, açık soru 2).
- **Turda açılış** (M7.2): bir turun içinde bağlanan uygulamanın penceresi
  (bir callback'ten ya da bir kancadan, §7) o turun sonunda, uygulamalar
  boyanmadan önce açılır; bir sonraki girdiyi beklemez. F12'ye basınca
  DevTools'un penceresi böyle açılır.

Hepsi aynı (UI) iş parçacığındadır. Ayrı süreç modu planlanmıyor.

### 1.3 Çekirdek saftır

Çekirdek (`erk-dom`, `erk-style`, `erk-renderer`) dosya, ağ, süreç, ortam
değişkeni ve saat kullanmaz (CI: `check-core-io.sh`). Kaynaklar §6'daki
callback'ten, zaman §7'deki `now_ns`'ten, yapılandırma `ErkConfig`'ten gelir.
Saati okuyan tek yer Erk'in kendi olay döngüsüdür (`erk` crate'i, çekirdeğin
dışında) ve onu da `now_ns` olarak verir.

---

## 2. Tipler

- **İç temsil değişmez:** `erk-dom`'daki `NodeId`, 32 bit indeks ve 32 bit
  nesil (`NonZeroU32`). Nesil her slot yeniden kullanımında artar; tükenen
  slot emekliye ayrılır, bugünkü gibi.
- **Dış temsil (`ErkNodeId`):** opak `uint64_t`. Uygulamaya özel bir anahtarla
  karıştırılır. Amacı **ad alanı ayrımı ve eski id yalıtımıdır**: bir
  uygulamanın id'si başka bir uygulamada ya da yok edilmiş bir uygulamada
  kullanılırsa sessizce başka bir düğüme denk gelmesin, hata koduna düşsün.
  Bir güvenlik önlemi **değildir** (aşağıda):

  ```text
  iç          = index | (generation << 32)
  dış         = iç ^ app_key            (host'a giden)
  iç          = dış ^ app_key           (host'tan gelen)
  app_key     = splitmix64(uygulama_sıra_no) & 0xFFFF_FFFF
  ```

  `uygulama_sıra_no` süreç içinde her `erk_app_create`'te bir artan, hiç
  tekrar etmeyen 64 bitlik bir sayaçtır; anahtar rastgele değil, bu yüzden
  testler belirleyicidir. Anahtar yalnızca indeks yarısını karıştırır: dış
  id'nin üst yarısı nesildir ve nesil hiçbir zaman 0 olmadığı için dış id de
  hiçbir zaman 0 olmaz; 0 her zaman "düğüm yok"tur (`ERK_NODE_NONE`), bir
  düğümün yerine verilirse `ERK_ERR_INVALID_ARGUMENT`.
- **Geçerlilik her zaman arenadan gelir:** çözülen indeks var mı, o slotun
  nesli eşleşiyor mu. Başka bir uygulamanın ya da yok edilmiş bir
  uygulamanın id'si çözülünce neredeyse her zaman var olmayan ya da nesli
  tutmayan bir slota düşer ve `ERK_ERR_STALE_NODE` döner. Yakalama **olasılıksaldır**: yanlış bir id'nin
  geçerli bir çifte denk gelme olasılığı canlı düğüm sayısına ve nesillerin
  dağılımına bağlıdır, sabit bir oran olarak verilmez.
- **Karıştırma ne değildir.** Bir güvenlik sınırı, kimlik doğrulama,
  yetkilendirme ya da sahteciliğe karşı koruma (anti-forgery) **değildir**.
  Anahtar gizli değildir, uygulama sıra numarasından belirleyici olarak
  türetilir; bir id'yi bilen herkes onu kullanabilir. Host ile Erk aynı
  süreçte, aynı güven alanında çalışır: aralarında korunacak bir sınır
  yoktur. Gizli ya da tahmin edilemez bir tutamak gereken bir host (örneğin
  id'leri güvenilmeyen bir tarafa veren) bunu kendi katmanında yapar. Bir
  id'yi "imzalı" ya da "doğrulanmış" sayan her belge ve API yanlıştır.
- Host bu sayıyı yorumlamaz, yalnızca saklar ve geri verir. DevTools id'yi
  anahtarla çözüp indeks ve nesil olarak gösterebilir; bu bir hata ayıklama
  kolaylığıdır, ABI'nin parçası değil.

  **Reddedilen düzen:** `uygulama 8 bit | nesil 24 bit | indeks 32 bit`.
  Nesil 24 bite inince, saniyede 60 kez yeniden çizilen bir listenin
  slotları yaklaşık 78 saatte tükenir ve arena emekliye ayrılan slotlarla
  büyür; uzun süre açık kalan bir masaüstü uygulamasında bu bir sızıntıdır.
  8 bit yalnızca 256 etiket verir; bir pencere gün içinde yüzlerce kez
  açılıp kapanınca etiket yeniden kullanılır ve yok edilmiş bir uygulamanın
  id'leri geri döner (yeni arenada nesiller yine 1'den başlar). Yayımlanmış
  bir bit düzeni de host'u bitleri okumaya davet eder ve opaklığı bozar.
- **Eski id:** silinmiş bir düğümün id'si hiçbir zaman başka bir düğümü
  göstermez; her çağrı `ERK_ERR_STALE_NODE` döner, çökmez. `erk_load_html`
  yeni bir arena kurmaz: eski düğümleri siler (nesilleri artar), böylece
  önceki belgenin id'leri de eskir.
- **Tutamaklar:** `ErkApp*` opaktır; `erk_app_create` ile alınır,
  `erk_app_destroy` ile bırakılır.
- **Sayılar:** durum kodları ve sabitler `int32_t`/`uint32_t`'dir, C `enum`'u
  değil; `enum`'un boyutu derleyiciye bağlıdır.
- **Genişletilebilir yapılar:** host'un doldurduğu ya da Erk'in verdiği her
  yapının ilk alanı `uint32_t struct_size`'dır. Sonraki sürümler sona alan
  ekler; kısa bir yapı eksik alanların varsayılan değeri demektir.

## 3. Dizeler ve bellek

- **Giriş:** `ErkStr { const char *ptr; size_t len; }`, UTF-8, NUL ile
  bitmesi gerekmez. Erk çağrı dönmeden kopyalar; host belleği hemen geri
  alabilir. Geçersiz UTF-8 → `ERK_ERR_INVALID_ARGUMENT`.
- **Çıkış, küçük değerler:** çağıranın tamponu:
  `erk_node_text(app, node, char *buf, size_t cap, size_t *len)`. `*len`
  her zaman gereken uzunluğu verir; tampon küçükse `ERK_ERR_BUFFER_TOO_SMALL`
  döner ve hiçbir şey yarım yazılmaz.
- **Çıkış, büyük değerler** (inspector dökümleri): `ErkString`, Erk'in
  belleği, `erk_string_free` ile serbest bırakılır. İki allocator hiçbir
  zaman karışmaz: Erk'in verdiği bellek yalnızca Erk'e geri verilir.
- **Olay verisi:** `ErkEvent` ve içindeki dizeler yalnızca callback
  süresince geçerlidir.

## 4. İş parçacığı modeli

- `ErkApp`'i oluşturan iş parçacığı **UI iş parçacığıdır**. API'nin tamamı
  yalnızca oradan çağrılır. Başka bir iş parçacığından gelen çağrı hiçbir şey
  yapmadan `ERK_ERR_WRONG_THREAD` döner.
- İki istisna, her iş parçacığından çağrılabilir:
  - `erk_app_post(app, fn, user_data)`: `fn` bir sonraki kareden önce UI iş
    parçacığında çalışır. Arka plan işinden UI'a dönmenin tek yolu.
  - `erk_resource_complete(...)` (§6).
- macOS'ta pencere ana iş parçacığı ister; orada UI iş parçacığı ana iş
  parçacığı olmalıdır.
- **UI iş parçacığının yığını (karar, M3.1).** Layout her iç içelik
  düzeyinde bir kez özyinelenir (bir kısmı Taffy'nin içinde); ayrıştırıcı
  derinliği Chrome gibi 512'de keser. O belge release'de 2–4 MiB, debug'da
  4–8 MiB yığın istiyor; Windows'ta ana iş parçacığının yığını 1 MB. Bu
  yüzden bir karenin stili, layout'u ve display list'i 16 MiB yığınlı
  kare iş parçacığında, UI iş parçacığı beklerken çalışır; belge ve
  kaynakları kare için oraya taşınıp geri gelir. Kare iş parçacığı süreçte
  tektir ve hiç durmaz: Stylo iş parçacığına özel önbelleklerini bilerek
  sızdırıyor, kare başına açılan iş parçacığı her karede ~13 KB bırakırdı
  (M3.5). Belge yine UI iş parçacığının: değişiklikler ve sorgular orada,
  anında. Host'tan büyük bir yığın beklenmez: motorun her işlemi en
  derin belgede 1 MiB yığınla çalışır (test).

## 5. Callback'ler

- **Ne zaman:** her callback UI iş parçacığında, kareler arasında çalışır;
  stil, layout ya da boyama sırasında **asla**.
- **İçinde ne yapılabilir:** değişiklik ve sorgu çağrıları serbesttir.
  Değişiklikler bir sonraki kareden önce uygulanır. `erk_app_run` ve
  `erk_app_destroy` callback içinden çağrılamaz (`ERK_ERR_REENTRANT`).
- **Ömür:** abonelik `user_data` ve isteğe bağlı bir `destroy` alır.
  `destroy` tam bir kez çalışır: `erk_off` çağrılınca, düğüm silinince ya da
  `erk_app_destroy`'da, hangisi önce olursa. Bir callback kendi aboneliğini
  kaldırırsa `destroy` callback döndükten sonra çalışır.
- **Olaylar:** host belirli düğümlere belirli olay türleri için abone olur.
  Dağıtım DOM'un capture, target ve bubble alt kümesidir. Host tanımadığı olay
  türlerini yok saymalıdır; yeni türler eklenebilir.
- **Capture aboneliği (M3.2):** DOM'daki gibi bir abonelik ya capture ya
  bubble aşamasınındır; ikisi de hedefte çağrılır, önce capture olanlar.
  Rust'ta `on` ve `on_capture`; C-ABI'de `erk_on`'un yanına `erk_on_capture`
  eklenir (M3.5, ekleme olduğu için kırıcı değil). Odak ve odak kaybı
  kabarmaz (UI Events), tıklama kabarır. `stop_propagation` olayı bulunduğu
  düğümde bitirir; o düğümdeki öteki abonelikler yine çalışır. Bir
  callback'in kaldırdığı, henüz çağrılmamış abonelik çağrılmaz.
- **Varsayılan eylem (M5.7):** bir olayın varsayılan işi, olay bütün
  aboneliklerden geçtikten sonra yapılır; bir callback `prevent_default`
  (C-ABI'de `erk_event_prevent_default`, ABI 8) çağırırsa yapılmaz. Bir
  tuşun varsayılanı: Tab odağı taşır, Enter ve Space odaklı düğmeye ya da
  bağlantıya tıklar; doğurduğu odak ve tıklama olayları kendi
  dağıtımlarından geçer. `prevent_default` yayılmayı durdurmaz; callback
  dışından çağrı `ERK_ERR_INVALID_ARGUMENT`.

## 6. Kaynaklar

Erk hiçbir dosyayı kendisi okumaz. İçerik bir kaynak istediğinde (CSS `url()`,
`<img src>`, `<link rel=stylesheet>`, ileride `@font-face`), UI iş
parçacığında host'un `ErkResourceFn`'i çağrılır. İstek ve yanıt yapılandırılmıştır:

- **İstek:** bir id, URL ve kaynağın türü (`ERK_RESOURCE_IMAGE`,
  `ERK_RESOURCE_STYLESHEET`, `ERK_RESOURCE_FONT`). Tür, host'un aynı URL'yi
  farklı biçimlerde sunabilmesi ve yanlış türde veriyi baştan reddedebilmesi
  içindir. Rust API'sinde `ResourceRequest { id, url, kind }`.
- **Yanıt:** `erk_resource_complete(app, id, status, mime, data, len)`; Rust
  API'sinde `ResourceResponse { mime, data }`. MIME boş bırakılırsa Erk türü
  içerikten ve istek türünden çıkarır. Bu çağrı callback'in içinden
  (eşzamanlı) ya da sonra başka bir iş parçacığından olabilir. Erk veriyi
  kopyalar.
- Durum `ErkStatus`'tur, HTTP kodu değil: ağ yok, 404 ile 500 arasındaki
  fark host'undur ve Erk için hepsi "kaynak yok" demektir.
- `ERK_ERR_NOT_FOUND` ya da hiç yanıt vermemek kaynağı yok sayar; sayfa onsuz
  çizilir. Rust API'sinde yanıt bir `Responder`'dır: yanıtlanmadan bırakılan
  `Responder` kaynağı yok sayar (M3.2), böylece kare "kaynak bekleniyor"
  durumunda kalmaz.
- Host sağlayıcı yoksa hiçbir kaynak yüklenmez.
- Demo kabuğun sağlayıcısı yalnızca açılan dosyanın dizinini ve `memory://`
  şemasını kabul eder; `file:///etc/passwd` ve kök dışına çıkan yollar
  reddedilir.
- **Bağlı stil sayfaları** (M7.5 öncesi): `rel`'i `stylesheet` sözcüğünü
  taşıyan (ASCII büyük-küçük harf farksız) ama `alternate`'i taşımayan,
  `href`'i boş olmayan her `<link>` elemanının sayfası
  `ERK_RESOURCE_STYLESHEET` ile, URL yazıldığı gibi (baştaki ve sondaki
  boşluk atılarak) istenir. Elemanın yeri fark etmez: `<head>`'de,
  `<body>`'de ya da gösterilmeyen bir elemanın içinde de istenir (Chrome
  gibi).
  - **Sıra:** sayfalar `<style>` elemanlarıyla birlikte elemanlarının
    belge sırasıyla kaskada girer; özgüllüğü eşit iki kuraldan sonraki
    sayfanınki kazanır.
  - **Gelene kadar** sayfa boştur. Cevap callback'in içinden gelirse
    kare sayfasız boyanmaz: Erk'in turu cevaplanan istekler için kareyi
    yeniden hazırlar (§7), sayfa ilk boyanan karede vardır. Sonra gelen
    cevap, bir `<style>`'ın metni değişmiş gibi artımlı yeniden
    stillenir.
  - **Yanıt:** MIME `text/css` ya da boş olmalı; başka bir tür reddedilir
    (Chrome da standart kipte reddeder). Metin UTF-8 okunur: baştaki BOM
    atılır, geçersiz baytlar U+FFFD olur.
  - **Yüklenemeyen sayfa** (yanıt yok, `ERK_ERR_NOT_FOUND` ya da
    reddedilen yanıt) boş kalır ve log'a bir uyarı gider (`ErkLogFn`,
    `ERK_LOG_WARN`); sayfanın geri kalanı çizilir.
  - **Bugün yok:** sayfanın içindeki `@import` (yok sayılır), `<link>`'in
    `media` ve `disabled` öznitelikleri (`<style>`'ın `media`'sı da bugün
    okunmuyor). Bağlı sayfadaki göreli bir `url()` host'tan yazıldığı gibi
    istenir, sayfanın URL'sine göre çözülmez: Erk hiçbir URL'yi çözmez,
    host göreli URL'yi belgeye göre çözer. Chrome sayfaya göre çözer; fark
    M7 planının yürütme notlarında açık soru.
- **Değişen kaynak** (M7.5, hot reload): host bir kaynağın içeriğinin
  değiştiğini `Context::resource_changed(url)` ile söyler. Dosyayı
  izleyen host'tur (M7 planı, karar 5): çekirdek G/Ç yapmaz ve kaynağın
  nereden geldiğini yalnızca host bilir.
  - **C-ABI** (M7.6, ABI 22): `erk_resource_changed(app, url, &asked)`;
    `*asked` belge URL'yi istemişse 1, değilse 0 (Rust'taki `bool`).
    İstenmemiş URL bir hata değildir: izleyici belgenin istemediği
    dosyaları da görür. UI iş parçacığından, callback içinden de;
    başka bir iş parçacığındaki izleyici `erk_app_post` ile gelir.
  - Erk URL'yi host'tan yeniden ister: yeni bir istek kimliği, aynı URL ve
    tür, sağlayıcının sıradan bir isteği. Cevap gelene kadar eski içerik
    durur; kare boş bir sayfa ya da kayıp bir görüntü göstermez. Aynı
    URL'nin cevabı gelmemiş eski isteği unutulur: geç gelen cevabı
    değişiklikten önceki içeriği taşır ve yenisinin üstüne yazmaz.
  - **Stil sayfası:** yeni metin eskisinin yerine geçer ve artımlı
    yeniden stillenir: yalnızca eski ya da yeni kurallarının
    eşleşebileceği elemanlar yeniden stillenir (Stylo'nun sayfa
    geçersizleştirmesi, bir `<style>`'ın metni değişmiş gibi). Belge,
    odak, seçim, alanların değerleri, kaydırma ve sayfanın öteki durumu
    olduğu gibi kalır.
  - **Görüntü:** yeniden çözülür; onu gösteren kutular yeniden yerleşir
    (boyutu değişmiş olabilir).
  - Yeni cevap gelmezse ya da reddedilirse kaynak ilk yüklemedeki gibi
    yok sayılır: sayfa boş kalır ve log'a uyarı gider, görüntü kayıp
    çizilir.
  - Belgenin istemediği bir URL (hiç adlandırılmamış ya da yeni bir
    belgeyle unutulmuş) yok sayılır; çağrı `false` döner. Font yüzleri
    yenilenmez: belgeler arasında saklanırlar (§6.2).
  - Belgenin kendisi değişince host `load_html` ile belgeyi yeniden
    yükler ve düğümlerini yeniden bulur; Erk'e yeni bir şey girmez.

### 6.1 Erişilebilirlik bilgisi

Erişilebilirlik bilgisi (rol, etiket, durum) DOM'daki elemanın anlamından ve
özniteliklerinden (`role`, `aria-label`, `aria-*`) okunur; host bunları
sıradan öznitelikler olarak yazar. `erk-dom`'un düğüm yapısına şimdiden
`aria_role` ya da `aria_label` alanı eklenmez: öznitelikler zaten saklanıyor ve
boş alanlar M5'e kadar ölü kod olurdu. AccessKit ağacı M5'te bu özniteliklerden
kurulur.

M5.11'de çekirdek bu ağacı Erk'in kendi düz verisiyle verir
(`Engine::access_tree`: rol, ad, değer, durumlar, kutu, çocuklar). Pencere
kipinde `erk` onu AccessKit'le platforma verir (`accesskit_winit`): ekran
okuyucu isteyene kadar ağaç kurulmaz, sonra her turda yalnızca değişen
düğümler gider. Ekran okuyucunun tıklaması düğümün kutusunun ortasına bir
basış olarak gelir; host'un abonelikleri onu sıradan bir tıklama olarak
görür. Odak alabilen düğüm bunu ağaçta söyler, ve ekran okuyucunun odak
isteği (imlecinin taşınması, Narrator'ın varsayılanı) odağı oraya
taşır: klavyenin taşıdığı gibi görünür (`:focus-visible`), blur ve
focus olayları aboneliklere gider. Odak alamayan bir düğüm odağı yerinde
bırakır. Ağaç yalnızca bir kare hazırlanınca ya da ölçek değişince
yeniden çıkarılır: hiçbir şeyin değişmediği bir tur ekran okuyucuya bir
şey söylemez.

Kendi penceresini süren host ağacı `erk`'in kimlikleriyle alır
(`Context::access_tree`; C-ABI'de `erk_access_tree`, `erk_access_node`,
`erk_access_child`) ve platforma kendisi verir; ekran okuyucunun odak
isteğini `App::focus` (C-ABI'de `erk_node_focus`) ile karşılar. C-ABI ağacın bir
anlık görüntüsünü uygulamada tutar: düğümler konumlarıyla okunur (belge
0'da), adlar ve değerler ödünç verilir ve bir sonraki `erk_access_tree`'ye
ya da uygulamanın sonuna kadar geçerlidir (`ErkFrame`'in pikselleri
gibi). Neyin değiştiğini host karşılaştırır: Erk'in penceresi de öyle
yapıyor.

### 6.2 Fontlar (M1.7)

**Karar: sistem fontlarını host tarar, çekirdek yalnızca bir katalog ve
istediği fontların baytlarını alır.** Font dosyası okumak, işletim sisteminin
font listesini sorgulamak ve kullanıcının fontconfig ayarını okumak G/Ç'dir;
çekirdek bunların hiçbirini yapmaz (§6, check-core-io).

- **Tarama host'ta:** demo kabuk (M3'te `erk`) fontique'in sistem
  taramasıyla platformun kendi kaynağını kullanır: Windows'ta DirectWrite,
  Linux'ta fontconfig (çalışma anında `dlopen` ile; bağlama zamanında C
  bağımlılığı yok, kütüphane yoksa yalnızca gömülü font kalır), macOS'te
  CoreText. Chrome da yedek fontu bu kaynaklardan seçiyor.
- **Katalog veri olarak gelir** (`ToRenderer::Fonts(FontCatalog)`, M3'te
  `ErkConfig`'te ya da ayrı bir çağrıda): ailelerin adları (font
  dosyalarının verdiği adlar), generic ailelerin eşlemesi (`sans-serif`,
  `serif`, `monospace`, `cursive`, `fantasy`, `system-ui`, `emoji`) ve yazı
  sistemine (ISO 15924, isteğe bağlı dil) göre yedek aile listeleri.
  **Yüzler katalogda yok:** bir ailenin yüzlerini listelemek dosyalarını
  açmak demek; Windows'ta 200 ailenin 399 yüzü 1,3 s sürdü, katalog 12 ms.
- **Baytlar kaynak API'siyle gelir:** çekirdek belgenin kullandığı her yüzü
  `ResourceKind::Font` ile `font:<aile>?weight=<n>&style=<normal|italic>`
  olarak ister (ailede `%`, `?`, `&`, `#` yüzde kodlu); host o ailenin bu
  ağırlık ve stile en yakın yüzünü seçer ve dosyasını verir. MIME
  `font/ttf`, `font/otf`, `font/collection` ya da boş olmalı; font olmayan
  baytları fontique kaydetmez, metin yedek fontla çizilir. Gelen fontlar
  belge değişse de saklanır; bir yüz ikinci kez istenmez.
- **Gömülü Noto Sans her zaman son yedektir.** Katalog yoksa (testler,
  `render_html`) her aile ona çözülür; bu yüzden altın görüntüler ve Chrome
  referans testleri makineden bağımsız kalır.
- **Erk makinenin dilini okumaz:** yedek seçimi metnin `lang`'ından gelir
  (Japonca ve Çince Han karakterleri farklı fontlarla çizilir); dili
  olmayan metin için host'un kataloğundaki dilsiz liste kullanılır.

Reddedilen yol: fontique'in sistem taramasını çekirdekte açmak. Çekirdek
dosya okur hâle gelirdi ve aynı sayfa her makinede başka ölçülürdü; testler
deterministik kalmazdı. Reddedilen ikinci yol: font dizinlerini saf Rust ile
taramak. Yeni bağımlılık getirmezdi, ama yedek listeleri bizim tablolarımız
olurdu ve fontconfig ayarları ile platformun yedek kuralları yok sayılırdı.

## 7. Zaman ve olay döngüsü

- **Erk'in döngüsü** (M3): `erk_app_run(app)` pencereyi açar ve pencere
  kapanana kadar döner. Döngü monoton saati okur ve her kareye `now_ns`
  olarak verir.
- **Erk'in penceresi, host'un döngüsünden** (M6.0, ABI 21):
  - **Ne yapar:** `erk_app_pump(app, timeout_ns, &running)`,
    `erk_app_run`'ın bir turudur. İlk çağrı pencereyi açar. Her çağrı
    gelenleri (girdi, başka iş parçacıklarından gönderilenler, raster'ın
    kareleri) işler, gerekirse bir kare hazırlar ve döner. Hiçbir şey
    gelmediyse en çok `timeout_ns` kadar bekler: 0 hiç beklemez,
    `UINT64_MAX` bir şey gelene kadar bekler. Sayfanın bir sonraki turu
    (imlecin yanıp sönmesi) daha erkense o zaman döner. `running` pencere
    açıksa 1. Pencere kapandıktan sonraki her çağrı beklemeden 0 verir.
  - **Kimin için:** kendi olay döngüsünü bırakamayan host'lar. Node.js ve
    Bun'ın zamanlayıcıları ve G/Ç'si, Python'un sinyalleri `erk_app_run`
    dönene kadar durur.
  - **Kısıtlar:**
    - Pompalanan pencere `erk_app_run`'la sürülemez, `erk_app_run`'ın
      penceresi de pompalanamaz: süreçte tek olay döngüsü var.
    - Ekransız bir uygulama pompalanamaz: `erk_app_run` gibi
      `ERK_ERR_PLATFORM`.
    - Callback içinden çağrılamaz (`ERK_ERR_REENTRANT`).
    - Windows'ta pencere fareyle boyutlanırken platformun kendi döngüsü
      çalışır ve çağrı bırakılana kadar dönmez.
  - **Kapatmak:** `erk_app_close(app)` pencereyi o turun sonunda kapatır.
    `erk_app_run` döner; pompa `running` 0 verir. Callback içinden de
    çağrılabilir (bir "Çık" düğmesi, Python'da Ctrl+C). Ekransız
    uygulamada hiçbir şey yapmaz.
- **Bağlı pencereler** (M7.0, §1.2): `run` ve `pump` sahibin penceresiyle
  birlikte ona bağlı uygulamaların pencerelerini de sürer. Pompalanan bir
  pencereye turlar arasında bağlanan uygulamanın penceresi bir sonraki
  turda açılır. `close` bağlı bir uygulamada yalnızca onun penceresini
  kapatır; `run` ve `pump` sahibin penceresi kapanınca döner ya da 0
  verir.
- **Döngü kancaları** (M7.2, yalnızca Rust API'si): host döngünün iki
  yerine kendi kodunu koyar. İkisi de bütün uygulamayı (`&mut App`) alır,
  callback'lerin `Context`'ini değil: bir uygulama bağlamak ya da bırakmak
  ancak orada olur.
  - **Girdiden önce** (`App::intercept_input`): uygulamanın aldığı her
    girdi (penceresinden, `input`'tan ya da sahibinin `input_attached`'ından)
    sayfadan ve seçme kipinden (§8.1) önce kancalardan geçer, eklendikleri
    sırayla. `true` dönen kanca girdiyi alır: girdi sayfaya da sonraki
    kancalara da gitmez. Uygulama çapında bir kısayol (DevTools'un F12'si)
    ve kendi kaydırmasını yapan sanal bir liste (DevTools'un ağacı: Erk'te
    kaydırma konumunu okuyan ya da yazan bir çağrı henüz yok) bunu ister.
    Bağlı bir pencerenin girdisi yalnızca bağlı uygulamanın kancalarından
    geçer, sahibininkinden değil.
  - **Turdan sonra** (`App::on_turn`): uygulamanın her turunda, kendi
    karesi hazırlandıktan sonra ve bağlı uygulamalarının turlarından önce;
    ekransızda `tick`, pencerede döngünün her turu. Bir aracın penceresi
    sayfanın o turdaki değişikliğini aynı turda gösterir (DevTools ağacı
    kirlenme nedenlerinden, §8.1, günceller). Kancanın uygulamada
    değiştirdiği (bir vurguyu kaldırmak) aynı turda gösterilir: kanca
    çalıştıysa uygulama turunu bir kez daha yapar, değişen bir şey yoksa
    bu ikinci geçiş kare hazırlamaz.
  - Kancalar eklenir, kaldırılmaz; uygulamayla giderler. Kancanın içindeki
    panik callback'inki gibi çağırana (`tick`, `input`, `run`) taşınır.
  - **C-ABI:** kancalar bu taşta C-ABI'ye açılmaz. Bağlamalar DevTools'u
    `erk_devtools_enable` ile alır (M7 planı, karar 7; M7.6, §8.1): kancaları
    kütüphanenin içindeki DevTools koyar.
- **İşlev tuşları** (M7.2): F1–F24, `Key::Function(n)`. C-ABI'de ABI
  22'den beri (M7.6) kendi değerleriyle: `ERK_KEY_F1`–`ERK_KEY_F24`
  (14–37, ardışık: Fn `ERK_KEY_F1 + n - 1`), olaylarda da `erk_app_input`'ta
  da. ABI 21'e kadar olaylarda `ERK_KEY_OTHER` geliyordu ve
  `erk_app_input` onları almıyordu.
- **Host'un döngüsü** (M3 sonrası, burada tanımlanır): host kendi döngüsünü
  çalıştırır. Kendi penceresini raw-window-handle ile verir, girdiyi
  `erk_app_input` ile iletir ve her turda `erk_app_tick(app, now_ns)` çağırır.
- Çekirdek saati hiç okumaz. İmleç yanıp sönmesi ve geçişler (M5),
  `@keyframes` animasyonları (M9) yalnızca `now_ns`'e bağlıdır; testler
  zamanı kendileri sürer. Bir stil değişikliğinin başlattığı geçiş, onu
  gösteren karenin hazırlandığı turun saatinde başlar.
- **Bir sonraki tur** (M5.8): sayfa kendiliğinden değişecekse (imlecin
  yanıp sönmesi) motor bunun zamanını aynı saatte söyler: Rust'ta
  `App::next_tick`, C-ABI'de `erk_app_next_tick`. Erk'in döngüsü o zamana
  kadar bekler (`WaitUntil`); kendi döngüsünü süren host o zaman ya da bir
  sonraki girdide `erk_app_tick` çağırır. Kendiliğinden değişen bir şey
  yoksa zaman yoktur, döngü yalnızca girdiyi bekler. Bir geçiş sürerken
  (M5.12) bir sonraki tur son turdan 16,67 ms sonradır (saniyede 60 kare);
  host kendi ekranının hızında daha sık ya da seyrek çağırabilir: değer
  saatten hesaplanır, kare kaçsa da kaymaz. Sözleşmenin sürümü değişmez:
  yeni bir çağrı yok, `erk_app_next_tick` aynı anlamda daha sık bir zaman
  verir.

## 8. Hata modeli

- Her fonksiyon (`void` dönenler hariç) bir `ErkStatus` döner; değerler
  çıkış parametreleriyle gelir.
- **Panik sınırı geçmez.** Her `extern "C"` fonksiyonun gövdesi
  `catch_unwind` içindedir. Bir panik `ERK_ERR_PANIC` döner ve uygulamayı
  **zehirler**: sonraki her çağrı `ERK_ERR_POISONED` döner, yalnızca
  `erk_app_destroy` çalışır. Zehirli bir belge üzerinde devam etmek,
  tutarsız bir ağacı çizmek demektir.
- Rust API'sinde host'un kendi closure'undan çıkan panik, temizlikten sonra
  `run`'ı çağırana taşınır (`resume_unwind`).

## 8.1 Denetim (geliştirici araçları)

Geliştirici araçları (M7) motora ayrı bir kapıdan değil, bu sözleşmenin salt
okunur sorgularıyla bakar; aynı API'yi host da kullanabilir.

- **Sorgular** (M3): düğüm ağacı (`erk_node_parent`, çocuklar), etiket ve
  öznitelikler, hesaplanmış stil (özellik adı ve değeri, metin olarak),
  kutu modeli (konum, boyut, margin, border, padding; CSS pikseli). Hepsi
  UI iş parçacığından, eski id'de `ERK_ERR_STALE_NODE`.
  **M3.4'te koda inen biçim:** ağaç için taslaktaki `parent` ve
  `child_at`'e ek olarak çocuk sayısı ve düğümün türü (belge, eleman,
  metin, yorum, diğer); etiket ve öznitelikler ayrı sorgular. Kutu ve
  hesaplanmış stil son karenindir: ilk kareden önce, kutusuz düğümde
  (metin, satır içi eleman, gösterilmeyen) `ERK_ERR_NOT_FOUND`. Hesaplanmış
  stil Erk'in kullandığı longhand'lerin ad sırasıyla `ad: değer;`
  satırları; Stylo bütün longhand'leri dolaşmanın yolunu vermiyor ve
  kalanlar Erk'in yok saydığı değerler olurdu. C-ABI'deki karşılıkları
  (`erk_node_child_count`, `erk_node_kind`, `erk_node_tag`,
  `erk_node_attributes`) M3.5'te, taslağa ekleme olarak gelir.
  **M7.2:** Rust'ta `children(node)` bir düğümün bütün çocuklarını tek
  çağrıda, belge sırasıyla verir: `child_at` her çağrıda çocukları baştan
  sayar ve on bin çocuklu bir gövdeyi onunla dolaşmak karesel olur
  (DevTools'un ağacı, B23). C-ABI'ye M7.6'da girmedi: C-ABI'nin
  DevTools'u kütüphanenin içinde Rust API'sini kullanıyor; bir bağlamanın
  aracı ihtiyaç duyunca girer.
  `App::has_window` uygulamanın `App::new` ile mi (pencereli) yoksa
  `App::headless` ile mi yapıldığını söyler: bir araç bağlayacağı
  uygulamayı sahibininkiyle aynı türden kurar (§1.2'nin sınırı).
- **Eşleşen kurallar** (M7.1): bir elemanın son karedeki stilini veren
  kurallar, kaskadın en güçlüsünden en zayıfına: her birinin kaynağı (UA,
  bir `<style>` elemanı, bağlı bir stil sayfası: `<link>` elemanı ve
  `href`'i, `style` özniteliği, sunum ipucu, animasyon), kaynak konumu
  (sayfanın kendi metninde satır 1'den, sütun 1'den UTF-16 birimiyle),
  seçicisi ve
  eşleşen seçicilerinin en yüksek özgüllüğü, bildirimleri (ad, değer,
  `!important`) ve her bildirimin daha güçlü bir bildirimce geçersiz
  kılınıp kılınmadığı. Mantıksal bir özellik eşlendiği fiziksel kenar
  sayılır: sayfanın `margin-top`'u UA'nın `margin-block-start`'ını
  geçersiz kılar. `!important` bildirimler kendi kuralının içinde
  durur, ayrı bir giriş olmaz. Kutu ve hesaplanmış stil gibi son karenindir:
  ilk kareden önce, metinde ve gösterilmeyen elemanda `ERK_ERR_NOT_FOUND`,
  eski id'de `ERK_ERR_STALE_NODE`. Bağlı bir sayfa (§6) yüklenmeden
  önce de boştur, eşleşen kuralı olmaz.
  **M7.3:** `Context::longhands(name)` bir özelliğin Erk'te koyduğu
  longhand'leri verir: kısaltma için longhand'lerini, longhand ve özel
  özellik (`--ad`) için kendisini; takma ad (`word-wrap`) gerçek adıyla.
  Erk'in bilmediği adda `ERK_ERR_INVALID_ARGUMENT`. Belgeye bakmaz; bugün
  yalnızca Rust API'sinde, C-ABI'ye ihtiyaç doğunca girer.
  Gerekçe: eşleşen kuralların bildirimleri kısaltmayı longhand'leri olarak
  verir, bir aracın gösterdiği ise kaynağın yazıldığı hali (`margin: 0`).
  Yazılan bir bildirimin hangi longhand'leri koyduğunu, dolayısıyla
  geçersiz kılınıp kılınmadığını bilmek için kısaltmanın açılımı gerekir;
  bu bilgi Stylo'dadır ve aracın kendi tablosu onunla ayrışırdı.
- **Zorlanmış durumlar** (M7.1): bir elemana `:hover`, `:active`,
  `:focus`, `:focus-within` ya da `:focus-visible` kullanıcı koymuş gibi
  zorlanır ve bırakılır; birden çok eleman ve durum birlikte. Belge
  değişmez; durum, kullanıcınınkiyle aynı artımlı yoldan gider: yalnızca
  seçicileri o durumu soran elemanlar yeniden stillenir. Zorlanmış durum
  elemanında kalır (Chrome'un DevTools'u gibi): zorlanmış `:hover` ataları
  `:hover` yapmaz, zorlanmış `:focus` onlara `:focus-within` vermez.
  Kullanıcının durumuyla toplanır. Eleman olmayan düğümde
  `ERK_ERR_INVALID_ARGUMENT`, eski id'de `ERK_ERR_STALE_NODE`; yeni bir
  belge hiçbir şey zorlanmamış başlar.
- **Seçme ve vurgu** (M2): `erk_inspect_at(app, x, y, &node)` hit-test'in
  sonucunu döndürür; `erk_highlight(app, node)` seçili düğümün kutularını bir
  kaplamayla çizer. Kaplama display list'e eklenir, belgeye değil: DOM'da ve
  hesaplanmış stillerde iz bırakmaz.
  **M7.3:** tek kutulu bir düğümün vurgusu kutu modelinin dört bölgesidir,
  Chrome'un renkleriyle ve birbirine binmeden: kenar boşluğu
  (`rgba(246, 178, 107, .65)`), kenarlık (`rgba(255, 229, 153, .65)`),
  dolgu (`rgba(147, 196, 125, .55)`) ve içerik
  (`rgba(111, 168, 220, .65)`). Satırlara bölünen satır içi bir elemanın
  her parçası içerik rengiyle örtülür (kutu modeli yok). DevTools'un
  Layout paneli aynı renkleri kullanır; kullanıcı sayfadaki bölgeyi
  paneldekiyle eşleyebilsin diye.
  **Seçme kipi** (M7.1): açıkken işaretçi sayfaya gitmez; hareket altındaki
  düğümü vurgular, sayfadan çıkmak vurguyu kaldırır, birincil düğmeyle
  basmak altındaki düğümü seçer. Seçim kipi kapatır (Chrome'un denetleme
  kipi gibi), düğüm vurgulu kalır ve host'un verdiği callback düğümle
  çağrılır. Seçen basış da bırakılışı da sayfaya gitmez; öteki düğmeler bir
  şey yapmaz, klavye ve tekerlek sayfaya gider. Host kipi seçimsiz
  kapatabilir (vurgu kalkar); yeni bir belge kipi kapatır.
- **Aşama süreleri** (M3): kare başına stil, layout, display list ve raster
  süreleri. Çekirdek saat okumadığı için (§1.3) süreleri aşamaları sırayla
  çağıran `erk` crate'i ölçer; çekirdeğe saat girmez.
- **Log** (M3): `ErkLogFn` Erk'in kendi uyarılarını da taşır (engellenen ya
  da yüklenemeyen kaynak); DevTools'un Console paneli bunları ve host'un
  loglarını gösterir.
- **Kayıtlar** (M7.1): DevTools'un panellerinin geri okuduğu sabit boyutlu
  halkalar: boyanan karelerin aşama süreleri (varsayılan 600), log
  (host'un kendi satırları ve Erk'in uyarıları, host'un log düzeyinden
  bağımsız), host'un aboneliklerine giden olaylar (tür, hedef, varsayılanın
  engellenip engellenmediği), kaynak istekleri (URL, tür, durum, boyut,
  istekten cevaba süre) ve kirlenme nedenleri (p2-incremental §3.3:
  değişikliğin kendisi, stili değişen eleman ve layout'u çocuğununki
  yüzünden yeniden yapılan her ata, karede bir kez). Halka dolunca en
  eskisi düşer ve düşenler sayılır. Yalnızca biri gözlemlerken tutulur;
  gözlemci yokken hiçbir şey kaydedilmez ve kayıt için hiçbir şey
  ayrılmaz. Kaydın saati `erk`'in; çekirdeğe saat girmez.
  **M7.4:** DevTools'un panelleri kayıtları zamana ve kareye bağlar; ikisi
  de host'un saatinden ve `erk`'in sayacından gelir, çekirdek yine saat
  okumaz:
  - Olayın kaydı onu işleyen turun saatini taşır (`time_ns`, host'un
    `tick`'e verdiği `now_ns`). İki tur arasında gelen girdinin olayı bir
    sonraki turundur: o turun karesi onun sonucunu gösterir, ve Erk'in
    penceresinde girdi gelir gelmez tur döner. Tura kadar saat yoktur
    (`None`). Reddedilen: son turun saati; boşta bekleyen bir pencerede
    saniyelerce eski olurdu.
  - Karenin aşama süreleri hazırlandığı turun saatini taşır (`time_ns`):
    Performance'ın zaman çizelgesi.
  - Kirlenme nedeni onu gösteren karenin numarasını taşır (`frame`):
    Performance bir karenin nedenlerini ("düğüm 742 neden yeniden
    yerleşti?") oradan süzer. Kare numarası kare raster'a gidince verilir,
    boyanınca değil: pencerede raster bir kareyi boyarken sonraki
    hazırlanabilir. Raster'a gidip boyanmadan yenisiyle değişen karenin
    süresi kaydedilmez, numarası atlanır. Aynı turun ilk geçişlerinde
    hazırlanıp raster'a gitmeyen karelerin nedenleri (§6'nın birlikte
    gelen cevapları) turun gönderdiği kareye yazılır.
  Kayıtlar bu taşta da yalnızca Rust API'sinde; C-ABI'ye açılmaz.
- **Canlı düzenleme** (M5): stil değişikliği sıradan bir değişikliktir
  (`erk_node_set_attr(node, "style", ...)`, tek bir özellik için
  `erk_node_set_style_property` ya da bir `<style>` elemanının metni),
  artımlı yeniden stille görünür: bir kuralın değişmesi yalnızca o stil
  sayfasının kurallarının eşleşebileceği elemanları yeniden stiller (M5.3).
  DevTools'a özel bir yazma yolu yoktur.
  **M7.3:** DevTools'un Styles paneli bir bildirimi kaynağın metninde
  düzenler: `<style>` elemanının metninde ya da `style` özniteliğinde,
  yalnızca değiştirdiği aralığı yazarak; metnin geri kalanı (biçim,
  yorumlar) olduğu gibi kalır. Kapatılan bildirim Chrome'daki gibi bir
  yoruma döner (`/* color: red; */`) ve açılınca eski metnine. Kuralın
  metindeki yerini eşleşen kuralın kaynak konumu verir, bildirimlerin
  aralığını aracın kendi küçük okuyucusu bulur (M7 planı, açık soru 3).
  UA kuralları, sunum ipuçları ve animasyonlar düzenlenmez.
- **DevTools bir host'tur** (M7.2, M7 planı karar 1): `erk-devtools`
  crate'i projeden yalnızca `erk`'e bağımlıdır (CI) ve yalnızca bu
  bölümdeki herkese açık yüzeyi kullanır. `enable(&mut app, Options)` tuşu
  (varsayılan F12) girdiden önceki kancaya, aracı turdan sonraki kancaya
  bağlar (§7). Tuş aracı açar ve kapatır; açıkken de sayfaya gitmez. Araç
  bağlı bir uygulamadır (§1.2): sahibi pencereliyse penceresi, ekransızsa
  ekransız. Açıkken sayfayı gözlemler (Kayıtlar; host zaten gözlemliyorsa
  onun halkalarını sıfırlamaz) ve ağacını kirlenme nedenlerinden
  günceller. Kapanınca (tuşla, `toggle` ile ya da kullanıcı penceresini
  kapatınca) sayfada bıraktığını geri alır: vurgu, seçme kipi, kendi
  başlattığı gözlem.
  **C-ABI** (M7.6, ABI 22; M7 planı, karar 7): dağıtılan kütüphane
  DevTools'u her zaman taşır, çalışma zamanında kapalıdır (açık soru 1'in
  cevabı, ölçümü M7 planının yürütme notlarında).
  - `erk_devtools_enable(app, key)` DevTools'u uygulamaya bağlar
    (Rust'taki `enable`). `key` bir `ERK_KEY_*`: açıp kapatan tuş, sayfanın
    penceresinde ve DevTools'unkinde; sayfaya hiçbir yarısı gitmez
    (`ERK_KEY_F12`, Chrome'unki). `ERK_KEY_OTHER` tuşsuzdur: host kendisi
    açar. `ERK_KEY_CHARACTER` (yazılan karakter tuşu yazıyı çalardı) ve
    bilinmeyen değer `ERK_ERR_INVALID_ARGUMENT`. Uygulama başına bir kez:
    kancalar kaldırılamadığı için ikinci çağrı `ERK_ERR_INVALID_ARGUMENT`.
    Callback içinden çağrılamaz (`ERK_ERR_REENTRANT`): uygulamanın döngüsüne
    kanca koyar. Açılana kadar sayfayı ne gözlemler ne değiştirir.
  - DevTools'un uygulaması sayfanınkiyle aynı türdendir: pencereli sayfada
    900×560 bir pencere, başlığı `DevTools — <sayfanın başlığı>`, sayfanın
    çizim yolu (`ERK_APP_CPU`, `ERK_APP_GL`), fontları
    (`ERK_APP_EMBEDDED_FONTS`), ölçeği ve log düzeyiyle; ekransız sayfada
    ekransız. Pencerenin boyutunu ve başlığını seçtiren bir yapı bugün
    yok: `erk-shell`'in DevTools'u da aynı varsayılanları kullanıyor.
  - `erk_devtools_toggle(app)` açıksa kapatır, kapalıysa açar.
    `erk_devtools_enable`'dan önce `ERK_ERR_NOT_FOUND`; açılamayan DevTools
    (penceresi kurulamadı) kurulamamanın durumunu döner. Callback içinden
    de çağrılır (host'un bir "DevTools" düğmesi): orada açıp kapatma o
    turun sonunda yapılır ve çağrı `ERK_OK` döner, açılamazsa log'a bir
    hata gider; aynı turda iki çağrı birbirini götürür. Ekransız bir
    uygulamada `erk_app_input`'un callback'inden gelen çağrı bir sonraki
    `erk_app_tick`'te yapılır.
  - Ekransız DevTools'un karesi ve girdisi C-ABI'de yok (Rust'ta
    `attachment`, `input_attached`): bir bağlamanın testi DevTools'u açıp
    kapatabilir ve tuşunun sayfaya gitmediğini görür; panelleri
    `erk-devtools`'un kendi testleri sınar.
- **Silinen düğüm bir durumdur** (M7.2): bir aracın tuttuğu düğüm
  silinince ya da belge değişince sorgular `ERK_ERR_STALE_NODE` döner; araç
  bunu hata değil durum sayar: seçim boşalır, ağaç bir sonraki karede
  düğümsüz kurulur. Araç bu yüzden hiçbir sorgunun sonucunu `unwrap`
  etmez.
- **Taşıma:** DevTools önce aynı süreçte ikinci bir pencere olarak çalışır.
  Ayrı süreçte bir DevTools ancak host açıkça etkinleştirirse ve yerel bir
  kanal üzerinden bağlanır; motor varsayılan olarak hiçbir portu dinlemez
  (CI: `check-no-listening.sh`, M7.2).

## 8.2 Surface (M10, yalnızca yön)

Host'un belgenin içindeki bir bölgeye kendi GPU çizimini yapması. Bugün
sabitlenen tek kural: **bir pencere yüzeyinin tek çizicisi vardır, Erk.**
Host aynı yüzeye kendi başına yazmaz; Erk kareyi kurarken surface bölgesi için
ya host'un çizim callback'ini (paylaşılan wgpu cihazı ve komut kodlayıcı)
çağırır ya da host'un dokusunu bölgeye yerleştirir. Bölgeyi host bir düğümle
kaydeder (`erk_surface_create(node)`); konumu, kaydırması ve kırpması
layout'tan gelir.

**M2.5'in ölçümünden sonra yön: doku.** vello_hybrid bir kareyi tek bir
`render` çağrısıyla, tek geçişte çiziyor; araya host'un çizimini sokacak bir
yer yok, callback ancak kareyi bölüp birkaç geçişe ayırmakla olur. Buna karşın
dışarıdan bir dokuyu bir bölgeye yerleştirmeyi zaten biliyor
(`TextureBindings`, `draw_texture_rects`): host kendi dokusuna, Erk'in
cihazında, kendi zamanında çizer; Erk onu display list'teki yerinde,
kırpması ve opaklığıyla, sırası bozulmadan çizer. Kesin karar M10'da, M3'ün
API'si oturunca; bu yön onu bağlamaz.

## 9. Sürümleme

- `erk_abi_version()` → `(major << 16) | minor`. Bir ana sürüm içinde
  yalnızca ekleme yapılır: yeni fonksiyon, yeni sabit, yapıların sonuna alan.
  Kaldırma ya da imza değişikliği ana sürümü artırır.
- 1.0'a kadar (M8) ana sürüm 0'dır ve her küçük sürüm kırıcı olabilir; bu
  belge kırılmaları yazar.

---

## 10. `erk.h`

M3.5'ten beri başlık elle yazılmıyor: `crates/erk-ffi`'den cbindgen ile
üretilir ve [`include/erk.h`](../../include/erk.h)'de durur; üretilenin
depodakiyle aynı olduğunu bir test denetler. M0.5'in elle yazılmış taslağı
(v0.1) git geçmişinde. v0.2'nin taslaktan farkları, her biri ekleme ya da
gerekçeli bir daraltma:

- **Eklenenler:** `ERK_ERR_PLATFORM` (pencere ya da olay döngüsü
  kurulamadı); `ERK_LOG_*` düzeyleri; `ErkConfig`'in sonuna `flags`
  (`ERK_APP_HEADLESS`, `ERK_APP_EMBEDDED_FONTS`, `ERK_APP_CPU`); ekransız
  uygulama için `erk_app_tick`, `erk_app_input` (`ErkInput`, `ERK_INPUT_*`,
  `ERK_BUTTON_*`, `ERK_KEY_*`, `ERK_MOD_*`) ve `erk_app_frame` (`ErkFrame`);
  `erk_on_capture` (§5); denetim için `erk_node_child_count`,
  `erk_node_kind` (`ERK_NODE_*`), `erk_node_tag`,
  `erk_node_attribute_count`, `erk_node_attribute_at` (§8.1).
- **M4'e kalanlar** (M3 planı, karar 1): `erk_node_create`,
  `erk_text_create`, `erk_node_append`, `erk_node_insert_before`,
  `erk_node_remove`, `erk_node_set_attr`, `erk_node_remove_attr`. Motorda
  karşılıkları `Mutation` API'siyle gelir; eklemek kırıcı değil.
- **Daraltılanlar:** `erk_on`, Erk'in henüz üretmediği olay türlerinde
  (girdi, değişiklik, gönderim, tuş: formlarla M5) `ERK_ERR_INVALID_ARGUMENT`
  döner. Başarısız bir `erk_on` `user_data`'yı almaz, `destroy`'u çağırmaz:
  sahiplik host'ta kalır.
- **v0.3 (M4.0):** M4'e kalan çağrılar geldi: `erk_node_create`,
  `erk_text_create`, `erk_node_append`, `erk_node_insert_before`
  (`before` `ERK_NODE_NONE` ise sona), `erk_node_remove`,
  `erk_node_set_attr`, `erk_node_remove_attr` (öznitelik yoksa
  `ERK_ERR_NOT_FOUND`); eklenen: `erk_node_attr` ve sınıf yardımcıları
  `erk_node_add_class`, `erk_node_remove_class`, `erk_node_has_class`.
  DOM'un reddettiği ağaç (bir düğüm kendi içine, belge düğümü, belgeye
  metin, ebeveyni başka olan `before`) ve ad olmayan etiket ya da öznitelik
  adı `ERK_ERR_INVALID_ARGUMENT`. Oluşturulan düğüm belgeye bağlı değildir:
  çizilmez, sorguda bulunmaz, kutusu yoktur; aboneliği eklenince çalışır.
  `erk_text_create` adının yerine taslaktaki gibi kaldı.
- **v0.4 (M4.1):** toplu değişiklik `erk_apply(app, mutations, count,
  created, failed_at)`: `ErkMutation` (`struct_size` dizinin adımı da;
  `ERK_MUTATION_*`), bir değişiklik aynı topluluğun önceki bir
  değişikliğinin oluşturduğu düğümü `ERK_NEW_NODE + i` ile adlandırır
  (gerçek bir düğüm id'sinin üst yarısı nesildir, 0 olmaz). İlk başarısız
  değişiklik topluluğu durdurur, sırası `*failed_at`'a yazılır, öncekiler
  uygulanmış kalır: işlem (transaction) M5'in günlüğüyle. Bilinmeyen bir tür
  hiçbir şey uygulanmadan reddedilir. `erk_query_all` (hepsi ya da hiçbiri,
  `*len` her zaman sayı). Tuş olayları: `erk_on` artık `ERK_EVENT_KEY_DOWN`
  ve `ERK_EVENT_KEY_UP` kabul ediyor (odaktaki elemana, yoksa gövdeye;
  kabarcıklanır); `ErkEvent`'in sonuna `key` (`ERK_KEY_*`) eklendi, `text`
  yazılan karakter. Girdi, değişiklik ve gönderim M5'te kalıyor.
  `ErkEvent`'e alan eklemek kırıcı: sürüm 4.
- **v0.5 (M4.5):** `ERK_KEY_BACKSPACE`: metin girişini kendisi kuran bir
  host'un (M4 planı, karar 4; TodoMVC) geri silme tuşunu ayırabilmesi için.
  Bugüne kadar `ERK_KEY_OTHER` geliyordu; aynı tuş artık başka bir değerle
  geldiği için sürüm 5. `ERK_KEY_*` M5'in metin alanlarıyla büyüyecek; bir
  host tanımadığı değeri `ERK_KEY_OTHER` gibi okumalı.
- **v0.6 (M5.1):** `erk_transaction_begin` ve `erk_transaction_commit`:
  en dıştaki işlem kapanana kadar hiçbir kare hazırlanmaz, hiçbir kare
  belgeyi bir grup değişikliğin ortasında göstermez. İç içe olabilir;
  açılmamış bir işlemi kapatmak `ERK_ERR_INVALID_ARGUMENT`. Değişiklikler
  işlemin içinde de belgeye hemen girer, host yazdığını okur. İşlem geri
  alma (rollback) getirmez: `erk_apply`'ın ilk hatada durup öncekileri
  bırakması sürüyor. p2-incremental §3.2 bunu `erk_apply`'ın kendisi
  sayıyordu; ayrı bir çift gerekti, çünkü bir değişiklik grubunu birden
  çok çağrıyla yapan ve aralarında bekleyen (async) bir bağlama, araya
  giren bir kareyle yarım bir belge gösterebilirdi.
- **v0.7 (M5.3):** satır içi stilin tek bir özelliği, CSSOM'un
  `element.style`'ı gibi: `erk_node_set_style_property` (kısaltma
  uzunlarını kurar, `--ad` özel özellik, boş değer özelliği siler),
  `erk_node_remove_style_property`, `erk_node_style_property` (yoksa
  `ERK_ERR_NOT_FOUND`); toplulukta `ERK_MUTATION_SET_STYLE_PROPERTY` ve
  `ERK_MUTATION_REMOVE_STYLE_PROPERTY`. `style` özniteliği Stylo'nun
  bildirim bloğuyla ayrıştırılıp yeniden yazılır, sıradan bir öznitelik
  değişikliği olarak yeniden stillenir. Bilinmeyen ad ya da özelliğin
  almadığı değer `ERK_ERR_INVALID_ARGUMENT`, hiçbir şey değişmez.
- **v0.8 (M5.7):** `erk_event_prevent_default` (§5): bir tuşun varsayılan
  işi aboneliklerden sonra, iptal edilmediyse yapılır.
- **v0.9 (M5.7):** `erk_on` girdi, değişiklik ve gönderim türlerini
  (`ERK_EVENT_INPUT`, `ERK_EVENT_CHANGE`, `ERK_EVENT_SUBMIT`) kabul ediyor;
  olaylar kontrollerle gelir (M5.8, M5.10), host'un değer yazması olay
  doğurmaz (DOM'daki gibi). Değer API'si, DOM'un `value` ve `checked`'i
  gibi: `erk_node_value` (`erk_node_attr` gibi tampona; değeri olmayan
  elemanda `ERK_ERR_NOT_FOUND`), `erk_node_set_value`, `erk_node_checked`
  (`*out` 1 ya da 0; `option`'da seçili olup olmadığı, DOM'un
  `selected`'ı gibi; onay kutusu, radyo düğmesi ve seçenek dışında
  `ERK_ERR_NOT_FOUND`), `erk_node_set_checked` (yalnızca 0 ya da 1; tek
  seçimli listede seçilen seçenek ötekileri bırakır).
  Değer: `input`'ta yazılan, yoksa `value` özniteliği (satır sonları
  atılmış); `textarea`'da yazılan, yoksa metni; `select`'te seçili
  seçeneğin değeri, yazmak o değerdeki ilk seçeneği seçer; onay kutusu,
  radyo ve `option`'da `value` özniteliği. İşaretlenen bir radyo düğmesi
  grubundakileri (aynı `name`, aynı form) kaldırır. Değeri olmayan
  elemana yazmak `ERK_ERR_INVALID_ARGUMENT`.
- **v0.10 (M5.8):** metin alanında düzenleme ve gezinme tuşları:
  `ERK_KEY_DELETE`, `ERK_KEY_ARROW_LEFT`, `ERK_KEY_ARROW_RIGHT`,
  `ERK_KEY_ARROW_UP`, `ERK_KEY_ARROW_DOWN`, `ERK_KEY_HOME`, `ERK_KEY_END`
  (7–13). Önceden `ERK_KEY_OTHER` gelen tuşlar artık kendi değerleriyle
  geliyor: sürüm 10, M4.5'teki Geri Silme gibi. Odaktaki bir metin
  alanında tuşun varsayılan işi düzenleme; `keydown` iptal edilirse
  yapılmaz. Kullanıcının düzenlemesi `ERK_EVENT_INPUT`, odak giderken
  kullanıcı değeri değiştirdiyse `ERK_EVENT_CHANGE` (`blur`'dan önce).
- **v0.11 (M5.8):** `erk_app_next_tick(app, *out_ns)` (§7): sayfanın
  kendiliğinden değişeceği bir sonraki an, `erk_app_tick`'e verilen
  saatte; yoksa `ERK_ERR_NOT_FOUND`. Odaktaki metin alanının imleci
  host'un saatiyle yanıp söner (yarım saniye görünür, yarım saniye
  görünmez; imleç oynayınca baştan, görünür).
- **v0.12 (M5.8):** pano (M5 planı, karar 5; çekirdek panoya erişmez):
  `erk_app_set_clipboard(app, read, write, user_data, destroy)`. Metin
  alanında Control+C ve Control+X seçimi `write`'a verir (şifre hiçbir
  zaman), Control+V `read`'den aldığını seçimin yerine yazar ve bir
  `ERK_EVENT_INPUT` doğar. `read` metni host'un belleğinde ödünç verir,
  Erk çağrı dönmeden kopyalar; metin yoksa `ERK_ERR_NOT_FOUND`. İkisi de
  Erk'i çağıramaz. `user_data` uygulamanın olur, `destroy` başka bir pano
  kurulunca ya da uygulama yok edilince bir kez çalışır; ikisinden biri
  `NULL` ise `ERK_ERR_INVALID_ARGUMENT` ve sahiplik host'ta kalır. Pano
  kurulmadan pencere sistem panosunu kullanır (yalnızca metin; Linux'ta
  X11, Wayland oturumları XWayland üzerinden); penceresiz uygulamanın ya da
  sistemin panosu olmayan bir pencerenin (görüntü sunucusu yok) kendi
  panosu vardır, uygulama içinde kopyalar; ikincisinde bir uyarı loglanır.
  Panoya yazılan metin hiçbir zaman loglanmaz.
- **v0.13 (M5.8):** imlecin dikdörtgeni (M5 planı, karar 6):
  `erk_app_caret_rect(app, *out)` ve `ErkRect` (`struct_size` ile, sonuna
  alan eklenebilir). Odaktaki metin alanının imlecinin son karedeki yeri:
  alanın etrafındaki dönüşümlerden geçmiş sınırlayıcı kutu, görüntü
  alanına göre CSS pikselinde (cihaz pikseli host'un verdiği ölçekle
  çarpılarak). İmleç sönükken de vardır; odakta metin alanı yoksa
  `ERK_ERR_NOT_FOUND`. Kendi penceresini süren host IME'nin aday
  penceresini her `tick`'ten sonra buna göre koyar; Erk'in penceresi
  bunu kendisi yapar (winit `set_ime_cursor_area`). Ayrı bir olay yok:
  dikdörtgen yalnızca bir karede değişir, kareyi de host'un `tick`'i
  hazırlar.
- **v0.14 (M5.8):** IME kompozisyonu (M5 planı, karar 6): girdi türleri
  `ERK_INPUT_PREEDIT` (8) ve `ERK_INPUT_COMMIT` (9), metin `text`'te;
  `ErkInput`'un sonuna `caret` (ön düzenlemenin imleci, metne bayt
  olarak; metnin ötesi, örneğin `UINT32_MAX`, sonu; alanı bilmeyen eski
  yapıda da sonu). Ön düzenleme odaktaki metin alanında imlecin yerinde,
  altı çizili gösterilir, değere girmez; boş metin onu bitirir. Onay
  metni yapıştırma gibi yazar, bir `ERK_EVENT_INPUT`. Kompozisyon
  sürerken tuşlar alanı düzenlemez; odak değişince ya da alana basılınca
  biter; şifre alanı kompozisyon almaz. Geçersiz UTF-8
  `ERK_ERR_INVALID_ARGUMENT`. Kompozisyon sürerken `erk_app_caret_rect`
  kompozisyonun başını verir.
- **v0.15 (M5.9):** `ERK_EVENT_TOGGLE` (9): kullanıcı bir `details`'in
  özetine basınca (ya da odaktaki özette Enter veya Space) `details`
  açılıp kapanır ve ona bu olay gelir; kabarcıklanmaz. Tıklamanın
  varsayılan işidir: tıklama aboneliklerinden biri onu iptal ederse
  (`erk_event_prevent_default`) açılmaz. Host `open`'ı kendisi koyarsa
  olay yoktur.
- **v0.16 (M5.9):** `ERK_EVENT_BEFORETOGGLE` (10): bir popover açılmadan
  ya da kapanmadan önce ona gelir, kabarcıklanmaz; ardından
  `ERK_EVENT_TOGGLE`. Açılırken `erk_event_prevent_default` açılmayı
  durdurur; kapanırken iptal edilemez, abonelik popover'ı hâlâ açık
  görür. Olaylar teker teker dağıtılır: bir olayın abonelikleri bitmeden
  arkasından gelen iş yapılmaz (`beforetoggle` iptal edilmediyse açılış,
  sonra `toggle`). Popover'ı yalnızca düğmeleri, dışarıya basış ve
  Escape açıp kapatır; host'un açıp kapatması `<dialog>`'un C-ABI'siyle
  gelir. Host popover'ı taşır, siler ya da `popover` durumunu
  değiştirirse popover olaysız kapanır.
- **v0.17 (M5.9):** Diyaloglar ve host'un popover'ları: `erk_dialog_show`,
  `erk_dialog_show_modal`, `erk_dialog_close` (dönüş değeri; boş
  işaretçi değeri olduğu gibi bırakır), `erk_dialog_return_value`,
  `erk_popover_show`, `erk_popover_hide`. Host'un yaptığı hiçbir olay
  doğurmaz, taşıdığı odak da odak olayı göndermez. `ERK_EVENT_CANCEL`
  (11): kullanıcı Escape'le modal bir diyalogu kapatmak ister;
  `erk_event_prevent_default` açık tutar. `ERK_EVENT_CLOSE` (12):
  kullanıcının kapattığı diyalog kapandı. İkisi de kabarcıklanmaz.
  Modal diyalog açıkken sayfanın geri kalanı etkisizdir: basış diyaloga
  gider, odak içinde kalır.
- **v0.18 (M5.9):** `ERK_EVENT_COMMAND` (13): `commandfor`'lu bir
  düğmeye basılınca adlandırdığı öğeye gelir, kabarcıklanmaz; komut
  ondan sonra çalışır. `ErkEvent`'in sonuna `command` (komut: yerleşik
  olan HTML'in adıyla, özel `--ad` düğmenin yazdığı gibi; başka olaylarda
  boş) ve `source` (düğme; başka olaylarda 0) eklendi; `struct_size`
  onları içerir. `erk_event_prevent_default` yerleşik komutu durdurur;
  özel komut yalnızca host'a söylenir. `ERK_EVENT_CANCEL` artık
  `request-close` komutunda da gelir (`closedby=none` olsa da). Modal
  açılan diyalog, ataları olmayan açık `auto` popover'ları kapatır:
  komutla açılınca her biri `beforetoggle` ve `toggle` ile, host
  açınca olaysız.
- **v0.18, sürüm değişmeden (M5.10):** `ERK_EVENT_INPUT`,
  `ERK_EVENT_CHANGE` ve `ERK_EVENT_SUBMIT` HTML'deki gibi kabarcıklanır:
  bir form bütün kontrollerini tek abonelikle duyar. M5.7'den beri
  kabarcıklanmıyorlardı; bu bir hataydı, yapı değişmediği için sürüm
  aynı. Onay kutusu ve radyo düğmesi tıklama dağıtılmadan önce değişir
  (callback yeni değeri okur); `erk_event_prevent_default` geri alır,
  değilse ardından `ERK_EVENT_INPUT` ve `ERK_EVENT_CHANGE` gelir (zaten
  seçili radyoda hiçbiri). Etikete basış kontrolünü odaklar ve ona bir
  tıklama gönderir. Devre dışı kontrole (özniteliğiyle ya da `disabled`
  bir `fieldset`'le) tıklama gitmez, odak da gitmez.
- **v0.18, sürüm değişmeden (M5.10, ikinci PR):** `ERK_EVENT_SUBMIT`
  artık gerçekten gelir: formdaki bir gönder düğmesine tıklama host
  önlemezse forma, ya da satırlık bir metin alanında Enter (formun ilk
  gönder düğmesine bir tıklama; düğmesi yoksa ve başka engelleyen alan
  yoksa doğrudan form). `ErkEvent`'in `source`'u gönderimde gönderen
  düğmedir (DOM'un `SubmitEvent.submitter`'ı), Enter'la düğmesiz
  gönderimde 0. `erk_event_prevent_default` `method=dialog` formunun
  diyalogunu açık tutar; önlenmezse diyalog düğmenin değeriyle kapanır
  ve `ERK_EVENT_CLOSE` gelir. Erk hiçbir yere bir şey göndermez:
  gönderimin içeriği host'undur. Yapı değişmediği için sürüm aynı.
- **v0.18, sürüm değişmeden (M5.10, üçüncü PR):** Odaktaki açılır bir
  `select`'te oklar, Home ve End seçimi değiştirir; ardından
  `ERK_EVENT_INPUT` ve `ERK_EVENT_CHANGE` `select`'e gelir. Seçimi
  değiştirmeyen tuş olay doğurmaz. Host'un `erk_node_set_value`'yla
  seçtiği seçenek olay doğurmaz, ama artık bir sonraki karede çizilir.
- **v0.18, sürüm değişmeden (M5.10, dördüncü PR):** Açılır `select`'e
  basış, Space ya da Alt'lı ok listesini açar; listedeki bir seçeneğe
  basış onu seçer, seçim değiştiyse `ERK_EVENT_INPUT` ve
  `ERK_EVENT_CHANGE` `select`'e gelir. Seçeneğe basışın
  `ERK_EVENT_CLICK`'i seçeneğe gelir (hedef seçenek, yolu `select`'ten
  geçer). Liste sayfanındır: host listeyi göremez, açıp kapatamaz;
  açılıp kapanması olay doğurmaz.
- **v0.19 (M5.11):** Erişilebilirlik ağacı, kendi penceresini süren
  host için (§6.1): `erk_access_tree` son karenin ağacını alıp
  uygulamada tutar ve düğüm sayısını verir; `erk_access_node` bir
  konumdaki düğümü `ErkAccessNode`'a yazar (rol `ERK_ROLE_*`, düğüm,
  `ERK_ACCESS_*` bayrakları: adı, değeri, işaretlenebilirliği ve
  işaretliliği, seçilebilirliği ve seçiliği, açılabilirliği ve açıklığı,
  devre dışılığı, odak alabilirliği ve odağı, kutusunun olup olmadığı;
  başlık düzeyi, ad ve değer, kutu, çocuk sayısı); `erk_access_child`
  bir çocuğun konumunu verir. Ad ve değer ödünç: bir sonraki
  `erk_access_tree`'ye kadar. Konumların dışı `ERK_ERR_NOT_FOUND`.
  `erk_node_focus` odağı işaretçisiz taşır (DOM'un `focus()`'u, ekran
  okuyucunun odak isteği): odak alabilen eleman alır ve gösterir, başka
  düğüm odağı yerinde bırakır; blur ve focus olayları dönmeden
  aboneliklere gider, bu yüzden bir aboneliğin içinden çağrılamaz.
- **v0.21 (M6.0):** `erk_app_pump` ve `erk_app_close` (§7). Kendi olay
  döngüsü olan host'lar (Node.js, Bun, Python) Erk'in penceresini
  döngülerinin bir turunda sürer; host pencereyi kapatabilir. Ekleme;
  sürüm, M6'nın bağlamaları yüklenirken tam eşitlik aradığı için artıyor.
- **v0.22 (M7.6):** DevTools ve hot reload C-ABI'de:
  `erk_devtools_enable(app, key)`, `erk_devtools_toggle(app)` (§8.1) ve
  `erk_resource_changed(app, url, &asked)` (§6). İşlev tuşları kendi
  değerleriyle (§7): `ERK_KEY_F1`–`ERK_KEY_F24` (14–37), olaylarda ve
  `erk_app_input`'ta. Önceden olaylarda `ERK_KEY_OTHER` geliyordu; aynı
  tuş artık başka bir değerle geldiği için kırıcı, M4.5'teki Geri Silme
  gibi.
- **Kütüphanenin adı:** workspace'te `erk` crate'i ve `erk` ikilisi olduğu
  için (Windows'ta aynı adlı `.pdb` birbirini ezer) derleme çıktısı
  `erk_ffi.dll`/`liberk_ffi.so`/`liberk_ffi.dylib`; dağıtılan kütüphanenin
  `erk` adını alması paketlemenin işi (M8).

## 11. Kural → muhafız takvimi

Muhafız ilkesi gereği her kuralın muhafızı koruduğu kodla aynı PR'da gelir.
Bu tablo hangi kuralın ne zaman ve nasıl zorlanacağını söyler.

| Kural | Zorlama | Taş |
|---|---|---|
| Çekirdek G/Ç, ortam ve saat kullanmaz (§1.3) | `check-core-io.sh` | Bugün |
| UI ↔ raster sınırı düz veri (§1.1) | `check-renderer-surface.sh`: mesajlar ve M3.0'dan beri display list ile tablo güncellemeleri (`list.rs`) yalnızca prelude tipleri ve kendi tipleri; display list tipleri başka dosyada tanımlanamaz | Bugün, M3.0 |
| `erk-renderer` pencere katmanını bilmez | CI: `cargo tree -p erk-renderer` çıktısında `winit`/`softbuffer` yok | M1 |
| `unsafe` yalnızca `erk-style` ve `erk-ffi`'de | Lint devralma istisna listesi (CI); `check-ffi.sh`: `erk-ffi`'de her `unsafe` izni (tek başına, başka lint'lerle ya da `expect` olarak) `// SAFETY:` gerekçeli | M3.5 |
| `erk.h` üretilir ve güncel | `erk-ffi`'nin testi cbindgen ile üretip `include/erk.h`'yle karşılaştırır; C örneği üç işletim sisteminde derlenip çalışır | M3.5 |
| Panik sınırı geçmez, zehirlenme (§8) | `check-ffi.sh`: her dışa açılan işlev `guard`/`guard_free`/`subscribe`'dan geçer; enjekte edilen panikle test (`PANIC`, sonra `POISONED`, `destroy` çalışır) | M3.5 |
| Yanlış iş parçacığı (§4) | Başka iş parçacığından çağıran test (hiçbir şey değişmiyor); `erk_app_post` ve `erk_resource_complete` başka iş parçacığından | M3.5 |
| Dizeler kopyalanır, tampon yarım yazılmaz (§3) | C örneği: girdiyi çağrıdan hemen sonra eziyor, `BUFFER_TOO_SMALL`'da tamponun değişmediğini denetliyor; Linux'ta AddressSanitizer ile | M3.5 |
| `destroy` tam bir kez (§5) | Sayaçlı test: `erk_off`, düğüm silme ve `erk_app_destroy` yollarının üçü, başarısız `erk_on`'da hiç | M3.5, M4 |
| Başka ya da yok edilmiş bir uygulamanın id'si hiçbir düğümü göstermez (§2) | İki `ErkApp`'te aynı sırayla oluşturulan düğümler: birinin id'leri ötekinde `ERK_ERR_STALE_NODE`; yok edilip yeniden oluşturulan bir uygulamada eski id'ler de; dış id hiçbir zaman 0 değil (özellik testi) | M3 |
| Eski id hiçbir düğümü göstermez (§2) | Birim testi; `Mutation` fuzz'ı; `erk_load_html` sonrası eski id testi | M3, M4 |
| Yanlış türde kaynak reddedilir (§6) | Görüntü isteğine stil sayfası verisiyle yanıt veren test | M1 (görüntüler gelince) |
| Kaynak yalnızca callback'ten (§6) | `url("file:///...")` içeren sayfada hiçbir dosyanın okunmadığını ve sağlayıcının çağrıldığını doğrulayan test | M1 (görüntüler gelince) |
| Vurgu kaplaması belgeye girmez (§8.1) | Vurgu açıkken ve kapalıyken DOM dökümü ve hesaplanmış stiller aynı; display list'te yalnızca kaplama öğesi farklı | M2 |
| Aşama süreleri çekirdeğe saat sokmadan ölçülür (§8.1) | `check-core-io.sh` zaten `Instant::now`'ı çekirdekte yasaklıyor; `erk_last_frame_timings` testi | M3 |
| Yapılar genişletilebilir, sürüm (§2, §9) | Kısa `ErkConfig` (alanları okunmuyor) ve kısa `ErkBox` (alanları yazılmıyor) testi; `erk_abi_version` testi | M3.5 |
| DevTools bir host'tur, yalnızca `erk`'e bağımlı (§8.1) | `check-devtools-deps.sh`: `erk-devtools`'un projeden normal ve derleme bağımlılıkları, her hedef ve özellik, derinlik 1'de yalnızca `erk`; `check-binding-deps.sh`: `erk`'e bağımlı olabilenlerin kapalı listesinde | M7.2 |
| Motor hiçbir portu dinlemez (§8.1) | `check-no-listening.sh`: workspace'in Rust kaynaklarında dinleyen soket ve ağ yolu yok (yorumlar hariç); `Cargo.lock` ve `fuzz/Cargo.lock`'ta sunucu, soket ve HTTP crate'leri yok, gerekçeli istisnalar dışında | M7.2 |
