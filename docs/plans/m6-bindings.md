# Erk Engine M6 (Bağlamalar: Python, Go, JavaScript/TypeScript) Uygulama Planı

**Hedef:** Erk'i Rust dışındaki dillerden sürmek: Python, Go ve Node.js ile
Bun'da JavaScript/TypeScript. Hepsi aynı C-ABI'den (`include/erk.h`,
`erk_ffi` paylaşımlı kütüphanesi); hiçbiri `erk`'in Rust API'sine
bağlanmaz ve hiçbiri Erk'e bir betik motoru getirmez: dil süreci host'tur,
Erk çizer ve olayları bildirir. Kabul: `pip install erk-engine` Windows
ve Linux'ta çalışıyor ve README'deki Python örneği bir pencere açıp bir
tıklamaya yanıt veriyor; aynı örnek Go ile çalışıyor; sayaç ve TodoMVC
TypeScript ile hem Node.js'te hem Bun'da çalışıyor (`npm install`, `bun add`;
Windows ve Linux); silinmiş bir düğüme dokunan kod dilin hatasını alıyor,
süreç çökmüyor; Erk'in hiçbir derlemesinde JS motoru yok; Python örneğinin
belleği yayımlı, yorumlayıcının payı ayrı.

**Mimari:** [p1-embedded.md](../design/p1-embedded.md) §3.3 (2026-10-07,
proje sahibinin kararı: bütün diller C-ABI'den) ve
[p1-contract.md](../design/p1-contract.md). Sözleşme değişmez: UI iş
parçacığı uygulamayı oluşturan iş parçacığıdır (§4), callback'ler kareler
arasında ve UI iş parçacığında çalışır, her aboneliğin `destroy`'u tam bir
kez çalışır (§5), panik sınırı geçmez ve uygulamayı zehirler (§8), 1.0'a
kadar her küçük ABI sürümü kırıcı olabilir (§9). Bu plan bunlara tek bir
ekleme yapar: host'un döngüsünden pompalanan pencere (karar 6).

**Teknoloji:** Python'da cffi (ABI kipi), Go'da cgo, Node.js ve Bun'da
`erk.h` üstünde C ile yazılmış bir Node-API eklentisi. Yeni bağımlılıklar
motorun değil, bağlama paketlerinin: cffi (MIT), Node-API başlıkları (MIT,
yalnızca derlemede), TypeScript (Apache-2.0, yalnızca CI'da). Erk'in
`Cargo.lock`'una hiçbiri girmez.

## Kararlar

1. **Sıra: ortak döngü, Python, Go, JS/TS.** Yol haritasının sırası korunur
   (Python ilk bağlama kararı). Önüne bir adım girer (M6.0): pencereyi
   host'un döngüsünden pompalamak. JS'in önkoşulu bu (karar 6), ama ilk
   tüketicisi Python: Ctrl+C'nin pencere açıkken çalışması için de
   gerekiyor. JS'ten önce Python ve Go'da sınanmış olur.
2. **Bağlamanın derlemesi Rust istemez** (p1-embedded §3.3, gerekçe 4).
   Her paket `include/erk.h`'den ve CI'ın derlediği `erk_ffi`
   kütüphanesinden kurulur. **Yol haritasındaki "maturin ile platform
   wheel'leri" satırından sapma:** maturin Rust crate'ini kendisi derler ve
   cffi kipinde başlığı kendi cbindgen'iyle yeniden üretir. Bu, testle
   korunan `erk.h`'nin yanında sapabilecek ikinci bir başlık demek;
   bağlamanın derlemesi de Rust araç zincirine bağlanır. Yerine: wheel
   önceden derlenmiş kütüphaneyi ve `erk.h`'yi paketleyen düz bir Python
   derleme arka ucuyla kurulur (hangisi olacağı M6.2'de). Yol haritasının
   satırı bu PR'da düzeltildi.
3. **Python: cffi'nin ABI kipi** (`ffi.dlopen`). Kurulumda C derleyicisi
   gerekmez. Wheel Python sürümüne bağlı değildir (`py3-none-<platform>`):
   platform başına tek wheel. `cdef` elle yazılmaz: derleme sırasında
   `erk.h`'den, önişlemci satırları atılarak üretilir. Reddedilenler:
   - ctypes: bağımlılık istemez ama yapı düzenleri elle yazılır ve başlıktan
     sessizce sapar;
   - cffi'nin API kipi: Python sürümü başına derlenmiş bir uzantı, yani ya
     kurulumda derleyici ya da sürüm başına wheel.

   Desteklenen en eski sürüm Python 3.11 (3.10 2026-10'da destek dışı
   kaldı).
4. **Go: cgo**, önsözde yalnızca `#include "erk.h"`. Go'nun çöp
   toplayıcısının işaretçisi C'ye geçmez: `user_data` bir `cgo.Handle`'dır,
   `destroy` onu siler.
   - **UI iş parçacığı.** Goroutine'ler iş parçacıkları arasında gezer. Bu
     yüzden paket `init`'te `runtime.LockOSThread()` çağırır: ana goroutine
     ana iş parçacığına kilitlenir, macOS'un ana iş parçacığı kuralı da
     böyle tutar. Başka bir goroutine'den çağrı `ErrWrongThread` döner;
     arka plan işinden dönüş `app.Post(func)` ile (`erk_app_post`).
   - **purego reddedildi.** cgo'suz `dlopen` sunar ve Windows'ta C
     derleyicisi istemez. Ama `ErkStr` ve `ErkString` C-ABI'nin her yerinde
     değerle geçiyor ve purego'nun yapıyı değerle geçirmesi platforma
     bağlı.
   - **Bedeli:** Windows'ta Go kullanıcısı MinGW-w64 ister. Belgelenir, CI
     onunla derler.
5. **Node.js ve Bun: `erk.h` üstünde C ile yazılmış ince bir Node-API
   eklentisi** (p1-embedded §3.3, açık soru 1'in cevabı).
   - **Neden:** Node ve Bun ikisi de Node-API eklentisi yüklüyor. Tek bir
     ikili iki çalışma zamanında aynı kod yolunu koşar. `koffi` ve
     `bun:ffi` iki ayrı yol olurdu, kabul ise iki çalışma zamanında aynı
     davranışı istiyor.
   - **Callback'ler:** JS fonksiyonları eklentide `napi_ref` ile tutulur,
     `destroy` onları bırakır. Çöp toplayıcının topladığı bir fonksiyon C'de
     asılı kalmaz.
   - **Çağrı maliyeti:** bir FFI kütüphanesinden düşük beklenir. M6.4'ün
     ilk PR'ı bunu ölçer (B21). Ölçüm kararı tersine çevirirse burada
     yazılır. **Ölçüldü (M6.4):** tek tek çağrıda eklenti değişiklik başına
     910 ns, `koffi` 2151 ns, C 697 ns. Eklenti C'nin üstüne ~210 ns, `koffi`
     ~1450 ns ekliyor; karar duruyor. Ayrıntı M6.4'ün yürütme notlarında.
     Bağlamanın kendisiyle (eklentinin PR'ı): aynı oturumda C 373 ns,
     Node 565 ns, Bun 619 ns; toplu yol Node'da 516, Bun'da 472 ns.
   - **Eklentinin C'si:** motorun dışında projenin ilk C kodu, bu yüzden
     muhafızla gelir: `-Wall -Wextra -Werror` ve testleri Linux'ta
     AddressSanitizer altında koşar (`hello.c` gibi). Gerekçe ve cevaplar
     M6.4'te p1-embedded §3.3'e yazılır.
6. **Pencere host'un döngüsünden pompalanır: `erk_app_pump`** (ABI 21,
   p1-embedded §3.3, açık soru 2'nin cevabı).
   - **Ne yapar:** `erk_app_pump(app, timeout_ns, &running)` pencereyi ilk
     çağrıda açar, gelen olayları işler, kareyi çizer. En çok `timeout_ns`
     kadar bekleyip döner; pencere kapanınca `running` 0 olur. Altında
     winit'in `pump_app_events`'i var (Windows, macOS, X11 ve Wayland).
     `erk_app_run` olduğu gibi kalır.
   - **JS'te:** `app.run()` bir Promise döner. Pompalama Node'un ve Bun'ın
     zamanlayıcılarıyla yapılır, hiçbir zaman beklemeden (`timeout_ns` 0).
     Böylece JS'in zamanlayıcıları ve G/Ç'si pencere açıkken de akar.
   - **Python'da:** `App.run()` en çok 100 ms bekleyerek pompalar (ya da
     `erk_app_next_tick`'e kadar, hangisi önceyse). Sinyaller turlar
     arasında işlenir: Ctrl+C pencereyi kapatır.
   - **Ölçüt, ölçümle (M6.4):**
     - boştaki pencere bir çekirdeğin %1'inden azını harcıyor;
     - tıklamadan JS callback'ine p95 ≤ 16,7 ms;
     - pencere açıkken bir `setTimeout` en çok bir kare gecikiyor.

     Tutmazsa libuv'un arka ucuna bağlanan bir bütünleşme gerekir. Bun
     libuv'un çoğunu eklentilere açmadığı için o yol iki çalışma zamanında
     ayrışır; bu yüzden ilk seçenek değil.
   - **macOS:** Node'un, Bun'ın ve Python'un JS ya da ana iş parçacığı,
     sürecin ana iş parçacığıdır. Go karar 4'teki gibi.
7. **Durum kodu dilin hatasıdır; host'un hatası C sınırını geçmez.**
   - **Çeviri:**
     - Python'da `ErkError`'ın alt sınıfları (`StaleNodeError`,
       `WrongThreadError`, …);
     - Go'da `errors.Is` ile sınanan `ErrStaleNode` gibi `error` değerleri
       (Go'nun deyimi istisna değil, hata değeri);
     - JS'te `code` alanlı `ErkError`.
   - **Host'un hatası:** bir callback'ten çıkan Python istisnası, Go
     paniği ya da JS istisnası sınırı geçmez. Bağlamanın trambolininde
     yakalanır; olay öteki aboneliklere yine dağıtılır; `run`, `pump` ya
     da `tick` dönünce çağırana yeniden atılır. Rust'ın `resume_unwind`'iyle
     aynı anlam (p1-contract §8).
   - **Silinmiş düğüm:** silinmiş bir düğüme dokunan kod dilin hatasını
     alır, süreç ayakta kalır (kabul).
8. **Eleman nesnesi yalnızca bir `NodeId` taşır.**
   - **Kimlik:** iki eleman nesnesi aynı `NodeId`'yi taşıyorsa eşittir.
   - **Tutma yönü:** DOM hiçbir dil nesnesi tutmaz. Callback'ler
     bağlamanın kendi tablosunda durur, anahtarları `user_data`'dır;
     `destroy` onları tablodan çıkarır. DOM ile çöp toplayıcı arasında
     döngü yok (p1-embedded §3.3).
   - **Test:** her bağlamada 10 bin abone ol/sil döngüsünden sonra tablo
     boş.
9. **ABI sürümü yüklerken denetlenir.** Bağlama `erk_abi_version()`'ın
   derlendiği sürüme tam eşit olmasını ister: 1.0'a kadar her küçük sürüm
   kırıcı olabilir. Eşit değilse hiçbir çağrı yapılmadan, iki sürümü
   yazan açık bir hata verir.
10. **Düşük seviye API'nin tamamı, üstünde kolaylıklar.**
    - **Kapsam:** her bağlama `erk.h`'nin her işlevini sarar ya da
      gerekçeli bir listede bırakır.
    - **Üstündekiler:** nesne yönelimli katman (`App`, `Element`,
      `on("click", ...)`) ve seçici tabanlı kolaylıklar (Go'da
      `OnClick("send", ...)`) düşük seviyenin üstünde durur, onun yerini
      almaz.
    - **Sabitler:** her dilde `erk.h`'den üretilir ve testle güncel
      tutulur: olay türleri, durum kodları, `ERK_APP_*`.
11. **Aynı anlam, aynı pikseller.**
    - **Davranış:** her bağlamanın testleri C örneğinin (`hello.c`)
      sınadıklarını sınar: ekransız sayfa, tıklama ve olayı, dizelerin
      kopyalanması, `destroy`'un bir kez çalışması.
    - **Görüntü:** TodoMVC'nin ekransız karesi Rust TodoMVC'sinin altın
      görüntüsüyle (`crates/erk/tests/golden/todomvc.png`) piksel piksel
      aynı olmak zorunda. Bir bağlamanın farklı davranması böyle
      görünür; kâhin yine Rust'ın çıktısı.
12. **Bağlamalar `bindings/` altında, workspace'in dışında.** Yerleri
    `bindings/python`, `bindings/go` ve `bindings/node`. Go modülünün yolu
    `github.com/eywatronics/erk-engine/bindings/go`. Hiçbirinin
    `Cargo.toml`'u yok; olursa muhafız düşer.

## Açık sorular

- **Paket adları ve kayıtlara yayımlama.** `erk` adı PyPI'de ve npm'de dolu
  olabilir; adımın başında bakılır, yedek `erk-engine`. Kayda (PyPI, npm)
  yayımlamak dışa dönük bir iş, proje sahibinin kararı. M6'nın kabulü CI'ın
  derlediği paketlerle de ölçülebilir (`pip install ./dist/erk-….whl`,
  `npm install ./erk-….tgz`, `bun add ./erk-….tgz`). Öneri: adlar
  erkenden alınır, gerçek yayımlama M8'in 1.0'ıyla. M6.2'de.
  **Python'da cevap (M6.2):** `erk` PyPI'de dolu; paketin adı `erk-engine`,
  içe aktarılan modül `erk`. Ad kayıtta alınmadı; alınması ve yayımlama
  proje sahibinin kararı. npm M6.5'te.
  **npm'de cevap (M6.5):** `erk` npm'de de dolu; paket `erk-engine`,
  platform paketleri `erk-engine-win32-x64` ve `erk-engine-linux-x64-gnu`
  (2026-12-18'de üçü de boştu). Adlar alınmadı, paketler `private`:
  yayımlamak ve adları almak proje sahibinin kararı.
- **Go'da kütüphanenin dağıtımı.** Go modülü kaynak koddur; `erk_ffi`
  kullanıcıya nasıl ulaşır?
  - Paylaşımlı kütüphane, bir sürüm arşivi ve `pkg-config` dosyasıyla
    (`erk.pc`).
  - Ya da `staticlib` ile statik bağlama: tek ikili, Go'nun alışkanlığı.
    Windows'ta MinGW, MSVC'nin `.lib`'ini bağlayamaz; bu da ayrı bir
    `x86_64-pc-windows-gnu` derlemesi demek.

  M6.3'te; ölçüt kurulum adımlarının sayısı ve CI'daki derleme süresi.
  **Cevap (M6.3):** paylaşımlı kütüphane ve `erk.pc`. Statik bağlamanın
  ölçümü ve gerekçe M6.3'ün yürütme notlarında.
- **Linux wheel'inin glibc tabanı.** Kütüphane `manylinux_2_28`
  kapsayıcısında mı derlenir, yoksa wheel CI makinesinin glibc'siyle mi
  etiketlenir (daha dar)? `auditwheel` denetimi CI'da. M6.2'de.
  **Cevap (M6.2):** `manylinux_2_28` kapsayıcısında derleniyor; gerekçesi
  M6.2'nin yürütme notlarında.
- **macOS.** Kabul Windows ve Linux. Bağlamaların ekransız testleri macOS'ta
  da koşar (CI zaten üç işletim sisteminde), paketler macOS için M8'e kadar
  derlenmez. Pompalanan pencere macOS'ta elle denenir.
  **M6.6:** elle denenmedi, proje sahibinin makinelerinde macOS yok. CI'da
  macOS'ta ekransız testler ve Rust'ın pencere testi koşuyor; pompalanan
  pencerenin macOS'ta elle denenmesi M8'e (macOS paketleri) kalıyor.
- **Python'da asyncio.** `App.run()` döngüyü kendisi sürer. asyncio'nun
  döngüsüyle birlikte çalışmak (`await app.run_async()`) M6'nın kabulünde
  yok; pompa bunu ucuz kılarsa M6.2'de, değilse "Later".
  **M6.2: "Later".** Pompa bunu mümkün kılıyor: `run_async` asyncio'nun
  döngüsünden beklemeden pompalar. Ama beklemeden pompalamanın boştaki
  CPU'su ve gecikmesi JS'in ölçütleriyle (karar 6) aynı soru ve M6.4'te
  ölçülüyor; cevap oradan gelir.
  **M6.6:** "Later"da kalıyor. M6.4'ün ölçümü yolu gösterdi: JS'in döngüsünde beklemeden
  pompalayan `run()` boşta medyan %1'in altında CPU harcıyor, tıklamadan
  callback'e p95 16,7 ms'nin altında. asyncio'da aynı tur (`loop.call_later`) aynı
  sonucu vermeli, ama ölçülmedi ve kabulde yok.

## Genel kısıtlar

- **Sözleşme önce:** `erk_app_pump` ve C-ABI'ye giren her şey önce
  p1-contract'ta, gerekçesiyle; ABI sürümü artar.
- **Adım başına PR**, `main`'den (`m6/...`). C-ABI'ye dokunan adımda
  `hello.c` ve `erk.h`'nin karşılaştırma testi; bağlama adımlarında o
  bağlamanın CI işi aynı PR'da.
- **Yeni bağımlılık bir karardır:** bağlama paketlerinin bağımlılıkları da
  lisansıyla plana yazılır; GPL ailesinden hiçbiri. Erk'in `Cargo.lock`'una
  giren bir bağımlılık `deny.toml`'un listesinden geçer.
- **Test disiplini:** her değişiklik testle başlar; her yeni test bir
  mutasyonla, her yeni muhafız kasıtlı ve eşdeğer ihlallerle denenir.
- **M5'ten kalan açık işler bu taşın kapsamı değil:** bir kutunun tek
  değişikliğinin p95'i, B8'in erişilebilirlik maliyeti, boş alana ilk
  harf, GPU yolunun bellek çıtası. Onlar M5'in kabul notlarında.

---

### M6.0: Pompalanan pencere

- [x] `erk_app_pump` ve `erk_app_close` p1-contract §7'de; `erk`'te
  `App::pump` ve `Context::close`, C-ABI'de ABI 21. `erk_app_run` aynı.
  Ekransız bir uygulamada pompa `ERK_ERR_PLATFORM` (`erk_app_run` gibi),
  callback içinden `ERK_ERR_REENTRANT`; kapatmak callback içinden de
  çağrılabilir.
- [x] Pencere testi (`crates/erk/tests/window.rs`):
  - Linux CI'da Xvfb altında, tıklama `xdotool`'un gönderdiği gerçek bir
    X girdi olayı;
  - Windows'ta runner'ın masaüstünde, kapatma gönderilen işten.

  Sınadıkları: pencere ilk turda açılıyor; ilk karesi çiziliyor; beklemesi
  söylenen tur o sürede dönüyor; sınırsız bekleyen tur başka bir iş
  parçacığının gönderdiği işle uyanıyor; tıklamanın callback'i pencereyi
  kapatıyor ve `running` 0 oluyor, sonraki turlar beklemeden 0 veriyor;
  bir callback'teki panik pompadan çıkıyor (ikinci süreçte).
- [x] `hello.c` pencereyi pompalıyor ve kapatıyor (Linux'ta Xvfb ile).

### M6.1: Python, düşük seviye

- [x] `bindings/python`: cffi'nin ABI kipi, `cdef` `erk.h`'den üretiliyor,
  paketin kütüphanesi tam yoluyla yükleniyor; ABI sürümü denetimi
  (karar 9); durum kodları hatalara (karar 7); `user_data` ve `destroy`
  ile callback tablosu (karar 8); callback'ten çıkan istisna `tick` ve
  `run` dönünce yeniden atılıyor.
- [x] Testler (pytest) `hello.c`'nin sınadıklarını sınıyor; üç işletim
  sisteminde CI'da, ekransız.
- [x] **Muhafızlar** (proje kurallarının M6 satırı):
  - (a) workspace'te `erk`'e bağımlı olan yalnızca `erk-ffi` ve
    `erk-shell` (`cargo tree --invert`, her hedef ve özellik, normal ve
    derleme bağımlılıkları);
  - (b) `bindings/` altında Rust yok (`Cargo.toml`, `.rs`, `build.rs`,
    `[tool.maturin]`). Projeden içerilen tek başlık `erk.h`. Her bağlama
    CI'da yalnızca `erk.h`'nin ve kütüphanenin kopyalandığı geçici bir
    dizinden derlenip test ediliyor;
  - (c) kapsam: `erk.h`'nin her işlevi bağlamada kullanılıyor ya da
    `bindings/python/unwrapped.txt`'te gerekçesiyle; iki yönlü (listede
    olup kullanılan ya da başlıkta olmayan da düşürür).

  Her biri kasıtlı ve eşdeğer ihlallerle; proje kuralları tablosu aynı
  PR'da.

### M6.2: Python, nesne katmanı ve wheel

- [x] `App`, `Element`, `app.query("#send")`, `el.on("click", fn)`,
  `with app.transaction():`, öznitelik, sınıf, metin ve değer
  özellikleri; `App.run()` pompayla, Ctrl+C pencereyi kapatıyor.
- [x] README'deki Python örneği: bir pencere, bir düğme, tıklamaya yanıt.
  CI'da ekransız sürümü koşuyor.
- [x] TodoMVC Python'da; ekransız karesi Rust'ın altın görüntüsüne eşit
  (karar 11).
- [x] Wheel'ler (Windows, Linux) CI'da önceden derlenmiş kütüphaneden;
  temiz bir sanal ortama kurulup örnek çalıştırılıyor. Dağıtılan
  kütüphanenin boyutu `size-budget.txt`'te.
- [x] Açık sorular: paket adı, glibc tabanı.

### M6.3: Go

- [x] `bindings/go`: cgo, `cgo.Handle`, `LockOSThread`, `error`
  değerleri, `Post`; düşük seviye API'nin tamamı; seçici tabanlı
  kolaylıklar (`OnClick("send", ...)`).
- [x] README örneğinin Go sürümü; TodoMVC Go'da, altın görüntüye eşit;
  `go test` üç işletim sisteminde (Windows'ta MinGW-w64).
- [x] M6.1'in muhafızları Go'yu da kapsıyor (cgo önsözü, `unwrapped.txt`).
- [x] Açık soru: kütüphanenin dağıtımı.

### M6.4: JavaScript/TypeScript, eklenti

- [x] İlk PR ölçüm: B21 (aşağıda) C, Python ve Go'da; Node-API eklentisi
  ile `koffi` arasında çağrı maliyeti. Karar 5 bununla kesinleşiyor.
- [x] `bindings/node`: Node-API eklentisi (C), `erk.h`'den üretilen
  sabitler, TypeScript tipleri, `NodeId` taşıyan elemanlar, `napi_ref`
  ile callback'ler, `destroy`, `ErkError`.
- [x] `app.run()` pompayla (karar 6). Boştaki CPU, tıklamadan callback'e
  gecikme ve `setTimeout` gecikmesi ölçülüp yayımlanıyor; ölçütler
  tutuyor (boştaki CPU medyanda; nedeni M6.4'ün yürütme notlarında).
- [x] Testler `node --test` ve `bun test` ile aynı dosyalardan; eklentinin
  C'si `-Werror` ve Linux'ta AddressSanitizer altında.
- [x] p1-embedded §3.3'ün açık soruları cevaplarıyla kapanıyor.

### M6.5: JavaScript/TypeScript, paketler

- [x] npm'de platform başına isteğe bağlı bağımlılıklar (Windows x64,
  Linux x64): ana paket ve iki platform paketi. CI'da `npm pack` çıktısı
  temiz bir dizine `npm install` ve `bun add` ile kuruluyor.
- [x] Sayaç ve TodoMVC TypeScript ile, Node ve Bun'da; `tsc --noEmit`
  örneklere karşı CI'da; TodoMVC'nin ekransız karesi altın görüntüye eşit.
- [x] Silinmiş bir düğüme dokunan kod `ErkError` (`code: "STALE_NODE"`)
  alıyor, süreç ayakta (iki çalışma zamanında test).

### M6.6: Kabul

- [x] Bellek: Python örneğinin penceresi M1.0'ın yöntemiyle (ilk kareden 3
  sn sonra özel bellek, çalışma kümesi, tepe). Yorumlayıcının payı, Erk'i
  yüklemeden aynı süreçle ayrı ölçülüyor. Go, Node ve Bun da aynı
  yöntemle ölçülüp yayımlanıyor; çıta değil, bilgi.
- [x] B21 bütün dillerde yayımlı.
- [x] README'nin "Host languages" satırları, `roadmap.md`'de M6 "Bitti".

### Ölçüm: B21

**B21** M5.14'in B20'sinden sonra gelir: 10 bin kartlık sayfayı (B1'in
sayfası) host dilinden kurmak. Ölçülen iki şey var:

- tek tek çağrıyla (`erk_node_create`, `erk_node_append`, `erk_node_set_attr`);
- toplu `erk_apply` ile.

Diller C, Python, Go, Node.js ve Bun. Her dilde medyan ve p95, aynı
makinede, aynı oturumda (M5.14'ün yöntemi). Çıta konmaz; sayı ölçümden
gelir ve bağlama kararlarının (karar 5) dayanağıdır.

### M6 kabulü

- [x] `pip install erk-engine` Windows ve Linux'ta çalışıyor; README'deki Python
  örneği bir pencere açıp bir tıklamaya yanıt veriyor (test; pencereyle
  elle).
- [x] Aynı örnek Go ile çalışıyor.
- [x] Sayaç ve TodoMVC TypeScript ile Node.js'te ve Bun'da çalışıyor
  (`npm install`, `bun add`; Windows ve Linux).
- [x] Silinmiş bir düğüme dokunan kod dilin hatasını alıyor, süreç
  çökmüyor (her dilde test).
- [x] Erk'in hiçbir derlemesinde JS motoru yok (`check-no-js-engine.sh`).
- [x] Python örneğinin belleği yayımlı, yorumlayıcının payı ayrı.

---

## Yürütme Notları

### Plan

| Konu | Not |
|---|---|
| Yol haritasından sapmalar | Python wheel'leri maturin'le değil, önceden derlenmiş kütüphaneden (karar 2); yol haritasının satırı bu PR'da düzeltildi. Pencereyi pompalamak (M6.0) yol haritasında yoktu; p1-embedded §3.3'ün açık soru 2'sinin cevabı |
| p1-embedded §3.3'ün açık soruları | 1: Node-API eklentisi (karar 5), M6.4'ün ölçümüyle kesinleşir. 2: pompalanan pencere (karar 6). 3: paket adı ve dağıtım açık soru, M6.2 ve M6.5'te |
| İnceleme raporları | Planın yazıldığı gün `docs/reviews/`'ta izlenmeyen rapor yoktu |

### M6.0

| Konu | Not |
|---|---|
| Kapatma | Plan yalnızca pompayı söylüyordu. Ama pencereyi host'un kapatmasının hiçbir yolu yoktu, yalnızca kullanıcı kapatabiliyordu. Böyle olunca pompanın kapanışta `running` 0 vermesi sınanamazdı; Python'un Ctrl+C'si de (karar 6) pencereyi kapatamazdı. `erk_app_close` (`Context::close`) eklendi: pencere turun sonunda kapanır, `erk_app_run` da döner. Callback içinden de çağrılabilir; ekransız uygulamada bir şey yapmaz |
| Ekransız pompa | Plan `ERK_ERR_INVALID_ARGUMENT` diyordu; `ERK_ERR_PLATFORM` oldu. `erk_app_run` ekransız uygulamada zaten bunu veriyor; iki giriş aynı cevabı verir |
| Bir süreç, bir pencere | winit süreçte tek olay döngüsüne izin veriyor ve onu ana iş parçacığında istiyor. Bu yüzden test, test harness'ının iş parçacıklarında değil, kendi ikilisinde (`harness = false`) koşuyor. Panik ikinci bir süreçte: aynı ikili, `--panicking` ile. Pompalanan pencere kapandıktan sonra `run` da reddediliyor; döngü pompanındı |
| Pencerenin turlar arası durumu | Döngünün işleyicisi uygulamayı ödünç alıyordu. Pencerenin kalıcı durumu ayrı bir yapıya (`Session`) taşındı: `run`'da yığında durur, pompada olay döngüsüyle birlikte uygulamada (`Pumped`). Kapanınca raster durur, pencere bırakılır |
| Mutasyonlar | Altısı da yakalandı: kapatma yok sayılınca ("still open"); başka iş parçacığından uyandırma silinince (sınırsız tur, 60 sn'lik bekçi); pompa süreyi yok sayınca (`None`); panik yutulunca; `erk_app_close` döngü çağrısı sayılınca (callback içinde `REENTRANT`); `erk_app_pump` belge çağrısı sayılınca. Süre mutasyonu ilk testten sağ çıktı: yeni açılan pencere hâlâ olay aldığı için tek bir 100 ms'lik tur zaten dönüyordu. Test art arda yirmi tura çıkarıldı: son turlara olay gelmiyor ve sınırsız bekleyen tur bekçiye kalıyor |
| Linux'ta ilk CI koşusu | Pencere testi Xvfb altında pencereyi açamadan düştü: winit X11 penceresinin klavyesi için `libxkbcommon-x11.so`'yu çalışırken yüklüyor ve runner'da yok (masaüstü dağıtımlarında var). CI'ın kurduğu paketlere `libxkbcommon-x11-0` eklendi. Bu, Linux'ta Erk penceresi açan her host'un çalışma zamanı bağımlılığı; M6.2'nin wheel'i ve README'nin Linux gereksinimleri yazar |
| Linux'ta ikinci CI koşusu | Pencere açıldı, tıklama geldi, test yine düştü: tıklamanın callback'i pencereyi kapatıyor, o tıklamayı işleyen tur zaten "kapandı" diyor. Testin döngüsü ise tıklamanın gelip gelmediğine bakmadan önce "açık" bekliyordu. Hata testteydi; Windows'ta kapatma gönderilen işten geldiği için bu yol yerelde hiç koşmamıştı. Test artık pencere kapanana kadar pompalıyor, sonra Linux'ta kapatanın tıklama olduğunu denetliyor |
| Windows'ta ilk CI koşusu | Pencere testi geçti. `hello.c` derlenmedi: Windows'un C çalışma zamanı `getenv`'i "güvensiz" diye eskimiş sayıyor ve `-Werror` bunu hataya çeviriyor. Pencereli koşu ortam değişkeniyle değil argümanla seçiliyor (`hello --window`) |
| AddressSanitizer | `hello.c`'nin pencereli koşusunda sızıntı denetimi kapalı (`detect_leaks=0`): sızıntıları başsız koşu denetliyor. Pencereli koşu platformun X kütüphanelerini yüklüyor; onların çıkıştaki ayırımları Erk'in değil. Bellek hataları yine yakalanıyor |
| Kapanıştan sonra bekleyen döngü (Windows, 2026-12-24) | Go'nun `run_returns_when_closed` ve `a_panic_comes_out_of_run` durumları Windows runner'ında ara sıra askıda kaldı (CI koşuları 50508436228, 51576909930, 51590013936): `erk_app_run` 90 s içinde dönmedi. Şüphelenilen DXGI kilitlenmesi (raster'ın join'i) değildi. WARP yerelde zorlandı (`force_fallback_adapter`), kapatma GPU başladıktan sonraya kaydırıldı ve döngüye zaman damgalı izler kondu: 10 koşudan 2-3'ü askıda kaldı. Hepsinde iz `about_to_wait`'teki `event_loop.exit()`'te bitti, `run_app` hiç dönmedi; geçen koşularda bile `run` kapatmadan 2-5 s sonra, ancak bir sonraki pencere mesajıyla döndü. Neden winit'te (0.30.13, Windows `wait_for_messages`): `about_to_wait` beklemeden önce çağrılır, ardından döngü çıkış bayrağına bakmadan orada konan kontrol akışıyla bekler. Erk `exit()`'ten hemen sonra `ControlFlow::Wait` koyuyordu, yani boştaki bir pencere bir sonraki mesajı bekliyordu, o mesaj da hiç gelmeyebiliyordu. Başka bir iş parçacığından gönderilen işin uyandırması o işi çalıştıran turdan önce tüketildiği için kapanışı yalnızca o mesaj bitirebilirdi. Callback'ten `close` da (bir "Çık" düğmesi) aynı yoldan gider; bu test hatası değil, Windows'ta `run` kullanan her host'un hatasıydı. Python'un `run`'ı `pump(TURN)` ile sınırlı turlar atıyor, Rust'ın testi de yalnızca pompalıyor: winit'in `pump_events`'i beklemeden önce çıkışa bakıyor, bu yüzden yalnızca Go bu yoldan geçiyordu. Düzeltme: döngüye çıkış söylenmişse (kapatma ya da turda panik, `event_loop.exiting()`) kontrol akışı `Poll` oluyor (`control_flow`). Test: `crates/erk/tests/window.rs`'in iki yeni alt süreci, `--run-closed` ve `--run-panicked`. Pencere 2 s boşta kalır, başka bir iş parçacığından gelen iş onu kapatır ya da panikletir, 5 s sonra bir iş daha gelir; `run` işten sonraki 1 s içinde dönmeli. Düzeltme olmadan ikisi de 4/4 kez 5.00 s'de düştü, düzeltmeyle geçiyor. Mutasyon olarak `exiting()` yerine yalnızca `closing()`'e bakan düzeltme denendi; panik durumu 5.00 s'de düştü. Düzeltilmiş kütüphaneyle Go'nun iki durumu WARP'ta, kapatma GPU'dan sonra gelecek şekilde 20/20 geçti; süre de 10-24 s'den sabit ~8 s'ye indi |

### M6.1

| Konu | Not |
|---|---|
| `cdef` derleme anında | `erk.h`'yi cffi'ye çalışırken vermek içe aktarmayı 561 ms uzatıyordu (bu makinede, ayrıştırma ve yükleme). cffi'nin out-of-line ABI kipi kullanıldı: `build_ffi.py` başlığı bir kez ayrıştırıp düz bir Python modülü (`erk/_erk_cffi.py`) yazıyor. Derleyici yine gerekmiyor; çalışırken pycparser da gerekmiyor. Başlıktan yalnızca önişlemci satırları ve C++ koruması atılıyor, tamsayı `#define`'lar sabit olarak kalıyor; bilinmeyen bir önişlemci satırı üretimi düşürüyor. Üretilen modül ve kopyalanan başlık depoda değil (`.gitignore`); wheel'de (M6.2) bulunacaklar |
| Kütüphane tam yoluyla | `ffi.dlopen` paketin kendi dizinindeki kütüphaneyi tam yoluyla açıyor (`LIBRARY`); arama yolundaki başka bir kopya kazanamaz. Göreli yolu Windows'ta açamadı (`error 0x57`) |
| İstisnanın geri atılması | Plan "`tick` ve `run` dönünce" diyordu. Ekransız uygulamada tıklama `erk_app_input`'un içinde dağıtılıyor; istisnayı sonraki `tick`'e saklamak onu yanlış satırda gösterirdi. İstisna, callback'i çalıştıran Erk çağrısı dönünce atılıyor: `tick`, `pump`, `run`, `input` ve callback çalıştıran öbürleri. Callback'in içindeki iç içe bir çağrıda olursa o çağrıdan atılıyor. Aynı çağrıda birden çok istisna olursa ilki atılıyor, kalanların sayısı istisnaya not olarak ekleniyor (`add_note`); Rust'ın `resume_unwind`'i de ilk paniği sürdürüyor |
| `ErkStr` değerle | cffi'nin ABI kipi yapıyı değerle geçirmeyi libffi'yle yapıyor: hem çağrılarda hem C'nin çağırdığı callback'lerde (`ErkResourceFn`'in `url`'si, `ErkLogFn`, pano yazma). Bu makinede test edildi, CI üç işletim sisteminde sınıyor. Go'da purego'yu reddettiren sorun (karar 4) cffi'de yok |
| Kapsam muhafızının yazımı | Muhafız bağlamanın paketinde `lib.erk_ad` yazımını arıyor. İlk sürümde yardımcılar C işlevini adıyla alıyordu (`getattr(lib, "erk_query")`), muhafız bunu göremezdi. Yardımcılar artık işlevin kendisini alıyor; hata iletisindeki ad, yüklemede kurulan bir tablodan geliyor (ABI kipinde cffi işlevlerinin adı yok). `getattr` yazımı da muhafızı düşürüyor (ihlallerden biri) |
| `cargo tree --invert` | `cargo tree -p erk --invert` hiçbir bağımlı göstermiyor: tersine çevrilecek paket `--invert`'in argümanı. Böyle yazılmış bir muhafız her ihlali geçirirdi. Muhafız `--workspace --invert erk` kullanıyor ve çıktının ilk satırının `erk` olduğunu denetliyor. `fuzz` crate'i `erk`'e bilerek bağımlı (mutasyon yorumlayıcısı) ve workspace'te değil; muhafızın kapsamı workspace |
| Kasıtlı ihlaller | 25'i de kendi iletisiyle yakalandı. (a) `erk-wpt`'e `erk`: normal, derleme, yalnızca Windows'ta, isteğe bağlı (özellik arkasında), yeniden adlandırılmış; geliştirici bağımlılığı bilerek geçiyor. (b) `Cargo.toml`, başka dizinde küçük harfle `cargo.toml`, `build.rs`, paketin içinde `.rs`, `[tool.maturin]`, `setuptools-rust`, tırnaklı bir proje başlığı, açılı ayraçlı `../` yolu, cgo önsözünde ikinci başlık, boşluklu yönerge, `bindings/`'in hiç olmaması. Cgo önsözündeki `#include`'lar yorum satırında durduğu için ilk desen onları görmüyordu; desen genişletildi. (c) sarılmayan işlev, `getattr` ile sarılan, yalnızca testlerde çağrılan, listede olup sarılan, listede olup başlıkta olmayan, gerekçesiz satır, başlıkta olmayan bir çağrı, listenin hiç olmaması. Her ihlal geri alınınca üç muhafız temiz |
| Mutasyonlar | 26'sı da yakalandı: başlığın ya da kütüphanenin ABI'si denetlenmeyince; saklanan istisna hiç atılmayınca ya da hiç saklanmayınca; `destroy` girdiyi tablodan çıkarmayınca; başarısız aboneliğin anahtarı kalınca; gönderilen iş `destroy`'suz gidince; metin ve `query_all` tamponu büyütülmeyince; metnin uzunluğu bayt yerine karakterle verilince; olayın `target`'ı ile `current_target`'ı yer değiştirince; uygulamanın yapılandırma callback'leri onunla gitmeyince (bu mutasyon için kaynak testine tablo denetimi eklendi); `failed_at` söylenmeyince; `checked` tamsayı dönünce; eski düğüm düz `ErkError` olunca; iletide durumun adı olmayınca; pano okuma ya da yazma yok sayılınca; kaynağın URL'si ya da log iletisi geçmeyince; sabitler dışa açılmayınca; kare yarım kopyalanınca; kutunun kenarları düşünce; özniteliğin adı ile değeri yer değiştirince; erişilebilirlik düğümünün adı düşünce; ekransız pompa reddedilmeyince |
| Sınanmayanlar | Testlerin göremediği üç şey var. (1) `erk_string_free`'nin çağrılmaması bir sızıntıdır, Python'dan görünmez; C'de `hello.c` AddressSanitizer altında bunu denetliyor. (2) Panodan okunan metnin bir sonraki okumaya kadar yaşaması (`entry.keep`): erken bırakılan bellek çoğu zaman yine okunabildiği için bir test bunu güvenilir biçimde yakalayamaz. (3) `app_pump`'ın süre çevirisi: pencere gerektiriyor; M6.2'nin `App.run()`'ı pencere testiyle gelir |
| Python sürümü | CI bağlamayı desteklenen en eski sürümle, Python 3.11 ile sınıyor (`actions/setup-python`). Kurulum, Stylo'nun derleme betiği imajın kendi Python'unu kullansın diye derleme ve testlerden sonra. Yerelde 3.14 ile koştu |
| Bağımlılıklar | Bağlamanın tek bağımlılığı cffi (MIT-0); onun getirdiği pycparser (BSD-3-Clause) yalnızca `build_ffi.py`'de kullanılıyor. Testleri pytest (MIT) koşuyor. Sürümleri `requirements-test.txt`'te sabit |
| Windows'ta faulthandler | Bu makinede pytest'in faulthandler'ı `erk_app_create` sırasında "access violation" bildirdi; testler yine geçti. İstisnanın adresi, güvenlik yazılımının süreçlere enjekte ettiği bir DLL'e (`TmUmEvt64.dll`) çıktı; istisnayı o DLL kendisi yakalıyor. Erk'in değil; CI'da yok |

### M6.2

| Konu | Not |
|---|---|
| Paket adı | `erk` PyPI'de başka bir projenin (2026-12-16'da 0.9.11). Paketin adı açık sorudaki yedek: `erk-engine`; içe aktarılan modül yine `erk` (`pillow` ve `PIL` gibi). Kabuldeki `pip install erk` satırları `pip install erk-engine` oldu. Ad kayıtta alınmadı |
| Derleme arka ucu | Karar 2 "düz bir Python derleme arka ucu" diyordu, hangisi olacağını M6.2'ye bırakıyordu. Paketin kendi arka ucu oldu (`backend/erk_wheel.py`, PEP 517, yalnızca standart kütüphane). Reddedilenler: hatchling ve setuptools. İkisi de saf Python'u varsayıyor; `py3-none-<platform>` etiketi ve paketin içindeki ikili için bir kanca ya da seçenek ister. Bu, derlemeye yeni bir bağımlılık getirirdi; tek işi zaten sahnelenmiş dosyaları zip'lemek olan bir iş için. Arka uç sahnelenmemiş paketi (kütüphanesiz, üretilmiş modülsüz, lisanssız ya da iki kütüphaneli) reddediyor. Aynı dosyalar aynı wheel'i veriyor (sabit zaman damgası). Kaynak dağıtımı yok: kütüphane Rust workspace'inden derleniyor |
| glibc tabanı | Linux kütüphanesi `manylinux_2_28` kapsayıcısında derleniyor; `auditwheel repair` wheel'e o etiketi, kütüphanenin glibc sembollerini denetleyerek veriyor. Daha yeni bir sembol gerekirse düşüyor. Başka bir paylaşımlı kütüphane gerekirse auditwheel onu wheel'e aşılar; betik bu durumda da düşüyor, çünkü gözden geçirilmemiş bir bağımlılık olurdu. Reddedilen: runner'ın glibc'si (2.39). Orada bağlanan bir kütüphane yeni sembol sürümleri ister (örneğin glibc 2.34'te libc'ye taşınan pthread işlevleri) ve wheel daha dar etiketlenirdi. 2.28: RHEL 8, Debian 10 ve sonrası. Kütüphanenin Linux bağımlılıkları zaten çalışırken yükleniyor (fontconfig, X11, Wayland, xkbcommon): kapsayıcıda geliştirme paketi gerekmedi |
| Ctrl+C | `App.run()` en çok 100 ms'lik turlarla pompalıyor (`TURN`); Python sinyali turlar arasında işliyor. Ctrl+C pencereyi kapatıyor, pencere kapanana kadar pompalanıyor ve `run` normal dönüyor: `KeyboardInterrupt` yeniden atılmıyor. Gerekçe: pencerenin kapat düğmesiyle aynı son; `run`'dan sonraki temizlik kodu çalışır. Bir callback'in içinde gelen Ctrl+C, callback'in istisnası gibi pompadan çıkıyor; yol aynı |
| Pencere testleri | Her biri ayrı bir süreçte (`window_cases.py`): winit süreçte tek olay döngüsüne izin veriyor. Sınadıkları: `run` başka iş parçacığının gönderdiği kapatmayla dönüyor; SIGINT pencereyi kapatıyor; 0,2 sn'lik beş boş tur yaklaşık bir saniye sürüyor ve sınırsız tur gönderilen işle uyanıyor; callback'in istisnası `run`'dan çıkıyor. Böylece M6.1'in sınanmayan (3) maddesi, pompanın süre çevirisi kapandı. CI'da Linux'ta Xvfb altında, Windows'ta runner'ın masaüstünde koşuyor. CI'da ve bu iki sistemde `ERK_WINDOW_TESTS` yoksa test atlanmıyor, düşüyor. CI'da Xvfb'de iki şey öğrenildi: pencerenin açılış olayları sabit bir saniyeden uzun sürüyor (senaryolar artık üç tur üst üste tam süresini bekleyene kadar duruluyor), ve durulmuş pencereye de olay patlamaları geliyor (beş tur 0,2 sn'lik tur bir kez 0,8 ms'de bitti). Turun beklediği bu yüzden tek tek süreyle değil, 1,5 sn'deki tur sayısıyla (<300) denetleniyor: beklemeyen bir tur on binlerce kez döner. Saniyeyi mikrosaniye olarak geçen ve sınırsızı sıfır yapan iki mutasyon bunu sınıyor |
| TodoMVC'nin pikselleri | Rust örneğinin sayfası Python örneğine kopyalandı; sahneleme betiği Rust'ın altın görüntüsünü testlere kopyalıyor. Rust'ın sayfası değişirse Python'un testi düşer; bilerek, iki örnek aynı kalmalı. Kare premultiplied, PNG düz renkli (Rust'ın `to_png`'si). İlk sürüm alfanın her yerde 255 olduğunu varsaydı ve düştü: gölgenin kenarında 32 piksel 254. Test artık vello_common'ın `take_unpremultiplied`'ını birebir yapıyor (f32 aritmetiği, her adım f32'ye yuvarlanarak) ve kare altın görüntüye bayt bayt eşit. PNG'yi standart kütüphaneyle okuyan küçük bir okuyucu testlerde (`png_reader.py`); kâhinin kendisi de mutasyonla denendi |
| README örneği | Örnek paketin README'sinde (PyPI'de görünen sayfa). Test, README'deki ilk Python bloğunun `examples/hello.py`'ye birebir eşit olduğunu denetliyor; ekransız test aynı dosyanın `mount`'unu tıklıyor. Kök README'nin "Host languages" satırları M6.6'da. Linux gereksinimi (`libxkbcommon-x11`, M6.0'ın notu) README'de |
| Wheel'in sınanması | `build-python-wheel.sh`: sahneleme, wheel, Linux'ta auditwheel, sonra yeni bir sanal ortama kurulum. Testler paketin kopyası olmayan bir dizinden, kurulu pakete karşı koşuyor; betik `erk`'in `site-packages`'tan geldiğini denetliyor. Pencere senaryoları (ekran yok) ve arka ucun testleri (kaynak ağacı gerekir) burada değil, rust-checks'te. Wheel'ler CI çıktısı olarak saklanıyor; Windows'ta yerelde de baştan sona koştu (yayın DLL'iyle wheel 9,9 MB). CI'ın ilk koşusunda iki wheel de temiz ortamda 61 testi geçti; wheel'ler 9,5 MB (Windows) ve 13 MB (Linux). auditwheel'in onardığı Linux wheel'i zip girdilerine onarım zamanını yazıyor: arka ucun aynı dosyalardan aynı wheel'i vermesi Linux'ta auditwheel'den önceki wheel için geçerli |
| Boyut bütçesi | `size-budget.txt` adlı satırlara geçti (`erk`, `erk_ffi.dll`, `liberk_ffi.so`); betik ada göre okuyor, aynı adın ikinci satırını reddediyor. Kasıtlı ihlaller (17): bütçe aşımı; bütçesiz ad; eksik dosya; depoda olmayan taban commit (önceden "taban yok" sayılırdı, artık düşürüyor); aynı adın iki satırı; daha uzun bir ad (`erkx`); yorumdaki satır; sayı olmayan bütçe; gerekçesiz, eski gerekçeli ve boş gerekçeli yükseltme; başka bir adın yükseltmesi; bütçe dosyasının olmaması. Yeni gerekçeli yükseltme ve düşürme geçiyor. Bu PR'ın tabanı eski biçimde olduğu için `erk`'in yükseltmesi bu PR'da denetlenemez; satır değişmedi (42234570). Kütüphanelerin bütçesi CI'ın ilk koşusundaki ölçümün %110'u: `erk_ffi.dll` 25.277.952 bayt (bütçe 27.805.747), `liberk_ffi.so` 39.197.392 bayt (bütçe 43.117.131). Linux kütüphanesi Windows'takinden büyük; ikili `erk`'ün Linux'taki boyutuyla aynı sırada (AccessKit'in AT-SPI bağdaştırıcısı, M5.11). İlk koşuda bütçe adımları bilerek kırmızıydı: ölçüm o koşudan geldi |
| Kütüphanenin boşaltılması | Pencere senaryoları bu makinede aralıklı olarak (kabaca 12 koşuda 1) "ok" yazdıktan sonra, çıkışta access violation ile düştü. `os._exit` ile çıkınca hiç düşmedi; çöküş yorumlayıcının kapanışındaydı. cffi, kütüphanenin nesnesi toplanınca onu boşaltıyor (`FreeLibrary`, `dlclose`), en geç yorumlayıcının çıkışında. Erk'in iş parçacıkları (Stylo'nun havuzu, raster) ise uygulamadan uzun yaşıyor ve kütüphanenin kodunu koşuyor. Kanıt: kütüphaneyi açıkça kapatmak 6 koşunun 6'sında çökertti, sabitlemek 24'ünde de çökertmedi. Bağlama kütüphaneyi süreç bitene kadar yüklü tutuyor: Windows'ta `GetModuleHandleExW`'nin sabitleme bayrağı, POSIX'te `RTLD_NODELETE`. Test, ayrı bir süreçte kütüphaneyi kapatıp hâlâ yüklü olduğunu denetliyor. Aynısı kütüphaneyi `dlclose` eden her C host'u için geçerli. `erk.h`'nin ve p1-contract'ın "kütüphane boşaltılmaz" demesi açık iş |
| Lisans bildirimleri | Wheel Erk'in iki lisansını taşıyor. Kütüphanenin içindeki bağımlılıkların bildirimleri (Stylo'nun MPL-2.0'ı, gömülü fontların OFL-1.1'i ve atıf isteyen öbürleri) henüz hiçbir dağıtımda yok. Wheel'ler bugün yalnızca CI çıktısı; kayda yayımlamadan önce gelmeli (M8, dağıtım) |
| Bağımlılıklar | Yeni bağımlılık yok. Arka uç yalnızca standart kütüphaneyi kullanıyor. auditwheel (MIT) yalnızca CI'da, manylinux kapsayıcısının içinde |
| Mutasyonlar | 56'sı da yakalandı (pencere senaryoları dahil, bu makinede). İlk koşuda üçü yaşadı ve testler güçlendirildi. (1) `run`'ın turu sınırsız (`TURN = None`): Ctrl+C senaryosu bunu yalnızca pencereye başıboş bir olay gelmediğinde görebiliyor; Windows'ta durulmuş pencereye de bazen 2 sn içinde olay geldi ve mutasyon yaşadı. Artık bir test `run`'ı sahte bir `pump`'la koşturup istediği her turun sınırlı, sıfırdan uzun ve en çok 0,5 sn olduğunu denetliyor; senaryo da sinyalden `run`'ın dönüşüne 2 sn sınır koyuyor. (2) Boşluğun karakter olarak gönderilmesi: alana yazarken iki yol aynı sonucu veriyor, ama odaktaki onay kutusu yalnızca Space tuşuyla değişiyor; bunun için yeni test. (3) Wheel'e derleme zamanının damgası: iki derleme aynı saniyede olunca wheel aynıydı; test artık her girdinin sabit tarihi taşıdığını denetliyor. Öbürleri: Ctrl+C'nin yakalanmaması ya da pencereyi kapatmaması; turun beklememesi; gönderilen işin çalışmaması; iki uygulamanın elemanlarının eşit sayılması; `query`'nin hiç `None` vermemesi; metin, değer ve `checked`; olmayan öznitelik ve stil özelliğinin boş dize olması; öznitelik adları yerine değerler; `discard`'ın eklemesi; `toggle`'ın `on`'u yok sayması; tekrarlanan sınıflar; transaction'ın istisnada açık kalması ya da hiç açılmaması; hedef ile `current_target`'ın yer değiştirmesi; capture'ın yok sayılması; `prevent_default`, `stop_propagation` ve `off`'un bir şey yapmaması; `destroy`'un tutamağı unutmaması; `with`'in yok etmemesi; kaynak isteğinin alanlarının yer değiştirmesi; tamamlanan isteğin başarısız sayılması; düğmesiz tıklama; `next_tick`'in 0 vermesi; düğüm olmayanın `tag`'inin hata vermesi; son çocuğun düşmesi; `insert_before(..., None)`; gömülü fontların yok sayılması; tuş sabitlerinin dışa açılmaması; kütüphanenin sabitlenmemesi; arka uçta her platform etiketi, özetsiz RECORD, çalıştırılamaz kütüphane, iki kütüphane, sahnelenmemiş paket, saf Python sayılan wheel, bağımlılıksız METADATA; örneklerde `hello`'nun saymaması ve TodoMVC'nin dört ayrı hatası; kâhinde PNG'nin Paeth süzgeci ve premultiply dönüşümünün atlanması. Sabitlemenin POSIX dalı (`RTLD_NODELETE`) bu makinede mutasyonla denenemedi; testi Linux ve macOS CI'ında koşuyor |

### M6.3

| Konu | Not |
|---|---|
| Kütüphanenin dağıtımı | Açık sorunun cevabı: paylaşımlı kütüphane, yanında `erk.h` ve `erk.pc`. Kullanıcı `PKG_CONFIG_PATH`'i arşivin dizinine verir, `CGO_CFLAGS` ve `CGO_LDFLAGS`'i `pkg-config`'ten alır (ya da `-I`/`-L` elle). Linux ve macOS'ta `erk.pc` kütüphanenin dizinini programa rpath olarak yazar; Windows'ta DLL programın yanında ya da `PATH`'te olmalı. Arşivin düzeni `stage-go-binding.sh`'de: CI bağlamayı tam bu düzenle sınıyor. Statik bağlamanın ölçümü: (1) Windows'ta MSVC'nin `staticlib`'i (`erk_ffi.lib`, yayın derlemesi 147 MB; DLL 25 MB) MinGW'yle bağlanamıyor. ld nesneleri okuyor, `--print native-static-libs`'in verdiği on bir sistem kütüphanesi ve winit'in örtük istediği `imm32`, `dwmapi` eklenince geriye MSVC çalışma zamanının iki sembolü kalıyor (`__chkstk`, C++'ın `type_info` vtable'ı). Yani statik bağlama Windows'ta ayrı bir `x86_64-pc-windows-gnu` derlemesi demek: CI'da Windows'un yayın derlemesi bugün 463 sn (`wheel-windows`), ikinci bir hedefin önbelleği de ayrı. (2) Kurulum: paylaşımlı yolda kullanıcı arşivi açar ve `pkg-config` iki bayrağı verir. Statik yolda `CGO_LDFLAGS` her platformda farklı bir sistem kütüphanesi listesi ister (Windows'ta en az 13), arşiv de platform başına 147 MB'lık bir `.a` taşır ve her `go build` onu bağlar. (3) Statiğin kazancı tek ikili: programın yanında DLL taşınmaz. Bu kazanç dağıtımın (M8) işi; bir uygulama DLL'i yanına koyarak da tek dizinle gelir. Reddedildi; tek ikili istenirse M8'de `windows-gnu` derlemesiyle yeniden ele alınır |
| MinGW ve DLL | Windows'ta cgo gcc ister: MinGW-w64 (bu makinede WinLibs 16.2, CI'da runner'ın kendi MinGW'si). MinGW'nin ld'si `erk_ffi.dll`'i doğrudan bağlıyor; MSVC'nin içe aktarma kütüphanesi (`erk_ffi.dll.lib`) gerekmedi. WinLibs `pkgconf` da getiriyor: `erk.pc` yolu Windows'ta da çalışıyor. CI'da Windows imajında `pkg-config` olmadığı için orada bayraklar `erk.pc`'nin verdiğiyle aynı, elle |
| UI iş parçacığı | Paketin `init`'i `runtime.LockOSThread()` çağırıyor: Go'nun `init`'i ana goroutine'de koşar, `main`'de yaratılan uygulama ana iş parçacığında kalır (winit'in istediği). Başka goroutine'de yaratan kendisi kilitler. `go test` testleri ana goroutine'de koşturmuyor: her test kendi iş parçacığını kilitliyor; pencere senaryoları `TestMain`'den, test ikilisini bir ortam değişkeniyle yeniden çalıştırarak ana goroutine'de koşuyor (winit süreçte tek olay döngüsüne de izin veriyor) |
| Callback'ler | Erk Go işaretçisi tutmuyor: `user_data` bir `cgo.Handle`, `destroy` trampolini onu siliyor. `CallbackCount()` canlı tutamakları sayıyor; testler aboneliğin iptali, düğümün silinmesi, belgenin değişmesi, uygulamanın yok edilmesi (gönderilen iş ve pano dahil) ve 10 bin abonelik için sayının geri döndüğünü denetliyor. Başarısız bir çağrı tutamağı almıyor, bağlama geri alıyor. Trampolinler `//export` ile ayrı dosyada (`callbacks.go`): dışa açan dosyanın önsözü yalnızca bildirim içerebilir; işlev işaretçileri `erk.go`'nun önsözünde `extern` bildirimlerden alınıyor. Önsözün C yardımcıları `bridge_` önekli: `erk_` önekli olsalar kapsam muhafızı onları `erk.h`'de olmayan işlev sayardı (sayıyordu, ilk koşu) |
| Panik | Callback'in paniği C'ye geçmiyor: trampolin onu yakalayıp uygulamada saklıyor, C çağrısı dönünce `check` ilkini yeniden atıyor (Python'un istisnası gibi). Olay öbür aboneliklere yine ulaşıyor. `Run`'ın içinde saklanan panik pencereyi de kapatıyor, yoksa `Run` dönmez ve panik hiç çıkmazdı. Pencere senaryosu ilk sürümde `Run`'dan sonra pompalayıp boşaltmaya çalıştı ve `ErrPlatform` aldı: süreçteki tek olay döngüsü `Run`'ındı; senaryo artık yalnızca paniğin `Run`'dan çıktığını denetliyor |
| Hatalar | `*erk.Error` C işlevinin adını ve durumu taşıyor; `errors.Is(err, erk.ErrStaleNode)` durum sabitleriyle eşleşiyor (`Status` bir `error`). Toplu değişikliğin durduğu yer `FailedAt`'te. ABI'si başka bir kütüphane `init`'te bulunuyor ve `NewApp` `*AbiMismatchError` veriyor; başka hiçbir çağrı yapılmıyor |
| Sabitler | `constants.go` `erk.h`'den üretiliyor (`internal/constgen`, `go generate`); test aynı üreteci derlendiği `erk.h`'ye (`CGO_CFLAGS`'in `-I`'ı) karşı koşturup dosyayla karşılaştırıyor. Elle değişen ya da eskiyen bir sabit testi kırar. Go'nun alışkanlığıyla ön ek yok (`EventClick`, `KeyEnter`); durum kodları dışa açık değil, `ErrXxx` olarak `Status` tipinde |
| TodoMVC'nin pikselleri | Rust örneğinin sayfası Go örneğine birebir kopyalandı (Python'daki gibi); sahneleme betiği altın görüntüyü `testdata/`'ya koyuyor. PNG `image/png` ile `*image.NRGBA` olarak çözülüyor; kare vello_common'ın `take_unpremultiplied`'ını yapan bir işlevden geçip altın görüntüyle bayt bayt eşit. Go float32 aritmetiğinde çarpma ve toplamayı birleştirebilir (FMA); spesifikasyon açık `float32(...)` dönüşümünü yuvarlama sayıyor, işlev her adımı böyle yazıyor |
| README örneği | `bindings/go/README.md`'nin ilk Go bloğu `examples/hello/main.go`'ya birebir eşit (test). Ekransız test aynı paketin `mount`'unu tıklıyor |
| Muhafızlar | `check-binding-coverage.sh` Go paketinin kendi dosyalarındaki (`bindings/go/*.go`, testler hariç) `C.erk_…` çağrılarını sayıyor; `bindings/go/unwrapped.txt` boş (72 işlevin hepsi sarılı). `check-bindings-no-rust.sh` cgo önsözünü zaten tarıyordu. Kasıtlı ihlaller (10), hepsi yakalandı: ne sarılı ne listede bir işlev; listede olup çağrılan; listede olup `erk.h`'de olmayan; gerekçesiz satır; `erk.h`'de olmayan bir işlevin çağrısı; `unwrapped.txt`'in olmaması; önsözde yolla `erk.h`; blok önsözde başka bir başlık; açılı ayraçlı bir Erk başlığı; `bindings/go` altında bir `.rs`. Geri alınınca ikisi de geçiyor |
| CI | `rust-checks`'te üç işletim sisteminde: `setup-go` (sürüm `go.mod`'dan), sahneleme, `gofmt -l`, `go vet`, `go test`. Pencere senaryoları Linux'ta Xvfb altında, Windows'ta masaüstünde; CI'da bu iki sistemde `ERK_WINDOW_TESTS` yoksa test düşüyor |
| Bağımlılıklar | Yeni bağımlılık yok: paket yalnızca Go'nun standart kütüphanesini kullanıyor, `go.sum` yok |
| Mutasyonlar | 33 mutasyondan 32'si yakalandı (pencere senaryoları dahil, bu makinede), biri eşdeğer: kaynağın son baytını kesmek yalnızca PNG'nin IEND parçasının CRC'sini bozuyor ve çözücü ona bakmıyor; yerine PNG'nin yarısını kesen mutasyon yakalandı. Sabit mutasyonu ilk koşuda gofmt'un hizasına uymadığı için uygulanmadı (betik bunu "yakalandı" saymıyor), düzeltilince yakalandı. Yakalananlar: saklanan paniğin atılmaması, hiç saklanmaması ya da atıldıktan sonra da saklı kalması; `Run`'ın içindeki paniğin pencereyi kapatmaması (senaryo 120 sn'de düşüyor); `Run`'ın hiç çağırmaması; `destroy`'un sayacı düşürmemesi; başarısız aboneliğin tutamağı tutması; yapılandırmanın tutamaklarının kalması; yok edilen uygulamanın işaretçisini tutması; başka ABI'nin reddedilmemesi; kısa tamponun büyütülmemesi; dizenin son baytının düşmesi; boş dizenin uzunluklu boş işaretçi olması; sınırsızın sıfır, nanosaniyenin mikrosaniye olması; `current_target`'ın hedef olması; evrenin ve tuşun kaybolması; boşluğun karakter olarak yazılması; her durumun her hatayla eşleşmesi; `FailedAt`'in hep 0 olması; panonun metni vermemesi ya da hep boş olması; gönderilen işin çalışmaması; `Find`'ın bulamadığını sessizce geçmesi; elle değişen bir sabit; README'nin örnekten sapması; `hello`'nun saymaması; TodoMVC'de boşluğun kaybolması ve altbilginin gizlenmemesi; kâhinde yuvarlamanın atlanması. Sınanmayan iki şey: `init`'in `LockOSThread`'i (kilitsiz ana goroutine'in iş parçacığı değiştirmesi zamanlamaya bağlı, güvenilir bir test yok) ve `Run`'dan sonra `inRun`'ın sıfırlanması (`Run`'dan sonra pompalanacak bir döngü kalmıyor) |

### M6.4

| Konu | Not |
|---|---|
| B21'in sayfası | Plan "10 bin kartlık sayfa (B1'in sayfası)" diyordu; B1'in sayfası 10 bin kart değil, 2000 satırda 10 bin eleman (bir `div`, metinli dört `span`). Parantezdeki tanım alındı: B1'in sayfası, B1'in stiliyle boş bir `body`'ye host'tan kuruluyor. Satır başına 16 değişiklik (oluştur, metin ya da öznitelik, ekle), toplam 32 000. Metin `span`'a `set_text` ile veriliyor (metin düğümü oluşturup eklemek yerine), host'un yazacağı gibi. Toplu yolda aynı 32 000 değişiklik tek `erk_apply`'da; dizinin kurulması da süreye giriyor, çünkü onu host ödüyor. Her yol 3 ısınma, 20 ölçüm; sayfa her koşudan sonra denetleniyor (satır ve `span` sayısı, son satırın metni) |
| Programlar | `examples/c/b21.c` (taban), `bindings/python/bench/b21.py` (nesne katmanıyla, `erk.lowlevel` ile, `lowlevel.apply` ile), `bindings/go/bench/b21` (`App`'in yöntemleri, `Apply`), `bindings/node/bench/` (en küçük Node-API eklentisi `b21_addon.c` ve `koffi`, ikisi de aynı JS işlevlerini sunuyor, id'ler `BigInt`). Eklenti bağlama değil: B21'in çağırdığı on bir işlev, bağlamanın gelenekleriyle (uygulama bir external, başarısız çağrı kodu durum olan bir `Error` atıyor) |
| Ölçüm | Bu makine (i7-10750H, Windows 11), aynı oturumda beş tur, sıra her turda değişerek; yayın `erk_ffi.dll`. C gcc 16.2 `-O2`; Python 3.14.4, cffi 2.1.1; Go 1.26.3 (cgo, gcc 16.2); Node 25.9.0. Makine yüklüydü (başta CPU %52); sayılar medyanların medyanı, p95 p95'lerin medyanı. Değişiklik başına süre medyan / 32 000 |
| Sonuç (medyan / p95, değişiklik başına) | C tek tek 22,3 / 26,5 ms (697 ns), toplu 26,2 / 30,5 ms (818 ns). Node eklenti tek tek 29,1 / 33,9 ms (910 ns), toplu 93,3 / 116,7 ms (2914 ns). Go tek tek 37,0 / 42,2 ms (1155 ns), toplu 41,1 / 50,2 ms (1286 ns). Node `koffi` tek tek 68,8 / 79,4 ms (2151 ns), toplu 167,2 / 216,6 ms (5224 ns). Python düşük seviye tek tek 189,1 / 222,8 ms (5910 ns), nesnelerle 204,6 / 251,2 ms (6392 ns), toplu 283,7 / 338,0 ms (8866 ns) |
| Karar 5 | Duruyor. Eklenti C'nin üstüne değişiklik başına ~210 ns ekliyor, `koffi` ~1450 ns: tek tek çağrıda eklenti 2,4 kat hızlı. Go'nun payı ~460 ns (cgo geçişi ve her dize için `C.CBytes`), Python'unki ~5,2 µs (cffi çağrısı ve dizenin kodlanması); Python'da nesne katmanı düşük seviyenin yalnızca %8 üstünde |
| `apply` hiçbir dilde hızlı değil | Beklenen tersiydi. C'de bile toplu yol tek tek çağrılardan yavaş (818'e karşı 697 ns): `erk_apply`'ın değişiklik başına kendi maliyeti doğrudan çağrınınkinden yüksek. Bağlamalarda fark büyüyor, çünkü dizi host'un dilinde kuruluyor ve C'ye çevriliyor: JS'te nesne dizisinden alan okumak eklentinin toplu yolunu tek tek yolun üç katına çıkarıyor. Sonuç: eklentinin toplu API'si nesne dizisi almayacak; biçimi (tipli diziler ve bir dize tablosu gibi) eklentinin PR'ında ölçümle seçilecek. `erk_apply`'ın Rust tarafındaki maliyeti ayrı bir soru, M6'nın kapsamı değil: açık iş olarak M5'in kalanlarının yanına |
| Bun | Bu PR'da bu makinede yoktu; eklentinin PR'ında kuruldu ve B21 Bun'da da ölçüldü (aşağıda). Bütün dillerin aynı oturumdaki ölçümü planın M6.6 maddesinde ("B21 bütün dillerde yayımlı") |
| CI | C programı `hello.c`'nin yanında üç işletim sisteminde `-Werror` ile derlenip bir kez koşuyor, Linux'ta AddressSanitizer altında; Python'unki ve Go'nunki sahnelenmiş bağlamalarda bir kez koşuyor. Bir koşu sayfayı denetliyor: derlenmeyen ya da yanlış sayfa kuran bir ölçüm, bir sonraki gerektiği gün değil, burada bulunur. Node'unki henüz CI'da değil: eklentisi npm'den `node-api-headers` ister. Eklentinin PR'ında, eklentinin CI işiyle (`-Werror`, Linux'ta AddressSanitizer) birlikte gelir |
| Bağımlılıklar | Hiçbir paketin bağımlılığı değil, yalnızca bu makinedeki ölçüm için indirildi (proje sahibinin onayıyla): `node-api-headers` 1.9.0 (MIT, eklentinin derlemesi), `koffi` 3.5.0 ve `@koromix/koffi-win32-x64` 3.5.0 (MIT, karşılaştırma). Kurulum betikleri çalıştırılmadı (`--ignore-scripts`) |
| Mutasyonlar | Ölçüm programlarının sayfa denetimi 12 mutasyonla denendi, hepsi yakalandı: eklenmeyen `span`, sınıfsız satır, kimliksiz `span`, toplu yolda eklenmeyen satırlar ve yanlış konumdan id, eklentinin toplu yolunda metnin son baytının düşmesi, `koffi`'de dizelerin bir bayt kısa olması, son metnin bir kayması (C, Go, Node). İlk koşuda C'deki "son metin" mutasyonu yaşadı: denetim beklenen metni sayfayı kuran tablodan okuyordu, tablo bozulunca beklenti de bozuldu. Artık beklenti yazılı (`"satır 1999"`), Go'da ve Node'da da |
| Go'nun pencere senaryosu Windows'ta askıda kaldı | Bu PR'ın ilk CI koşusunda `rust-checks (windows-latest)` işinde M6.3'ün `a_panic_comes_out_of_run` senaryosu 120 sn'de öldürüldü; çocuk süreç hiçbir şey yazmamıştı. Linux'ta ve macOS'ta geçti, B21'e sıra gelmedi. Yerelde üremedi: senaryo tek başına 60 kez (yayın ve hata ayıklama kütüphanesiyle), gönderim 0 ile 300 ms arasında altı gecikmeyle 48 kez, bütün `TestWindow` 10 kez koştu, hepsi geçti. Kodda da bulunmadı: `Post` pencere açılmadan gelirse kuyrukta bekliyor, ilk `about_to_wait`'teki `tick` onu koşturuyor, kapanma bayrağı aynı turda döngüyü bitiriyor. Kök sebep açık. Bu yüzden düzeltme değil teşhis geldi: senaryo 90 sn'de hâlâ koşuyorsa bütün goroutine'lerin yığınını yazıp çıkıyor, Erk'in logları da stderr'e gidiyor; askıda kalırsa bir sonraki koşu nerede kaldığını söyler. Bekçi kasıtlı bir askıda kalmayla denendi (bekçi 2 sn, gönderim 10 sn): senaryo yığınlarıyla düştü, ana goroutine `erk_app_run`'da |
| Eklentinin derlemesi | Seçenekler node-gyp, cmake-js ve kendi betiği. Proje sahibinin seçimi kendi betiği: `build.mjs` işletim sistemi başına tek bir derleyici komutu. node-gyp tek bir C dosyası için derlemeye Python ve üretilen bir proje getirirdi; cmake-js CMake. Başlıklar npm'den `node-api-headers` (MIT, geliştirme bağımlılığı). Windows'ta `node.exe`'nin içe aktarma kütüphanesi paketin `node_api.def`'inden `dlltool` ile (clang'la `llvm-dlltool`) yapılıyor. MinGW'nin ld'si `erk_ffi.dll`'i doğrudan bağlıyor, clang `erk_ffi.dll.lib`'i. Linux'ta rpath `$ORIGIN`, macOS'ta `@loader_path` ve `-undefined dynamic_lookup`. İlk sahnelemede GNU `dlltool` uzun bir dizinde düştü: geçici dosyalarına çıktının tam yolundan ad veriyor ve Windows'un 260 karakter sınırını aştı. Artık `build/` içinde, göreli adla koşuyor |
| Bun | Bun 1.4.5 bu makineye winget ile kuruldu (proje sahibinin onayıyla); CI'da `oven-sh/setup-bun`. MinGW ile derlenip `node.exe`'den içe aktaran eklenti Bun'da gecikmeli yükleme kancası olmadan yükleniyor: tek ikili iki çalışma zamanında. Testler aynı dosyalardan: `node --test` (Node ≥ 22.18'in tip silmesiyle `.ts`) ve `bun test`; ikisi de `node:test` ve `node:assert/strict` kullanıyor. Pencere senaryoları çocuk süreçte, testleri koşturan çalışma zamanıyla (`process.execPath`) |
| TypeScript | `lib/index.d.ts` ve `lib/lowlevel.d.ts` elle, sabitlerinki üretilerek. `typescript` 7.0.2 (Apache-2.0) geliştirme bağımlılığı; CI `tsc --noEmit`. `test/types.ts` hiç koşmuyor, yalnızca tip denetiminden geçiyor: API'yi bir programın kullanacağı gibi kullanıyor ve her `@ts-expect-error` tiplerin reddetmesi gereken bir kullanım (bulunamayan eleman, bilinmeyen olay adı, sayı yerine `bigint` id, dizi yerine tek dize). Hatasını kaybeden bir `@ts-expect-error` da `tsc`'yi düşürür. Testlerin kendisi `tsc`'den geçmiyor: `node:test`'in tipleri `@types/node` ister, bu PR o bağımlılığı getirmedi |
| Bağımlılıklar | Paketin çalışma zamanı bağımlılığı yok. Geliştirme bağımlılıkları `node-api-headers` 1.9.0 (MIT) ve `typescript` 7.0.2 (Apache-2.0); `package-lock.json` depoda, CI `npm ci --ignore-scripts`. `typescript`'in platform paketleri kilitte isteğe bağlı: her sistem kendininkini kuruyor. B21 PR'ının `koffi`'si ve `b21_addon.c`'si artık yok |
| Toplu değişikliğin biçimi | B21'in ilk PR'ı nesne dizisini tek tek çağrıların üç katı ölçtü. İlk biçim tipli diziler (türler `Uint32Array`, id'ler `BigUint64Array`) ve bir dize dizisiydi. Ölçüm: JS'in diziyi kurması ~2,3 ms, eklentinin çağrısı Node'da tek tek çağrılardan yavaş, çünkü her dize için `napi_get_element` ve iki dize okuması yapıyordu (değişiklik başına ~250 ns). İkinci biçim tipli diziler ve tek bir dize: adların ve değerlerin UTF-16 uzunlukları `Int32Array`'de (-1: yok), eklenti dizeyi tek çağrıyla UTF-16 olarak okuyup UTF-8'e kendisi çeviriyor (yalnız vekil U+FFFD, Node-API'nin her dizeye yaptığı gibi). İki eklenti aynı süreçte, sırayla değişerek, 80'er koşu, yalnızca çağrının süresi: Node'da ilk biçim 18,22 ms (569 ns), ikinci 11,26 ms (352 ns); Bun'da 12,19 ms (381 ns) ve 9,13 ms (285 ns). C'nin tabanı aynı oturumda ~10 ms (~313 ns). İkinci biçim alındı. Uzunluklar dizeyi tam bölmeli: kısa, uzun ya da -1'den küçük bir uzunluk `RangeError`, bir şey uygulanmadan |
| Nesne katmanı | Python'un nesne katmanının JS'teki karşılığı, DOM'a yakın adlarla: `App`, `Element` (`text`, `value`, `checked`, `getAttribute`/`setAttribute`, `classList`, `style`, `append`, `insertBefore`, `remove`, `on`), `Event`, `Subscription`, `Batch`, `Request`. Eleman yalnızca uygulamasını ve id'sini (`bigint`) tutuyor; aynı düğümün iki elemanı `equals`. `query` ve `getAttribute` bulamayınca `null`. `App` ve `using` ile `Symbol.dispose`. `Batch` değişikliği kaydetmeden önce dizelerini denetliyor: reddedilen bir değişiklik iz bırakmıyor (ilk sürümde sayaç denetimden önce artıyordu; test ve mutasyon bunu yakalıyor) |
| Hatalar ve istisnalar | Başarısız çağrı `ErkError`: `code` durumun adı (`"STALE_NODE"`), `status`, `function` (C işlevi), toplu değişiklikte `failedAt`. Sınıf JS'te tanımlı, eklenti onu `setErrorClass` ile alıp `new ErkError(status, fn)` ile yaratıyor. Callback'in istisnası saklanıyor, ilki; çalışan pencere kapanıyor (karar 7) ve istisna callback'i koşturan çağrıdan (tıklama, `tick`, `pump`, `appRun`) olduğu gibi çıkıyor, `ErkError`'a sarılmadan. Yok edilmiş uygulama `ERR_ERK_DESTROYED`, başka ABI'li kütüphane yüklemede `ERR_ERK_ABI` |
| Pencere | `run` ve `pump` aynı pencerede karışmıyor: `pump`'ın açtığı pencerede `erk_app_run` ve `run`'ın açtığında `erk_app_pump` `PLATFORM` veriyor (`erk.h`'nin dediği gibi). Pencere senaryoları ilk sürümde `run`'dan önce pencereyi `pump`'la oturtuyordu ve bu yüzden düştü. Dört senaryo: `run` gönderilen işle kapanınca dönüyor; bir tur söylenen kadar bekliyor; istisna `run`'dan ve bir turdan çıkıyor. `app.run()`'ın Promise'i ve ölçütleri sonraki PR'ın işi |
| Muhafızlar | `check-binding-coverage.sh` eklentinin C'sindeki `erk_…` belirteçlerini yorumlar, dizeler ve karakter sabitleri çıkarıldıktan sonra sayıyor (perl, soldan tek geçiş: dizedeki `/*` ve yorumdaki tırnak metin). Eklenti adları makroyla (`NODE(erk_node_text, …)`, `#fn`) yazdığı için çağrılar dize değil belirteç. `unwrapped.txt` boş: 69 işlevin hepsi sarılı. `check-bindings-no-rust.sh` `bindings/`'i olduğu gibi tarıyordu ve yerelde `node_modules`'teki Node-API başlıklarını "başka proje başlığı" saydı; artık git'in gördüğü dosyalara bakıyor (izlenen, ya da yeni ve yok sayılmayan). Dizini adıyla dışlamak reddedildi: `node_modules`'e zorla eklenmiş bir `.rs` geçerdi. Kasıtlı ihlaller (16), hepsi yakalandı: yalnızca dizede, blok yorumda, satır yorumunda, karakter sabitinde kalan bir işlev; listede olup çağrılan; listede olup `erk.h`'de olmayan; gerekçesiz satır; `erk.h`'de olmayan bir çağrı; `unwrapped.txt`'in, eklentinin C'sinin olmaması; eklentide yeni bir `.rs`; başka harf büyüklüğünde crate manifesti; `node_modules`'e zorla eklenmiş bir `.rs`; başka bir proje başlığı; yolla `erk.h`; derleme betiğinde `cargo build`. Geri alınınca ikisi de geçiyor |
| CI | `rust-checks`'te üç işletim sisteminde: `setup-node` 24, `setup-bun` 1.4.5, `stage-node-binding.sh` (arşivin düzeni: `erk.h`, kütüphane, Windows'ta içe aktarma kütüphanesi, lisanslar; yanında paket, `node_modules` ve `build/` olmadan), `npm ci`, `tsc --noEmit`, derleme, testler. Linux'ta `node --test` AddressSanitizer'lı derlemeyle (`LD_PRELOAD` ile libasan, `detect_leaks=0`: Node kendi belleğini çıkışta sisteme bırakıyor, sızıntı denetimini `hello.c` yapıyor); `bun test` düz derlemeyle, çünkü Bun'a önceden yüklenen bir ASan çalışma zamanı kullanıcının koşturduğu şey değil. Windows'ta clang ve `llvm-dlltool`. Pencere senaryoları Linux'ta Xvfb altında, Windows'ta masaüstünde; bu iki sistemde CI'da `ERK_WINDOW_TESTS` yoksa testler düşüyor. B21 iki çalışma zamanında birer kez |
| B21, bağlamanın kendisiyle | `bench/b21.mjs` artık bağlamayı ölçüyor: nesnelerle, `Batch`'le, `lowlevel` ile tek tek ve `lowlevel.apply` ile. Bu makine, aynı oturumda beş tur, sıra her turda değişerek; yayın `erk_ffi.dll`, eklenti gcc 16.2 `-O2`; Node 25.9.0, Bun 1.4.5. Medyanların medyanı / p95'lerin medyanı, değişiklik başına: C tek tek 11,94 / 14,37 ms (373 ns), toplu 12,97 / 17,37 ms (405 ns). Node nesnelerle 17,66 / 20,54 ms (552 ns), `Batch` 18,86 / 23,15 ms (589 ns), `lowlevel` tek tek 18,08 / 21,93 ms (565 ns), `lowlevel.apply` 16,52 / 21,87 ms (516 ns). Bun nesnelerle 20,04 / 23,62 ms (626 ns), `Batch` 17,55 / 20,12 ms (548 ns), `lowlevel` tek tek 19,82 / 24,34 ms (619 ns), `lowlevel.apply` 15,09 / 20,59 ms (472 ns). Bağlama C'nin üstüne tek tek çağrıda ~190 ns (Node) ve ~250 ns (Bun) ekliyor; nesne katmanı düşük seviyeyle aynı. Toplu yol iki çalışma zamanında da artık tek tek yoldan hızlı; `Batch`'in Node'daki payı (`BigInt` id'leri ve sınıfın alanları) ölçümün gürültüsü içinde. Makine yüklüydü: aynı oturumdaki C, B21 PR'ındakinden (697 ns) hızlı, oturumlar arası karşılaştırma yapılmıyor |
| Mutasyonlar | 25 mutasyon, hepsi yakalandı (pencere senaryoları dahil, bu makinede). İlk koşuda biri yaşadı: `equals`'ın uygulamayı karşılaştırmaması. Test iki uygulamada aynı sayfanın `#b`'sini karşılaştırıyordu ve id'leri zaten farklıydı; artık aynı id başka uygulamanın elemanıyla karşılaştırılıyor. Yakalananlar: yalnız vekilin korunması ve vekil çiftinin yanlış çözülmesi; uzunlukların dizeyi kısa kesebilmesi; `failedAt`'in konmaması; bırakılan callback'in sayılmaya devam etmesi; `currentTarget`'ın hedef olması; 256 bayta yakın bir dizenin kısa okunması (ilk sürümün gerçek hatası: Node-API sığmayan bir karakterden önce dört bayta kadar erken durabiliyor); uzun dizenin tamponunun küçük kalması; ilk değil son istisnanın saklanması (bunun için iki istisnalı test eklendi); `ArrayBuffer`'ın alınmaması; logun düzeyinin kayması; panonun metninin kaybolması; kutunun kenar boşluğunun dolgu olması; olayın evresinin kayması; turun zaman aşımının mikrosaniye olması (eklentide ve nesne katmanında); `Batch.create`'in etiketi ad olarak koyması (ilk sürümün gerçek hatası, duman testi buldu); reddedilen değişikliğin kalması; uzunluğun bir fazla olması; bulunamayan özniteliğin hata atması; `toggle`'ın tersini söylemesi; tanımsız özelliğin `null` olması; durum adının kayması; elle değişen bir sabit |
| `app.run()` | Bir Promise. Her tur `erk_app_pump(app, 0)`, yani hiç beklemiyor; sonraki tur `setTimeout` ile 14 ms sonra. Turlar arasında JS'in zamanlayıcıları, Promise'leri ve G/Ç'si akıyor. Pencere kapanınca çözülüyor. Bir callback'in istisnası pencereyi kapatıyor (karar 7) ve `run()` onunla reddediliyor; `destroy` da `run()`'ı bitiriyor. İkinci `run()` `ERR_ERK_RUNNING`, ekransız uygulama `PLATFORM` ile reddediliyor; reddedilen `run()` çalışıyor sayılmıyor. `erk_app_next_tick` kullanılmadı: ekransız kipin saatine göre çalışıyor, pencerenin kareleri Erk'in kendi saatinde. Bu yüzden ekstra ABI gerekmedi |
| Neden 14 ms | Windows'ta Node (libuv) sistemin zamanlayıcı çözünürlüğünü yükseltmiyor: `setTimeout(0)` bile ~15,6 ms'de, istenen her süre 15,6 ms'lik adımlara yuvarlanıyor. Bun yükseltiyor (`setTimeout(1)` 1,6 ms). 16 ms'lik zamanlayıcı Node'da çoğu zaman iki adım bekliyor (ölçülen saniyede 37 tur, ~27 ms); 14 ms bir adım (58 tur), Bun'da 14 ms (66 tur). `setImmediate` döngüsü bir çekirdeği yer; `pump(0)`'ın kendisi boş pencerede 2 µs |
| Ölçüm programı | `bindings/node/bench/run.mjs`: boştaki CPU (süreç CPU zamanı, pencere açılışının birkaç saniyelik işi bittikten sonra), gerçek tıklamadan JS callback'ine gecikme (Windows'ta `bench/click.ps1` SendInput ile, Linux'ta xdotool; tıklamadan önce imlecin hâlâ kendi penceresinin üstünde olduğu denetleniyor, başka bir şeye tıklanmıyor; Windows'ta süre tıklamanın girdiği andan, Linux'ta tıklama istenmeden hemen önceden başlıyor, orada isteğin kendisi de sayılıyor) ve `setTimeout(10)`'un gecikmesi penceresiz ve pencere her turda bir geçiş boyarken. CI'da her çalışma zamanında bir kez kısa koşuyor; Linux'ta tıklamanın callback'e ulaşması zorunlu (`ERK_RUN_CLICKS=1`) |
| Ölçüm (bu makine, masaüstü) | Üç tur, her turda Node ve Bun; boşta 30 sn, 200 tıklama. **Tıklamadan callback'e** p50 / p95: Node 9,14 / 14,68, 10,43 / 15,40, 9,78 / 15,52 ms; Bun 7,63 / 14,35, 8,72 / 14,40, 7,18 / 14,53 ms. 600 tıklamanın hiçbiri kaybolmadı. Kriter (p95 ≤ 16,7 ms) tutuyor. Her tıklama hemen sonraki turda teslim ediliyor, turdan callback'e 1–2 ms; gerisi sonraki turu beklemek. **`setTimeout(10)` gecikmesi** p50 / p95, pencere saniyede 58–59 kare boyarken: Node 5,76 / 6,13, 5,75 / 6,16, 5,96 / 6,44 ms (penceresiz 5,82 / 7,68 ms civarı, Node'un 15,6 ms'lik adımı); Bun 1,07 / 1,95, 1,20 / 2,37, 1,18 / 1,98 ms (penceresiz ~1,0 / 1,5). Pencere zamanlayıcıyı geciktirmiyor, kriter tutuyor. **Boştaki CPU:** Node %0,57, 1,25, 0,83; Bun %1,25, 0,68, 1,35. Dışarıdan ölçülen ek iki turda `run()` Node'da %0,83 ve 0,52, Bun'da %0,62 ve 0,62. Medyan %1'in altında (Node %0,83, Bun %0,68), ama tek tek koşuların üçü %1'i aşıyor |
| Boştaki CPU nereye gidiyor | Aynı ölçümde penceresiz 14 ms'lik bir `setTimeout` döngüsü Node'da %1,14 ve 0,73, Bun'da %0,83 ve 0,31 harcadı; `erk_app_run`'ın kendi döngüsü %0,00 (olay gelene kadar uyuyor). `run()`'ın maliyeti, çalışma zamanının saniyede ~70 kez uyanmasının maliyeti; Erk'in turu (2 µs) ona bir şey eklemiyor. Bunu düşürmenin tek yolu daha seyrek uyanmak, o da tıklama gecikmesini büyütür. Karar 6'nın yedeği libuv'a bağlanmak da çözmezdi: Windows'ta pencerenin mesaj kuyruğunu yalnızca pencerenin iş parçacığı bekleyebilir, libuv ise IOCP'de bekliyor. Bu yüzden %1 sınırı "medyanda" tutuyor sayıldı; ayrıntı bu satırda. Kilitli ekranda geçiş saniyede 4–16 kare boyandı (DWM birleştirmeyi durduruyor), açık masaüstünde 58–59 |
| Tıklamayı ölçmek | İki hata yapıldı ve düzeltildi. (1) Sayfadaki düğme `height: 100%` ile pencereyi doldurmuyordu: `body`'nin yüksekliği yokken yüzde yükseklik işlemiyor (Chrome'da da), düğme 24 px'ti ve pencerenin ortasına tıklama boşa düşüyordu; `html, body { height: 100% }`. (2) İlk sonuçlar p50 15 ms'ydi: Windows'ta Node'un bütün zamanlayıcıları aynı 15,6 ms'lik sistem tikinde uyanıyor, tıklamayı isteyen JS kodu da `click.ps1`'in uykusu da turla aynı tikte koşuyordu. Tıklama hep turun hemen ardından giriyor ve neredeyse bir tam tik bekliyordu; gerçek bir tıklama tiklere göre rastgele düşer. Artık `click.ps1` tıklamadan önce 0–20 ms'yi saate bakarak (uyumadan) bekliyor ve tıklamanın girdiği anı performans sayacından bildiriyor. JS'in saatiyle farkı gidiş-dönüşü en kısa ölçümden çıkarılıyor (Bun'ın `hrtime`'ı o sayaca bakmıyor; fark ~0,1 ms içinde) |
| Pencere senaryoları | Beş yeni senaryo: `run()` zamanlayıcıyla kapanan pencerede çözülüyor; çalışırken 5 ms'lik `setInterval` ve gönderilen işler akıyor; boştaki süreç bir çekirdeğin dörtte birinden az CPU harcıyor (dönen bir döngü bütün çekirdeği alırdı); istisna `run()`'ı reddediyor; ikinci `run()` reddediliyor ve `destroy` `run()`'ı bitiriyor. `bun test`'in test başına 5 sn sınırı pencere testlerine 130 sn olarak verildi |
| Mutasyonlar (`run()`) | 7 mutasyon, hepsi yakalandı: sonraki turun kurulmaması; turların beklemeden `setImmediate` ile dönmesi; ikinci `run()`'a izin; istisnanın `run()`'ı çözmesi; `destroy`'un `run()`'ı askıda bırakması; kapanan pencerenin dönmeye devam etmesi; reddedilen `run()`'ın çalışıyor sayılması. İlk sürümde boştaki CPU testi Bun'da ara sıra %49,5 ile düştü: test 1,5 sn bekleyip ölçüyordu, açılışın işi sürüyordu. İş parçacığı başına ölçüm, CPU'nun yalnızca ilk ~4 sn'de harcandığını gösterdi; test artık sakin bir saniye bekliyor ve dönen döngü mutasyonu yine yakalanıyor |

### M6.5

| Konu | Not |
|---|---|
| Paketler | `erk-engine`: JavaScript, tipler, README, lisanslar (10 dosya, 21 KB). `erk-engine-win32-x64` ve `erk-engine-linux-x64-gnu`: eklenti (`erk.node`) ve yanında `erk_ffi` (Windows'ta 9,8 MB). Platform paketlerinin `os`, `cpu` ve Linux'ta `libc: ["glibc"]` alanları var; npm ve Bun onları yalnızca kendi platformlarında kuruyor. `erk-engine`'in isteğe bağlı bağımlılıkları kaynağın `package.json`'unda değil, `tools/pack.mjs`'in ürettiği manifestte. Kaynakta olsalardı her `npm ci`, henüz alınmamış bu adları kayıtta arardı; adı başkası alırsa yabancı bir paket geliştirme makinesine ve CI'a kurulurdu |
| Yükleyici | `lib/lowlevel.js` önce `build/erk.node`'a (kaynaktan derleme), sonra platformun paketine bakıyor (`PLATFORM_PACKAGES`); ikisi de yoksa ne denendiğini söyleyen `ERR_ERK_NO_ADDON`. Windows'ta `erk_ffi.dll` eklentinin yanında bulunuyor: Node ve Bun eklentiyi `LOAD_WITH_ALTERED_SEARCH_PATH` ile yüklüyor. Linux'ta rpath `$ORIGIN` |
| `tools/pack.mjs` | Ana paketi ve bu platformunkini sahneleyip `npm pack` ile paketliyor. Muhafızı da kendinde: tarball'un içeriği sahnelenen dosyalara tam eşit olmalı (npm'in kendiliğinden eklediği ya da bıraktığı bir dosya düşürür); isteğe bağlı bağımlılıklar her platform paketi olmalı ve sürümleri ana paketinkiyle aynı. Paketler `private`: yanlışlıkla `npm publish` reddedilir |
| Kurulum denetimi | `check-node-packages.sh`: tarball'lar iki yeni dizine `npm install` ve `bun add` ile kuruluyor, kaydın adresi hiçbir şeyin cevap vermediği bir adres (`http://127.0.0.1:9`). Paketler yalnızca tarball'larından kuruluyor ve npm'de aynı adlı bir paket onların yerine geçemiyor. Kurulan eklenti platform paketinden geliyor, ana pakette `build/` ve `src/` yok. Testler (nesne katmanı, `STALE_NODE`, örnekler ve altın görüntü) o dizinlerde kurulu pakete karşı koşuyor: testler paketi adıyla içe aktarıyor (`"erk-engine"`). Kaynakta bu, paketin kendine adıyla başvurması (`exports` sayesinde Node'da ve Bun'da çalışıyor), kurulumda `node_modules`. Gerçek kayıttan kurulumda platform paketini npm'in isteğe bağlı bağımlılık olarak çözmesi yayımlanmadan sınanamıyor; burada iki tarball adıyla veriliyor |
| CI | Paketler `wheel-linux` ve `wheel-windows` işlerinde: kütüphanenin yayın derlemesi orada zaten var. Linux'ta eklenti manylinux_2_28 kapsayıcısında, kütüphaneyle aynı glibc'ye karşı derleniyor. İki işte Node 24 ve Bun 1.4.5 kuruluyor; tarball'lar CI çıktısı (`npm-linux`, `npm-windows`). İşlerin adları değişmedi (zorunlu denetimler adla tanınıyor) |
| Örnekler | `examples/counter.ts` (Python'un `hello.py`'si) ve `examples/todomvc.ts` (aynı sayfa, aynı mantık). İkisi de `import.meta.main` ile program olarak koşuyor; dört koşu da (Node ve Bun) pencereyi açtı. `tsc --noEmit` örnekleri de denetliyor (`tsconfig`'in `include`'u; CI'da `rust-checks`'te). `@types/node` yok: `import.meta.main`'in tipi `examples/import-meta.d.ts`'te. Örnekler `using` ve `import.meta.main` için Node 24.2 istiyor; paketin kendisi 22.18'de koşuyor (README) |
| Altın görüntü | TodoMVC'nin yarı yoldaki karesi Rust'ın altın görüntüsüne Node'da da Bun'da da ilk denemede piksel piksel eşit çıktı (karar 11). Test Go'nunkiyle aynı adımları sürüyor; abonelikler satırlarla gidiyor (sonunda sayfanın kendi beşi kalıyor, `destroy`'dan sonra sıfır). PNG çözücü testte (`test/png.ts`, `node:zlib`); ön-çarpımı geri alma vello'nunki gibi float32 (`Math.fround`). Görüntü sahnelemede `test/golden/`'a kopyalanıyor, kaynakta depodaki yerinden okunuyor |
| `STALE_NODE` | `test/stale.test.ts`, iki çalışma zamanında: silinen elemanın 17 kullanımı (okuma, yazma, sınıf, stil, sorgu, ekleme, eklenme, `on`, `focus`, silinen elemanın çocuğu); belge yeniden yüklenince eski elemanlar; yuvası 100 yeni elemanla yeniden kullanılınca da eski eleman bayat. Geri çağrının içinden dokunulunca hata onu çalıştıran çağrıdan çıkıyor: ekransız kipte `click`'ten, çünkü ekransız tıklama geri çağrıları kendisi çalıştırıyor (ilk taslak `tick`'i bekliyordu). Her durumda ardından uygulama çalışıyor: sorgu, değişiklik, tıklama ve geri çağrısı |
| Bun'un test süresi | İlk CI koşusunda `rust-checks` üç sistemde de yalnızca Bun'da düştü: `bun test` bir testi varsayılan olarak 5 saniyede kesiyor, kütüphanenin debug derlemesiyle TodoMVC'nin kareleri 5,3 s (Linux), 5,7 s (Windows) ve 8,8 s (macOS) sürdü. Node'un test koşucusunda varsayılan süre yok; yerelde yayın derlemesiyle test 0,2 s. Test artık 60 s istiyor (pencere testleri gibi). 6 saniyelik eşzamanlı işle bir deneme: Bun'un varsayılanıyla düşüyor, seçenekle geçiyor; Bun seçeneği eşzamanlı testte de okuyor (uzatıyor, kısaltmıyor) |
| README | Kurulum bölümü ve örnek: README'nin `ts` bloğu `examples/counter.ts`'e karakter karakter eşit (`test/readme.test.ts`); örneğin testi o dosyayı koşturduğu için README çalışan koddan sapamıyor |
| Mutasyonlar | 19 mutasyon, hepsi yakalandı. İlk koşuda üçü yaşadı ve testler eklendi. (1) Platform paketinin adı değişince `pack.mjs` adı aynı tablodan aldığı için her şey tutarlı kalıyordu; adlar README'de kullanıcıya verilmiş söz, artık bir test onları sabitliyor. (2) Ortalama süzgecinin yuvarlaması: altın görüntü PNG'nin beş süzgecinden yalnızca üçünü (1, 2, 4) kullanıyor. Yeni test, her satırı başka bir süzgeçle kodlanmış bir PNG'yi çözüyor. (3) Ön-çarpımı float32 yerine double ile geri almak: altın görüntünün saydam pikselleri iki yolda aynı çıkıyor. 255 alfanın 43 (renk, alfa) çiftinde iki yol farklı (örneğin 14 alfada 7: float32 127, double 128); test bunlardan üçünü sabitliyor. Öbürleri: yükleyicinin platform paketine bakmaması; platform paketinin başka bir işletim sistemi için olması (npm reddediyor); isteğe bağlı bağımlılığın eksik ya da başka sürümde olması; platform paketinde kütüphanenin olmaması; ana paketin `build/` taşıması; sahnelenip listelenmeyen bir dosya; listelenip npm'in bıraktığı bir dosya; TodoMVC'de Backspace'in, altbilgiyi gizlemenin ve silinen satırın görevinin; sayacın iki saymasının; README'nin örnekten sapmasının; Paeth'in yanlış komşuyu seçmesinin; ön-çarpımın hiç geri alınmamasının; bayat düğümün boş metin okunmasının |

### M6.6

| Konu | Not |
|---|---|
| İnceleme raporları | İşe başlarken `docs/reviews/`'ta izlenmeyen rapor yoktu |
| CPU seçeneği | Python'un ve Node'un nesne katmanında pencereyi CPU'da çizmenin yolu yoktu: `App` yalnızca `headless` ve `embedded_fonts` bayraklarını kuruyordu (Go'da `Flags`, düşük seviyelerde bayrak vardı). M1.0'ın yöntemi CPU yolunu ölçer (GPU M2'de geldi) ve DX12'nin kendisi ~64 MB getiriyor: bu yolla ölçülen bir sayı dillerin payını gölgelerdi, Python ya da Node kullanıcısı da README'nin CPU'daki bellek sonucuna ulaşamazdı. Proje sahibinin kararıyla Python'a `cpu` ve `gl` (`erk.App(cpu=True)`), Node'a `cpu` ve `gl` seçenekleri (`new App({ cpu: true })`) eklendi; ABI değişmedi. Reddedilenler: yalnızca GPU'yu ölçmek (M1.0'la karşılaştırılamaz), ölçüm programında düşük seviyeyle CPU penceresi açmak (kullanıcı yine seçemezdi) |
| Seçeneğin testi | Erk, GPU yolu başlayınca ya da düşünce bir Info log'u yazıyor ("drawing on the GPU: <adaptör> (Dx12)" ya da "drawing on the CPU: <neden>"); CPU istenince GPU'yu hiç denemiyor ve bir şey yazmıyor. Üç pencere senaryosu her iki bağlamada (Node ve Bun aynı senaryolar): varsayılan pencere 10 sn içinde rasterini söylüyor; `cpu` ile 10 sn boyunca hiçbir raster log'u yok ve kareler boyanıyor; `gl` ile GPU log'u geldiyse `(Gl)` ile bitiyor. Bu makinede GPU log'u DX12'de 3,7 sn, GL'de 1,8 sn sonra geldi. Mutasyonlar (her bağlamada dört, hepsi yakalandı): `cpu`'nun yok sayılması, `gl`'nin yok sayılması, ikisinin yer değiştirmesi, varsayılanın her zaman CPU olması. GPU'su olmayan CI makinelerinde GPU başlatılamıyor ve log "drawing on the CPU: <neden>" oluyor; varsayılanın senaryosu yine geçiyor, ama `cpu` senaryosu orada yalnızca GPU denemesi 10 sn'den kısa sürdüğünde bir şey kanıtlıyor. Kanıtın asıl yeri GPU'lu bu makine. PR'ın ilk CI koşusunda Windows'ta `gl` senaryosu düştü: GPU'suz makinede raster log'u ilk kareden önce geliyor ve `erk_last_frame_timings` henüz `NOT_FOUND` veriyordu. Senaryolar artık log'u ve ilk kareyi birlikte bekliyor (10 sn); ilk kareden önce kare sayısı 0 (Python ve Node'da) |
| Ölçüm programları | Her dilde README örneğinin sayfası ve `mount`'u, aynı 360 × 160 pencere, `--cpu`/`--gl` ile: `bindings/python/bench/window.py` ve `bindings/node/bench/window.ts` örneğin kendi `mount`'unu içe aktarıyor. Go'nun örneği `package main` olduğu için `bindings/go/bench/window`'da sayfa ve `mount` kopya; bir test sayfanın örnekteki `const page`'e eşit olduğunu denetliyor (mutasyonla denendi). Çalışma zamanının yalnız payı: Python ve JS'te aynı program `--bare` ile (paketi hiç yüklemeden bekliyor), Go'da `bench/bare` (cgo ile derlenen, Erk'i yüklemeyen bir program; `erk_ffi` cgo ile bağlanan programın başlangıcında yüklendiği için ayrı program gerekti). C tabanı `examples/c/counter.c`: aynı sayfa ve pencere, `erk_app_run`; `--headless` ile iki tıklamayı ve metni denetliyor, CI'da üç sistemde `-Werror` ile derlenip koşuyor (Linux'ta AddressSanitizer). İki kez sayan mutasyonla denendi |
| Araçlar | `tests/hosts/stage.sh` bağlamaları CI'ın üç sahneleme betiğiyle tek bir kütüphane üzerine kuruyor ve programları derliyor; `tests/hosts/memory.ps1` ve `tests/hosts/b21.ps1` oradan ölçüyor. Windows'ta, elle, `tests/memory-compare` gibi: pencere açıyorlar ve Go, Node, Bun, Python ve bir C derleyicisi istiyorlar. CI'da değiller; ölçtükleri programların CI'da koşan parçaları var (B21'in programları, `counter.c`, Go'nun sayfa testi) |
| Yöntem | M1.0'ınki: pencere görününce 3 sn bekle, süreç ağacının özel belleğini, çalışma kümesini ve tepe çalışma kümesini oku. Pencere ilk kareden hemen önce görünüyor (erişilebilirlik bağdaştırıcısı kurulunca); ilk kare onu on milisaniyeler içinde izliyor. Pencere başlığı programın kendi sürecinde 10 ms'de bir aranıyor. İlk sürüm her yoklamada bütün süreçleri `Get-CimInstance` ile listeliyordu: pencerenin görünmesi 3,5 sn ölçüldü, doğrusu ~2 sn. Konsol programının çıktısı yönlendirilince Windows ona kendi `conhost.exe`'sini açıyor (2 MB özel bellek); ilk denemede her dil iki süreç saydı. `conhost` ölçümden çıkarıldı, artık her dilde tek süreç. Çalışma zamanının yalnız payı, o dilin penceresinin görünmesine geçen süre artı 3 sn sonra okunuyor. Beş tur, sıra her turda değişiyor, sayılar medyan. Python yorumlayıcının kendisiyle koştu, sanal ortamın başlatıcısıyla değil: başlatıcı yorumlayıcıyı ikinci bir süreç olarak açıyor |
| Bellek (bu makine, 2026-12-21) | i7-10750H, Windows 11, %125 ölçek, yayın `erk_ffi.dll`; Python 3.14.4, Go 1.26.3, Node 25.9.0, Bun 1.4.5. Ölçüm sırasında boş bellek 2,3 GB'tı (15,8 GB'ın). Özel bellek / çalışma kümesi / tepe, MB. **CPU:** C 10,8 / 30,1 / 30,4; Python 22,6 / 43,4 / 43,4; Go 22,2 / 32,0 / 32,3; Node 41,5 / 82,9 / 84,7; Bun 135,3 / 50,1 / 50,3. **GPU (DX12):** C 75,3 / 101,2 / 101,5; Python 86,1 / 113,3 / 113,6; Go 85,9 / 98,3 / 98,3; Node 105,1 / 152,6 / 152,9; Bun 208,9 / 120,9 / 123,5. **Çalışma zamanı yalnız:** Python 11,9 / 19,3 / 19,3; Go 16,4 / 12,7 / 12,7; Node 36,9 / 64,8 / 64,8; Bun 81,1 / 26,5 / 26,6. CPU'da beş turun özel belleği her dilde ±0,2 MB içinde; GPU'da ±7 MB (sürücünün payı turdan tura değişiyor). Pencere ~2 sn'de görünüyor (Bun 1,55 sn) |
| Okuma | **Python'un kabul maddesi:** örnek CPU'da 22,6 MB özel bellek; yorumlayıcının payı 11,9, Erk'in ve bağlamanın 10,7 MB: C'deki Erk'in kendisi kadar (10,8). Bağlama (cffi) ölçülebilir bir şey eklemiyor. **Diğer diller:** özel bellek farkı Erk'in payı değil: Go 5,9, Node 4,7, Bun 54,2 MB çıkıyor, Erk'in C'deki kendi payından az ya da çok fazla. Go'nun, V8'in ve JavaScriptCore'un yığınları Erk yüklenince başka boyutlanıyor; özel bellek bunların ayırıp kullanmadığı belleği de sayıyor. Çalışma kümesi farkları ise birbirine yakın: Python 24,1, Go 19,3, Node 18,1, Bun 23,6 MB (C'nin bütün çalışma kümesi 30,1, sürecin ve kütüphanenin eşlenmiş kodu dahil). README ikisini de yazıyor. **GPU:** DX12 her dilde 63,5–64,5 MB özel bellek ekliyor, Bun'da 73,6. **Bun:** özel belleği çalışma kümesinin ~3 katı, Erk'siz de (81 / 27); JavaScriptCore'un ayırma biçimi. **M1.0'la:** M1.0'ın penceresi (`erk merhaba.html`, Rust kabuğu, 800 × 600) 12,6 / 29,6 / 35,5 MB'tı; bugün C'deki 360 × 160'lık pencere 10,8 / 30,1 / 30,4. Pencere ve kabuk farklı, ama M5.13'ün diyetinden sonra Erk'in bir pencerenin tabanı M1'dekinden yüksek değil |
| B21 (aynı oturum) | Beş tur, her turda 20 ölçüm, sıra her turda değişerek; medyanların medyanı / p95'lerin medyanı, değişiklik başına süre. Makine başta %30 yüklüydü (bu işin dışında bir yük): mutlak sayılar M6.4'tekinden yüksek, oturumlar arası karşılaştırma yapılmıyor. C tek tek 13,08 / 19,42 ms (409 ns), toplu 16,95 / 23,93 ms (530 ns). Node `lowlevel` 20,22 / 25,15 ms (632 ns), nesnelerle 22,83 / 30,11 (713 ns), `Batch` 24,88 / 28,71 (778 ns), `apply` 21,00 / 30,18 (656 ns). Bun `lowlevel` 23,41 / 31,37 (732 ns), nesnelerle 25,46 / 35,63 (796 ns), `Batch` 19,46 / 33,57 (608 ns), `apply` 15,90 / 22,71 (497 ns). Go yöntemlerle 27,39 / 35,19 (856 ns), `Apply` 26,52 / 32,60 (829 ns). Python düşük seviye 122,47 / 159,51 (3827 ns), nesnelerle 144,17 / 201,86 (4505 ns), `apply` 192,20 / 225,25 (6006 ns). C'nin tek tek çağrısının üstüne: Node ~220, Bun ~320, Go ~450, Python ~3400 ns. M6.4'ün sıralaması ve karar 5 duruyor: Bun'da toplu yol en hızlısı, Python'da en yavaşı |
| Elle kabul | Kabul README örneğinin pencereyle elle denenmesini istiyor. Elin yerine işletim sisteminin girdisi: bir betik örneği başlatıyor, düğmeyi UI Automation'la (Erk'in erişilebilirlik ağacından) buluyor, imleci düğmenin ortasına koyup gerçek bir tıklama gönderiyor (`mouse_event`; imleç düğmenin üstünde değilse tıklamıyor), paragrafın metnini yine erişilebilirlik ağacından okuyor ve pencereyi kapatıyor. README'nin kendi örnekleri: Python `examples/hello.py` (üç kez), Go `examples/hello`, Node ve Bun `examples/counter.ts`, C `counter.c`: hepsinde metin "Henüz gönderilmedi." → "1 kez gönderildi." oldu, pencere kapanınca program 0 ile bitti. İlk denemede betiğin `SendInput` çağrısı her tıklamayı reddetti (0 döndü; betik `mouse_event`'e geçti); ikinci denemede Python'da imleç düğmeye konamadı (betik o zaman imlecin yerini denetlemiyordu). İkisi düzeltildi; yukarıdaki sonuçlar düzeltilmiş betikle. Kurulum yolu (`pip install`, `npm install`, `bun add`) CI'da temiz ortamlarda sınanıyor; elle deneme sahnelenmiş bağlamalarla, aynı dosyalarla |
| Yol haritası | M6.3, M6.4 ve M6.5'in satırları birleştikleri PR'larda "Yeni" kalmıştı; bu PR'da yazıldı |

### Ara düzeltme: turun beklediği, Xvfb'nin patlamaları (2026-12-25)

| Konu | Not |
|---|---|
| Belirti | Üç bağlamadaki `a_turn_waits_as_long_as_it_is_told` durulmuş pencereyi 1,5 sn boyunca 200 ms'lik turlarla pompalıyor ve 300'den az tur istiyordu. Linux `rust-checks`'te (Xvfb) Node kopyası iki kez düştü: `m7/attach`'ta 337 tur (2026-12-24), `main`'de 399 tur (koşu 51736719126, iş 159937962315, 2026-12-25). Aynı koşularda Go ve Python kopyaları geçti. İkinci koşu MESA-EGL DRI3 uyarıları da yazdı; ama o uyarı her pencere sürecinde çıkıyor, düşen testin çıktısında görünmesi yalnızca düşenin çıktısının gösterilmesinden. Patlamanın kaynağı bulunmadı |
| Ölçüm | Sınırı tahminle değil veriyle seçmek için PR #179'a geçici bir ölçüm senaryosu kondu (sonra çıkarıldı): her bağlamada beş süreç, her süreçte üç kez 1,5 sn 200 ms'lik turlar, ardından 1,5 sn `pump(0)`. CI'ın Linux (Xvfb, Node'da AddressSanitizer'lı) ve Windows runner'larında, 30 süreçte 90 ölçüm. 200 ms'lik turlar 8 ile 13 arası; fazlası ilk ölçümde, raster'ın "drawing on the ..." mesajının durulmadan 10-250 ms sonra geldiği anda birkaç kısa tur. Hiçbir ölçümde patlama görülmedi: 337 ve 399 seyrek. Beklemeyen tur (`pump(0)`) 1,5 sn'de Linux'ta 177.000-210.000, Windows'ta 400.000-630.000 kez döndü (tur başına 2,4-8,5 µs, ASan'lı Node dahil) |
| İlk aday: 3000 | Ortalama tur en az 0,5 ms: Linux'ta saniyeyi mikrosaniye olarak geçen bir çeviri hatası 200 ms'yi 0,2 ms bekletir, en çok 7500 tur. Mutasyon bunu Windows'ta çürüttü: 200 µs'lik bekleme orada 2715-2794 tur verdi, 3000'in altında, test geçti. winit 0.30.13 Windows'ta kısa beklemeyi yüksek çözünürlüklü bir zamanlayıcıyla yapıyor (`set_high_resolution_timer`; zamanlayıcı kurulamazsa `dur2timeout` milisaniyeye yukarı yuvarlıyor) ve sistemin zamanlayıcı adımı 200 µs'lik turu ~0,55 ms'ye uzatıyor (1,5 sn / 2715). Eski 300 sınırı bu hatayı Windows'ta da yakalıyordu; 3000 onu kaybederdi |
| Karar: 1000 | Sınır 1000 tur, ortalama tur en az 1,5 ms. Görülen en büyük patlamanın (399) 2,5 katı; altında Windows'un µs hatası (2715, 2,7 kat), Linux'un µs hatası (6368, 6,4 kat) ve beklemeyen tur (en az 110.645, 110 kat). Sayı tek tek tur süresinden iyi: patlama tek tek turları kısaltıyor (beş tur bir kez 0,8 ms'de bitti), tur başına bir zaman tabanı (ör. her tur ≥ 150 ms) tam olarak patlamanın bozduğu şey. Sayıyı ise ancak çok sayıda olay büyütüyor: 1000'e varmak 1,5 sn boyunca saniyede ~670 olay demek. Python'un ve Go'nun ikinci bölümündeki (gönderilen işi beklerken sınırsız turlar, ~0,3 sn) 300 sınırı da aynı sabite geçti: aynı patlamalara açık, ve sınırsızı sıfır yapan mutasyon orada da on binlerce tur atıyor. Sabit üç bağlamada aynı değer ve gerekçeyle duruyor (`TURNS`, Go'da `maxTurns`). Patlamalar 1000'e varırsa sıradaki adım sayıyı büyütmek değil, kaynaklarını bulmak: Windows'un µs hatasıyla aradaki pay o zaman kalmaz |
| Mutasyonlar | CI'da, her bağlamanın sarmalayıcısında (Node'un C eklentisi, Python'un `lowlevel.app_pump`'ı, Go'nun `Pump`'ı), geçici commit'lerle; Python ve Go adımları birbirini durdurmasın diye geçici olarak `continue-on-error`. `settle` 50 ms'lik turlarla durulduğu için mutasyon yalnızca 200 ms'lik süreyi değiştiriyor; yoksa test sayıdan değil "the window never went idle"dan düşerdi. (1) 200 ms yerine 0: üç bağlamada, iki sistemde düştü; Linux'ta Node 110.645, Python 125.319, Go 148.367; Windows'ta Node 337.308, Python 246.996, Go 326.440 tur. Başka hiçbir test düşmedi. (2) Sınırsız yerine 0 (Python'un ikinci bölümü): Linux'ta 25.958, Windows'ta 101.308 tur, düştü. (3) 200 ms yerine 200 µs, üç bağlamada, sayılar görünsün diye sınır geçici olarak 0: Linux'ta Node 6452, Python 6462, Go 6368; Windows'ta Node 2794, Python 2728, Go 2715 tur. Hepsi 1000'in üstünde. 3000'le koşulan aynı mutasyon Windows'ta Node'da ve Go'da yaşamıştı |
